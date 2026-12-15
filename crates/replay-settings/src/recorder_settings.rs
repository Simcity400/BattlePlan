
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io,
    path::{Path, PathBuf},
};

pub const STARTED_WITH_REPLAY: &str = "--with-replay";

pub const RECORDER_INSTANCE: &str = "Local\\BattlePlan.Recorder";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NextLoad {
    #[default]
    Continue,
    NewFile,
}

#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CampaignChoice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<bool>,
    #[serde(default)]
    pub next: NextLoad,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flag: Option<String>,
}

impl CampaignChoice {
    fn is_empty(&self) -> bool {
        self.record.is_none()
            && self.next == NextLoad::Continue
            && self.folder.is_none()
            && self.flag.is_none()
    }
}

fn enabled() -> bool {
    true
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderSettings {
    #[serde(default = "enabled")]
    pub record_every_campaign: bool,
    #[serde(default = "enabled")]
    pub auto_save: bool,
    #[serde(default)]
    pub show_after_save: bool,
    #[serde(default = "enabled")]
    pub first_save_seen: bool,
    #[serde(default = "enabled")]
    pub start_with_replay: bool,
    #[serde(default)]
    pub campaigns: BTreeMap<String, CampaignChoice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chosen_names: Vec<RecordingId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct RecordingId {
    pub folder: PathBuf,
    pub campaign: String,
}

impl RecordingId {
    pub fn is(&self, folder: &Path, campaign: &[u8]) -> bool {
        same_path(&self.folder, folder) && self.campaign.as_bytes().eq_ignore_ascii_case(campaign)
    }
}

fn path_key(path: &Path) -> String {
    let text = path.to_string_lossy().replace('/', "\\").to_lowercase();
    if let Some(share) = text.strip_prefix(r"\\?\unc\") {
        return format!(r"\\{share}");
    }
    text.strip_prefix(r"\\?\")
        .map_or_else(|| text.clone(), str::to_owned)
}

pub fn same_path(first: &Path, second: &Path) -> bool {
    if cfg!(windows) { path_key(first) == path_key(second) } else { first == second }
}

impl Default for RecorderSettings {
    fn default() -> Self {
        Self {
            record_every_campaign: true,
            auto_save: true,
            show_after_save: false,
            first_save_seen: false,
            start_with_replay: false,
            campaigns: BTreeMap::new(),
            chosen_names: Vec::new(),
        }
    }
}

fn local_data() -> PathBuf {
    platform::data_dir().unwrap_or_else(|_| unplaced())
}

fn unplaced() -> PathBuf {
    std::env::temp_dir().join(platform::Layout::CURRENT.app_folder())
}

pub fn directory() -> PathBuf {
    local_data().join("recorder")
}

pub fn cache_directory() -> PathBuf {
    std::env::var_os("BATTLEPLAN_CACHE")
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(directory)
}

pub fn histories_folder() -> io::Result<PathBuf> {
    histories_folder_in(platform::process())
}

pub fn histories_folder_in(folders: &platform::Folders) -> io::Result<PathBuf> {
    Ok(folders.data()?.join("histories"))
}

pub fn default_save_folder() -> PathBuf {
    platform::captures_dir().unwrap_or_else(|_| unplaced().join("captures"))
}

impl RecorderSettings {
    pub fn path() -> PathBuf {
        directory().join("settings.json")
    }
    pub fn path_in(folders: &platform::Folders) -> io::Result<PathBuf> {
        Ok(folders.data()?.join("recorder").join("settings.json"))
    }
    pub fn load() -> io::Result<Self> {
        Self::load_in(platform::process())
    }
    pub fn load_in(folders: &platform::Folders) -> io::Result<Self> {
        Self::load_from(&Self::path_in(folders)?)
    }
    pub fn load_from(path: &Path) -> io::Result<Self> {
        match fs::read(path) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }
    fn write_under(&self, receipt: &crate::exit::Receipt<'_>, path: &Path) -> io::Result<crate::exit::Applied> {
        receipt.replace(path, |out| serde_json::to_writer_pretty(out, self).map_err(io::Error::from))
    }

    pub fn update<T>(change: impl FnOnce(&mut Self) -> T) -> io::Result<crate::exit::Applied<Self, T>> {
        Self::update_in(platform::process(), change)
    }
    pub fn update_in<T>(folders: &platform::Folders, change: impl FnOnce(&mut Self) -> T) -> io::Result<crate::exit::Applied<Self, T>> {
        Self::hold_at(&Self::path_in(folders)?, |held| held.update(change))
    }
    pub fn update_at<T>(path: &Path, change: impl FnOnce(&mut Self) -> T) -> io::Result<crate::exit::Applied<Self, T>> {
        Self::hold_at(path, |held| held.update(change))
    }
    pub fn hold_at<T>(path: &Path, work: impl FnOnce(&Held<'_>) -> io::Result<T>) -> io::Result<T> {
        Self::hold_under(&crate::exit::EXIT, path, work)
    }
    pub fn hold_under<T>(exit: &crate::exit::Exit, path: &Path, work: impl FnOnce(&Held<'_>) -> io::Result<T>) -> io::Result<T> {
        let mut lock_path = path.as_os_str().to_owned();
        lock_path.push(".lock");
        exit.under_lock(Path::new(&lock_path), crate::exit::What::Change, |receipt| work(&Held { path, receipt }))
    }

    pub fn name_chosen(&self, folder: &Path, campaign: &[u8]) -> bool {
        self.chosen_names.iter().any(|id| id.is(folder, campaign))
    }

    pub fn choose_name(&mut self, folder: &Path, campaign: &str, chosen: bool) -> bool {
        let before = self.chosen_names.len();
        self.chosen_names
            .retain(|id| !id.is(folder, campaign.as_bytes()));
        if chosen {
            self.chosen_names.push(RecordingId {
                folder: folder.to_path_buf(),
                campaign: campaign.to_owned(),
            });
        }
        chosen || self.chosen_names.len() != before
    }

    pub fn records_campaign(&self, campaign: &str) -> bool {
        self.campaigns
            .get(campaign)
            .and_then(|choice| choice.record)
            .unwrap_or(self.record_every_campaign)
    }
}

pub struct Held<'a> {
    path: &'a Path,
    receipt: &'a crate::exit::Receipt<'a>,
}

impl Held<'_> {
    pub fn show_saved(&self) -> io::Result<bool> {
        let mut settings = RecorderSettings::load_from(self.path)?;
        if settings.first_save_seen {
            return Ok(settings.show_after_save);
        }
        settings.first_save_seen = true;
        drop(settings.write_under(self.receipt, self.path)?.logged("First saved replay"));
        Ok(true)
    }

    pub fn update<T>(&self, change: impl FnOnce(&mut RecorderSettings) -> T) -> io::Result<crate::exit::Applied<RecorderSettings, T>> {
        let mut settings = RecorderSettings::load_from(self.path)?;
        let result = change(&mut settings);
        settings.campaigns.retain(|_, choice| !choice.is_empty());
        let applied = settings.write_under(self.receipt, self.path)?;
        Ok(applied.with(settings, result))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "battleplan-recorder-settings-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn campaign_choices_override_the_global_default() {
        let root = scratch("campaigns");
        let path = root.join("settings.json");
        fs::write(
            &path,
            br#"{"recordEveryCampaign":false,"campaigns":{"a":{"record":true},"b":{"next":"newFile","folder":"b (2)"}}}"#,
        )
        .unwrap();
        let settings = RecorderSettings::update_at(&path, |settings| {
            settings.campaigns.entry("c".into()).or_default();
        })
        .unwrap()
        .value;
        assert!(settings.records_campaign("a"));
        assert!(!settings.records_campaign("b"));
        assert!(!settings.records_campaign("unknown"));
        assert_eq!(settings.campaigns["b"].next, NextLoad::NewFile);
        assert_eq!(settings.campaigns["b"].folder.as_deref(), Some("b (2)"));
        assert!(!settings.campaigns.contains_key("c"));
        assert_eq!(RecorderSettings::load_from(&path).unwrap(), settings);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[cfg(unix)]
    fn a_unix_folder_is_its_own_path_with_its_own_case() {
        assert!(same_path(Path::new("/data/r"), Path::new("/data/r/")));
        assert!(!same_path(Path::new("/data/R"), Path::new("/data/r")));
        assert!(!same_path(Path::new("/data/a\\b"), Path::new("/data/a/b")));
        let campaign = "00000000-0000-4000-8000-000000000000";
        let mut settings = RecorderSettings::default();
        assert!(settings.choose_name(Path::new("/data/r"), campaign, true));
        assert!(settings.name_chosen(Path::new("/data/r"), campaign.to_uppercase().as_bytes()));
        assert!(!settings.name_chosen(Path::new("/data/R"), campaign.as_bytes()));
    }

    #[test]
    fn settings_are_read_where_their_folder_was_located() {
        let root = scratch("located");
        let folder = root.join(platform::Layout::CURRENT.app_folder()).join("recorder");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("settings.json");
        let reveal = || RecorderSettings::hold_at(&path, |held| held.show_saved()).unwrap();
        assert!(reveal());
        assert!(!reveal(), "a second game exit stays quiet across restarts");
        assert!(!RecorderSettings::load_from(&path).unwrap().show_after_save);
        drop(RecorderSettings::update_at(&path, |settings| settings.show_after_save = true).unwrap());
        assert!(reveal() && reveal());
        drop(RecorderSettings::update_at(&path, |settings| settings.show_after_save = false).unwrap());
        assert!(!reveal(), "turning the switch off never resets the first save");
        fs::write(folder.join("settings.json"), r#"{"autoSave":false}"#).unwrap();
        assert!(!reveal(), "upgrading an existing profile stays quiet");
        let loaded = RecorderSettings::load_in(&platform::Folders::under(&root, &root));
        fs::remove_dir_all(&root).unwrap();
        assert!(!loaded.unwrap().auto_save, "the settings in the located folder were read");
    }

    #[test]
    fn an_unplaced_data_folder_is_an_error_not_a_temporary_one() {
        let unplaced = platform::Folders::locate(platform::Layout::CURRENT, |_| Some("relative".into()));
        let variable = if cfg!(windows) { "LOCALAPPDATA" } else { "HOME" };
        let loaded = RecorderSettings::load_in(&unplaced).expect_err("a load without a data folder is refused").to_string();
        let updated = RecorderSettings::update_in(&unplaced, |_| ()).expect_err("an update without a data folder is refused").to_string();
        assert!(loaded.contains(variable) && updated.contains(variable), "{loaded} / {updated}");
    }

    #[test]
    #[cfg(windows)]
    fn a_chosen_name_belongs_to_a_recording_by_folder_and_campaign() {
        let campaign = "00000000-0000-4000-8000-000000000000";
        let mut settings = RecorderSettings::default();
        assert!(!settings.choose_name(Path::new(r"C:\r"), campaign, false));
        assert!(settings.choose_name(Path::new(r"\\?\C:\R"), campaign, true));
        assert!(settings.name_chosen(Path::new("c:/r"), campaign.to_uppercase().as_bytes()));
        assert!(!settings.name_chosen(Path::new(r"C:\r\Germany (2)"), campaign.as_bytes()));
        assert!(!settings.name_chosen(Path::new(r"C:\r"), b"00000000-0000-4000-8000-000000000001"));
        settings.choose_name(Path::new(r"C:\r"), campaign, true);
        assert_eq!(settings.chosen_names.len(), 1);
        assert!(settings.choose_name(Path::new("C:/r"), campaign, false));
        assert!(settings.chosen_names.is_empty());
        assert!(same_path(
            Path::new(r"\\?\UNC\server\share\a.battleplan"),
            Path::new("//server/share/A.battleplan")
        ));
    }

    #[test]
    fn the_folders_that_moved_to_the_shared_store_leave_this_file_on_its_next_write() {
        let root = scratch("moved-folders");
        let path = root.join("settings.json");
        fs::write(&path, br#"{"saveFolder":"D:\\Recordings","earlierSaveFolders":["C:\\Old"],"userFolder":"captures","autoSave":false}"#).unwrap();
        let saved = RecorderSettings::update_at(&path, |settings| settings.record_every_campaign = false).unwrap().value;
        assert!(!saved.auto_save, "the other fields are kept");
        let written = fs::read_to_string(&path).unwrap();
        for key in ["saveFolder", "earlierSaveFolders", "userFolder"] {
            assert!(!written.contains(key), "{key} is dropped: {written}");
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_removed_capture_mode_and_compression_choices_load_and_leave_the_file_at_its_next_save() {
        let root = scratch("removed-choices");
        let path = root.join("settings.json");
        fs::create_dir_all(&root).unwrap();
        fs::write(&path, br#"{"captureMode":"map","liveCompression":"fast","autoCompress":true,"autoSave":false}"#).unwrap();
        assert!(!RecorderSettings::load_from(&path).unwrap().auto_save, "the rest of the file is still read");
        let _ = RecorderSettings::update_at(&path, |settings| settings.record_every_campaign = false).unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        for removed in ["captureMode", "liveCompression", "autoCompress"] {
            assert!(!saved.contains(removed), "{removed} is dropped: {saved}");
        }
        assert!(saved.contains(r#""autoSave": false"#), "{saved}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn concurrent_updates_each_keep_the_other_writers_fields() {
        let root = scratch("concurrent");
        let path = root.join("settings.json");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        let writers: Vec<_> = (0..2)
            .map(|writer| {
                let path = path.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    for index in 0..25 {
                        let _ = RecorderSettings::update_at(&path, |settings| {
                            if writer == 0 {
                                settings.choose_name(
                                    Path::new(&format!("c:/{index}")),
                                    "00000000-0000-4000-8000-000000000000",
                                    true,
                                );
                            } else {
                                settings
                                    .campaigns
                                    .entry(format!("{index}"))
                                    .or_default()
                                    .record = Some(false);
                            }
                        })
                        .unwrap();
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        let settings = RecorderSettings::load_from(&path).unwrap();
        assert_eq!(settings.chosen_names.len(), 25);
        assert_eq!(settings.campaigns.len(), 25);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_operation_admitted_before_battleplan_closes_writes_all_its_steps_on_its_one_receipt() {
        let root = scratch("admitted");
        let path = root.join("settings.json");
        let exit = crate::exit::Exit::new();
        let written = RecorderSettings::hold_under(&exit, &path, |held| {
            assert!(exit.seal(), "BattlePlan starts closing while the operation holds its receipt");
            let _ = held.update(|settings| settings.auto_save = false)?;
            held.update(|settings| settings.record_every_campaign = false)
        });
        assert!(written.is_ok(), "neither the save nor its compensating write asks for a second permit: {written:?}");
        let saved = RecorderSettings::load_from(&path).unwrap();
        assert!(!saved.auto_save && !saved.record_every_campaign);
        let refused = RecorderSettings::hold_under(&exit, &path, |held| held.update(|_| ())).unwrap_err();
        assert_eq!(refused.to_string(), crate::exit::CLOSED, "an operation that begins after the close is refused whole");
        fs::remove_dir_all(root).unwrap();
    }
}


use replay_data::scope::CaptureMode;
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

fn full() -> CaptureMode {
    CaptureMode::Full
}

mod capture_mode {
    use replay_data::scope::CaptureMode;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(mode: &CaptureMode, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(mode.name())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<CaptureMode, D::Error> {
        let name = String::deserialize(deserializer)?;
        CaptureMode::from_name(&name)
            .ok_or_else(|| D::Error::custom(format!("unknown capture mode {name:?}")))
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecorderSettings {
    #[serde(default, rename = "liveCompression")]
    pub compression: crate::compression::Compression,
    #[serde(default = "enabled")]
    pub auto_compress: bool,
    #[serde(default = "enabled")]
    pub record_every_campaign: bool,
    #[serde(default = "enabled")]
    pub auto_save: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub save_folder: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_save_folders: Vec<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_folder: Option<PathBuf>,
    #[serde(default = "enabled")]
    pub start_with_replay: bool,
    #[serde(default = "full", with = "capture_mode")]
    pub capture_mode: CaptureMode,
    #[serde(default)]
    pub campaigns: BTreeMap<String, CampaignChoice>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chosen_names: Vec<RecordingId>,
    #[serde(skip)]
    pub default_save_folder: Option<PathBuf>,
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
            compression: crate::compression::Compression::default(),
            auto_compress: true,
            record_every_campaign: true,
            auto_save: true,
            save_folder: None,
            earlier_save_folders: Vec::new(),
            user_folder: None,
            start_with_replay: true,
            capture_mode: CaptureMode::Full,
            campaigns: BTreeMap::new(),
            chosen_names: Vec::new(),
            default_save_folder: None,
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

pub fn full_save_folder(folder: &Path) -> io::Result<()> {
    if folder.is_absolute() {
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, format!("the save folder {} is not a full path; choose the folder again", folder.display())))
}

pub fn default_save_folder() -> PathBuf {
    platform::captures_dir().unwrap_or_else(|_| unplaced().join("captures"))
}

impl RecorderSettings {
    pub fn choose_compression(&mut self, compression: crate::compression::Compression) {
        self.compression = compression;
    }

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
        let loaded = Self::load_from(&Self::path_in(folders)?)?;
        Ok(Self { default_save_folder: folders.captures().ok(), ..loaded })
    }
    pub fn load_from(path: &Path) -> io::Result<Self> {
        let settings: Self = match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        settings.validated(path)
    }
    fn validated(self, path: &Path) -> io::Result<Self> {
        for folder in self.save_folder.iter().chain(&self.earlier_save_folders) {
            full_save_folder(folder).map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", path.display())))?;
        }
        Ok(self)
    }
    fn write_under(&self, receipt: &crate::exit::Receipt<'_>, path: &Path) -> io::Result<crate::exit::Applied> {
        receipt.replace(path, |out| serde_json::to_writer_pretty(out, self).map_err(io::Error::from))
    }

    pub fn update<T>(change: impl FnOnce(&mut Self) -> T) -> io::Result<crate::exit::Applied<Self, T>> {
        Self::update_in(platform::process(), change)
    }
    pub fn update_in<T>(folders: &platform::Folders, change: impl FnOnce(&mut Self) -> T) -> io::Result<crate::exit::Applied<Self, T>> {
        let default = folders.captures().ok();
        Self::hold_at(&Self::path_in(folders)?, |held| held.update_from(default, change))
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

    pub fn effective_save_folder(&self) -> PathBuf {
        self.save_folder.clone().or_else(|| self.default_save_folder.clone()).unwrap_or_else(default_save_folder)
    }

    pub fn choose_save_folder(&mut self, folder: PathBuf) -> io::Result<()> {
        full_save_folder(&folder)?;
        let before = self.effective_save_folder();
        if !same_path(&before, &folder)
            && !self
                .earlier_save_folders
                .iter()
                .any(|earlier| same_path(earlier, &before))
        {
            self.earlier_save_folders.push(before);
        }
        self.earlier_save_folders
            .retain(|earlier| !same_path(earlier, &folder));
        self.save_folder = Some(folder);
        Ok(())
    }

    pub fn session_roots(&self) -> Vec<PathBuf> {
        let current = self.effective_save_folder();
        let mut roots = Vec::with_capacity(1 + self.earlier_save_folders.len());
        roots.extend(
            self.earlier_save_folders
                .iter()
                .filter(|earlier| !same_path(earlier, &current))
                .cloned(),
        );
        roots.insert(0, current);
        roots
    }

    pub fn keep_session_root(&mut self, root: PathBuf) -> bool {
        if self
            .session_roots()
            .iter()
            .any(|known| same_path(known, &root))
        {
            return false;
        }
        self.earlier_save_folders.push(root);
        true
    }

    pub fn forget_save_folder(&mut self, folder: &Path) {
        self.earlier_save_folders
            .retain(|earlier| !same_path(earlier, folder));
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
    pub fn update<T>(&self, change: impl FnOnce(&mut RecorderSettings) -> T) -> io::Result<crate::exit::Applied<RecorderSettings, T>> {
        self.update_from(None, change)
    }
    fn update_from<T>(&self, default: Option<PathBuf>, change: impl FnOnce(&mut RecorderSettings) -> T) -> io::Result<crate::exit::Applied<RecorderSettings, T>> {
        let mut settings = RecorderSettings { default_save_folder: default, ..RecorderSettings::load_from(self.path)? };
        let result = change(&mut settings);
        settings.campaigns.retain(|_, choice| !choice.is_empty());
        let settings = settings.validated(self.path)?;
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
    fn a_relative_save_folder_is_refused_when_loaded_and_when_chosen() {
        let folder = scratch("relative");
        for text in [r#"{"saveFolder":"captures"}"#, r#"{"earlierSaveFolders":["captures"]}"#] {
            let path = folder.join("settings.json");
            fs::write(&path, text).unwrap();
            let refused = RecorderSettings::load_from(&path).expect_err(text).to_string();
            assert!(refused.contains("captures") && refused.contains("full path"), "{refused}");
        }
        let mut settings = RecorderSettings::default();
        let refused = settings.choose_save_folder(PathBuf::from("captures")).expect_err("a relative choice is refused").to_string();
        assert!(refused.contains("captures") && refused.contains("full path"), "{refused}");
        assert_eq!((&settings.save_folder, &settings.earlier_save_folders), (&None, &Vec::new()));
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn an_update_publishes_only_valid_settings_and_takes_its_default_from_its_layout() {
        let folder = scratch("validated");
        let path = folder.join("settings.json");
        let refused = RecorderSettings::update_at(&path, |settings| settings.keep_session_root("relative".into()))
            .expect_err("an update that makes a relative folder is refused")
            .to_string();
        assert!(refused.contains("relative") && refused.contains("full path"), "{refused}");
        assert!(RecorderSettings::load_from(&path).is_ok());
        let folders = platform::Folders::under(&folder, &folder);
        let chosen = folder.join("chosen");
        RecorderSettings::update_in(&folders, |settings| settings.choose_save_folder(chosen.clone())).unwrap().result.unwrap();
        let saved = RecorderSettings::load_in(&folders).unwrap();
        assert_eq!(saved.earlier_save_folders, [folders.captures().unwrap()]);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn settings_are_read_where_their_folder_was_located() {
        let root = scratch("located");
        let folder = root.join(platform::Layout::CURRENT.app_folder()).join("recorder");
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("settings.json"), r#"{"autoSave":false}"#).unwrap();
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
    fn earlier_save_folders_stay_session_roots_until_forgotten() {
        let root = scratch("save-folders");
        let path = root.join("settings.json");
        let default = default_save_folder();
        let folder = |windows: &str, unix: &str| PathBuf::from(if cfg!(windows) { windows } else { unix });
        let settings = RecorderSettings::update_at(&path, |settings| {
            settings.choose_save_folder(folder(r"C:\first", "/first")).unwrap();
        })
        .unwrap()
        .value;
        assert_eq!(
            settings.session_roots(),
            [folder(r"C:\first", "/first"), default.clone()]
        );
        let settings = RecorderSettings::update_at(&path, |settings| {
            settings.choose_save_folder(folder(r"C:\second", "/second")).unwrap();
            settings.choose_save_folder(folder(r"c:/SECOND", "/second/")).unwrap();
        })
        .unwrap()
        .value;
        assert_eq!(
            settings.session_roots(),
            [
                folder("c:/SECOND", "/second/"),
                default.clone(),
                folder(r"C:\first", "/first")
            ]
        );
        let mut chosen = settings;
        chosen.choose_save_folder(folder(r"C:\FIRST", "/first/")).unwrap();
        assert_eq!(
            chosen.session_roots(),
            [
                folder(r"C:\FIRST", "/first/"),
                default.clone(),
                folder("c:/SECOND", "/second/")
            ]
        );
        let settings = RecorderSettings::update_at(&path, |settings| {
            settings.forget_save_folder(&folder(r"c:\First", "/first"));
            settings.forget_save_folder(&default);
        })
        .unwrap()
        .value;
        assert_eq!(settings.session_roots(), [folder("c:/SECOND", "/second/")]);
        assert_eq!(RecorderSettings::load_from(&path).unwrap(), settings);
        let mut kept = settings;
        assert!(!kept.keep_session_root(folder(r"\\?\C:\Second", "/second")));
        assert!(kept.keep_session_root(folder(r"C:\first", "/first")));
        assert!(!kept.keep_session_root(folder("c:/first", "/first/")));
        assert_eq!(
            kept.session_roots(),
            [folder("c:/SECOND", "/second/"), folder(r"C:\first", "/first")]
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn capture_mode_is_saved_by_name_and_unknown_names_are_refused() {
        let root = scratch("capture-mode");
        let path = root.join("settings.json");
        let _ = RecorderSettings::update_at(&path, |settings| settings.capture_mode = CaptureMode::Map)
            .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(r#""captureMode": "map""#), "{saved}");
        assert_eq!(
            RecorderSettings::load_from(&path).unwrap().capture_mode,
            CaptureMode::Map
        );
        fs::write(&path, br#"{"captureMode":"light"}"#).unwrap();
        assert!(RecorderSettings::load_from(&path).is_err());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn old_compression_keys_are_ignored_and_auto_compress_is_on_until_turned_off() {
        use crate::compression::Compression;
        let root = scratch("compression");
        let path = root.join("settings.json");
        for old in [&br#"{"blockCompression":"high"}"#[..], br#"{"compression":"high"}"#] {
            fs::write(&path, old).unwrap();
            let loaded = RecorderSettings::load_from(&path).unwrap();
            assert_eq!((loaded.compression, loaded.auto_compress), (Compression::Low, true));
        }
        let _ = RecorderSettings::update_at(&path, |settings| {
            settings.choose_compression(Compression::High);
            settings.auto_compress = false;
        })
        .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(saved.contains(r#""liveCompression": "high""#) && saved.contains(r#""autoCompress": false"#), "{saved}");
        let loaded = RecorderSettings::load_from(&path).unwrap();
        assert_eq!((loaded.compression, loaded.auto_compress), (Compression::High, false));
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
            let _ = held.update(|settings| settings.auto_compress = false)?;
            held.update(|settings| settings.record_every_campaign = false)
        });
        assert!(written.is_ok(), "neither the save nor its compensating write asks for a second permit: {written:?}");
        let saved = RecorderSettings::load_from(&path).unwrap();
        assert!(!saved.auto_compress && !saved.record_every_campaign);
        let refused = RecorderSettings::hold_under(&exit, &path, |held| held.update(|_| ())).unwrap_err();
        assert_eq!(refused.to_string(), crate::exit::CLOSED, "an operation that begins after the close is refused whole");
        fs::remove_dir_all(root).unwrap();
    }
}

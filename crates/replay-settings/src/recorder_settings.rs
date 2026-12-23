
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

pub fn folder_in(root: &Path, name: Option<&str>) -> PathBuf {
    let plain = |name: &&str| {
        let mut components = Path::new(name).components();
        matches!(components.next(), Some(std::path::Component::Normal(_))) && components.next().is_none()
    };
    name.filter(plain).map_or_else(|| root.to_path_buf(), |name| root.join(name))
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

fn chosen_cache() -> Option<PathBuf> {
    std::env::var_os("BATTLEPLAN_CACHE").filter(|path| !path.is_empty()).map(PathBuf::from)
}

pub fn cache_directory() -> PathBuf {
    chosen_cache().unwrap_or_else(directory)
}

pub fn content_cache_directory() -> PathBuf {
    chosen_cache().or_else(|| platform::process().content_cache().ok()).unwrap_or_else(directory)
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
    pub(crate) fn update_in<T>(folders: &platform::Folders, change: impl FnOnce(&mut Self) -> T) -> io::Result<crate::exit::Applied<Self, T>> {
        Self::hold_at(&Self::path_in(folders)?, |held| held.update(change))
    }
    pub fn update_at<T>(path: &Path, change: impl FnOnce(&mut Self) -> T) -> io::Result<crate::exit::Applied<Self, T>> {
        Self::hold_at(path, |held| held.update(change))
    }
    pub fn hold_at<T>(path: &Path, work: impl FnOnce(&Held<'_>) -> io::Result<T>) -> io::Result<T> {
        Self::hold_under(&crate::exit::EXIT, path, work)
    }
    pub(crate) fn hold_under<T>(exit: &crate::exit::Exit, path: &Path, work: impl FnOnce(&Held<'_>) -> io::Result<T>) -> io::Result<T> {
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

    pub fn campaign_folder(&self, root: &Path, campaign: &str) -> PathBuf {
        folder_in(root, self.campaigns.get(campaign).and_then(|choice| choice.folder.as_deref()))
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

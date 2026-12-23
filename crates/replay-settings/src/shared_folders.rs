use crate::{
    exit::{Applied, EXIT, Exit, Receipt, What},
    recorder_settings::same_path,
};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

pub const FILE: &str = "folders.json";
const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedFolders {
    pub version: u32,
    pub recordings: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_recordings: Vec<PathBuf>,
    pub user: Option<PathBuf>,
}

impl Default for SharedFolders {
    fn default() -> Self {
        Self { version: VERSION, recordings: None, earlier_recordings: Vec::new(), user: None }
    }
}

fn not_full(what: &str, path: &Path) -> String {
    format!("the {what} {} is not a full path, so it was ignored", path.display())
}

fn full(what: &str, path: Option<PathBuf>, warnings: &mut Vec<String>) -> Option<PathBuf> {
    let path = path?;
    if path.is_absolute() {
        return Some(path);
    }
    warnings.push(not_full(what, &path));
    None
}

impl SharedFolders {
    fn validated(mut self, warnings: &mut Vec<String>) -> Self {
        self.recordings = full("recordings folder", self.recordings.take(), warnings);
        self.user = full("Paradox user folder", self.user.take(), warnings);
        self.earlier_recordings = std::mem::take(&mut self.earlier_recordings).into_iter().filter_map(|path| full("earlier recordings folder", Some(path), warnings)).collect();
        self
    }

    pub fn effective_recordings(&self, default: &Path) -> PathBuf {
        self.recordings.clone().unwrap_or_else(|| default.to_path_buf())
    }

    pub fn choose_recordings(&mut self, folder: PathBuf, default: &Path) -> io::Result<()> {
        if !folder.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, not_full("recordings folder", &folder)));
        }
        let before = self.effective_recordings(default);
        if !same_path(&before, &folder) && !self.earlier_recordings.iter().any(|earlier| same_path(earlier, &before)) {
            self.earlier_recordings.push(before);
        }
        self.earlier_recordings.retain(|earlier| !same_path(earlier, &folder));
        self.recordings = Some(folder);
        Ok(())
    }

    pub fn session_roots(&self, default: &Path) -> Vec<PathBuf> {
        let current = self.effective_recordings(default);
        let mut roots = vec![current.clone()];
        roots.extend(self.earlier_recordings.iter().filter(|earlier| !same_path(earlier, &current)).cloned());
        roots
    }

    pub fn keep_session_root(&mut self, root: PathBuf, default: &Path) -> bool {
        if self.session_roots(default).iter().any(|known| same_path(known, &root)) {
            return false;
        }
        self.earlier_recordings.push(root);
        true
    }

    pub fn forget_recordings(&mut self, folder: &Path) {
        self.earlier_recordings.retain(|earlier| !same_path(earlier, folder));
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecorderFile {
    #[serde(default)]
    save_folder: Option<PathBuf>,
    #[serde(default)]
    earlier_save_folders: Vec<PathBuf>,
    #[serde(default)]
    user_folder: Option<PathBuf>,
}

pub(crate) fn from_recorder(path: &Path) -> (SharedFolders, Vec<String>) {
    let mut warnings = Vec::new();
    let read = match fs::read(path) {
        Ok(bytes) => serde_json::from_slice::<RecorderFile>(&bytes).map_err(|error| error.to_string()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(RecorderFile::default()),
        Err(error) => Err(error.to_string()),
    };
    let file = read.unwrap_or_else(|why| {
        warnings.push(format!("BattlePlan Recorder’s settings {} were unreadable, so their folders counted as unset: {why}", path.display()));
        RecorderFile::default()
    });
    let recordings = full("BattlePlan Recorder save folder", file.save_folder, &mut warnings);
    let user = full("BattlePlan Recorder Paradox user folder", file.user_folder, &mut warnings);
    let mut earlier: Vec<PathBuf> = Vec::new();
    for folder in file.earlier_save_folders.into_iter().filter_map(|folder| full("earlier save folder", Some(folder), &mut warnings)) {
        if !earlier.iter().any(|known| same_path(known, &folder)) && !recordings.as_ref().is_some_and(|chosen| same_path(chosen, &folder)) {
            earlier.push(folder);
        }
    }
    (SharedFolders { version: VERSION, recordings, earlier_recordings: earlier, user }, warnings)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub folders: SharedFolders,
    pub warnings: Vec<String>,
    pub migrated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Store {
    pub path: PathBuf,
    pub recorder: PathBuf,
    pub default_recordings: PathBuf,
}

pub type Stamp = Option<(std::time::SystemTime, u64)>;

impl Store {
    pub fn in_folders(folders: &platform::Folders) -> io::Result<Self> {
        let data = folders.data()?;
        Ok(Self { path: data.join(FILE), recorder: data.join("recorder").join("settings.json"), default_recordings: folders.captures()? })
    }

    pub fn process() -> io::Result<Self> {
        Self::in_folders(platform::process())
    }

    pub fn stamp(&self) -> Stamp {
        let meta = fs::metadata(&self.path).ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    fn lock_path(&self) -> PathBuf {
        let mut lock = self.path.as_os_str().to_owned();
        lock.push(".lock");
        PathBuf::from(lock)
    }

    fn load(&self) -> io::Result<Option<Read>> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(io::Error::new(error.kind(), format!("{}: {error}", self.path.display()))),
        };
        let folders: SharedFolders = serde_json::from_slice(&bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, format!("{}: {error}", self.path.display())))?;
        if folders.version > VERSION {
            return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is version {}, newer than this build reads ({VERSION})", self.path.display(), folders.version)));
        }
        let mut warnings = Vec::new();
        let folders = folders.validated(&mut warnings);
        Ok(Some(Read { folders, warnings: warnings.into_iter().map(|warning| format!("{}: {warning}", self.path.display())).collect(), migrated: false }))
    }

    fn write(&self, receipt: &Receipt<'_>, folders: &SharedFolders) -> io::Result<Applied> {
        receipt.replace(&self.path, |out| serde_json::to_writer_pretty(out, folders).map_err(io::Error::from))
    }

    fn migrate(&self, receipt: &Receipt<'_>) -> io::Result<Read> {
        if let Some(read) = self.load()? {
            return Ok(read);
        }
        let (folders, warnings) = from_recorder(&self.recorder);
        let _ = self.write(receipt, &folders)?.logged("the shared folders");
        Ok(Read { folders, warnings, migrated: true })
    }

    pub fn read(&self) -> io::Result<Read> {
        self.read_under(&EXIT)
    }

    pub fn peek(&self) -> io::Result<SharedFolders> {
        Ok(match self.load()? {
            Some(read) => read.folders,
            None => from_recorder(&self.recorder).0,
        })
    }

    pub fn read_under(&self, exit: &Exit) -> io::Result<Read> {
        if let Some(read) = self.load()? {
            return Ok(read);
        }
        exit.under_lock(&self.lock_path(), What::Change, |receipt| self.migrate(receipt))
    }

    pub fn change<T>(&self, change: impl FnOnce(&mut SharedFolders) -> io::Result<T>) -> io::Result<Applied<SharedFolders, T>> {
        self.change_under(&EXIT, change)
    }

    pub(crate) fn change_under<T>(&self, exit: &Exit, change: impl FnOnce(&mut SharedFolders) -> io::Result<T>) -> io::Result<Applied<SharedFolders, T>> {
        exit.under_lock(&self.lock_path(), What::Change, |receipt| {
            let mut folders = self.migrate(receipt)?.folders;
            let result = change(&mut folders)?;
            let applied = self.write(receipt, &folders)?;
            Ok(applied.with(folders, result))
        })
    }

    pub fn choose_recordings(&self, folder: PathBuf) -> io::Result<Applied<SharedFolders, ()>> {
        let default = self.default_recordings.clone();
        self.change(|folders| folders.choose_recordings(folder, &default))
    }

    pub fn effective_recordings(&self, folders: &SharedFolders) -> PathBuf {
        folders.effective_recordings(&self.default_recordings)
    }
}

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

pub fn from_recorder(path: &Path) -> (SharedFolders, Vec<String>) {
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

    pub fn change_under<T>(&self, exit: &Exit, change: impl FnOnce(&mut SharedFolders) -> io::Result<T>) -> io::Result<Applied<SharedFolders, T>> {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier};

    fn scratch(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("battleplan-shared-folders-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn store(root: &Path) -> Store {
        Store { path: root.join("local").join(FILE), recorder: root.join("local").join("recorder").join("settings.json"), default_recordings: root.join("local").join("captures") }
    }

    #[test]
    fn unreadable_recorder_settings_count_as_unset_and_paths_that_arent_full_are_ignored_by_name() {
        let root = scratch("unreadable");
        let store = store(&root);
        fs::create_dir_all(store.recorder.parent().unwrap()).unwrap();
        fs::write(&store.recorder, b"{ not json").unwrap();
        let read = store.read_under(&Exit::new()).unwrap();
        assert!(read.migrated);
        assert_eq!(read.folders, SharedFolders::default());
        assert!(read.warnings.iter().any(|warning| warning.starts_with("BattlePlan Recorder’s settings") && warning.contains("were unreadable")), "{:?}", read.warnings);
        fs::remove_file(&store.path).unwrap();
        let paradox = root.join("Paradox");
        let recorder = serde_json::json!({ "saveFolder": "captures", "userFolder": paradox, "earlierSaveFolders": ["relative"] });
        fs::write(&store.recorder, recorder.to_string()).unwrap();
        let read = store.read_under(&Exit::new()).unwrap();
        assert_eq!((read.folders.recordings, read.folders.user.as_deref()), (None, Some(paradox.as_path())));
        assert!(read.folders.earlier_recordings.is_empty());
        assert!(read.warnings.iter().any(|warning| warning.contains("save folder captures is not a full path")), "{:?}", read.warnings);
        assert!(read.warnings.iter().any(|warning| warning.contains("earlier save folder relative is not a full path")), "{:?}", read.warnings);
        fs::write(&store.path, br#"{"version":1,"recordings":"relative","user":null}"#).unwrap();
        let read = store.read_under(&Exit::new()).unwrap();
        assert_eq!(read.folders.recordings, None);
        assert!(read.warnings.iter().any(|warning| warning.contains("recordings folder relative is not a full path")), "{:?}", read.warnings);
        fs::write(&store.path, b"garbage").unwrap();
        assert!(store.read_under(&Exit::new()).is_err(), "an unreadable shared file is reported, never overwritten by a read");
        assert_eq!(fs::read(&store.path).unwrap(), b"garbage");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_first_reader_imports_the_released_recorders_folders_once_and_later_reads_change_nothing() {
        let root = scratch("once");
        let store = store(&root);
        fs::create_dir_all(store.recorder.parent().unwrap()).unwrap();
        let saves = root.join("saves");
        let user = root.join("paradox");
        let released = serde_json::json!({"autoSave": true, "saveFolder": saves, "earlierSaveFolders": [root.join("older"), root.join("OLDER"), saves], "userFolder": user});
        fs::write(&store.recorder, serde_json::to_vec(&released).unwrap()).unwrap();
        let first = store.read_under(&Exit::new()).unwrap();
        assert_eq!((first.migrated, first.folders.recordings.as_deref(), first.folders.user.as_deref()), (true, Some(saves.as_path()), Some(user.as_path())));
        let older = if cfg!(windows) { vec![root.join("older")] } else { vec![root.join("older"), root.join("OLDER")] };
        assert_eq!(first.folders.earlier_recordings, older, "earlier folders are kept once, and the chosen one isn’t earlier");
        let written = fs::read(&store.path).unwrap();
        fs::write(&store.recorder, b"{}").unwrap();
        let again = store.read_under(&Exit::new()).unwrap();
        assert_eq!((again.migrated, &again.folders), (false, &first.folders));
        assert_eq!(fs::read(&store.path).unwrap(), written, "a second read writes nothing");
        assert_eq!(fs::read(&store.recorder).unwrap(), b"{}", "the recorder’s own file is never rewritten");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn two_processes_racing_the_first_run_write_the_shared_file_once() {
        let root = scratch("race");
        let store = Arc::new(store(&root));
        fs::create_dir_all(store.recorder.parent().unwrap()).unwrap();
        fs::write(&store.recorder, serde_json::to_vec(&serde_json::json!({"saveFolder": root.join("saves")})).unwrap()).unwrap();
        let barrier = Arc::new(Barrier::new(8));
        let reads: Vec<Read> = (0..8)
            .map(|_| {
                let (store, barrier) = (Arc::clone(&store), Arc::clone(&barrier));
                std::thread::spawn(move || {
                    let exit = Exit::new();
                    barrier.wait();
                    store.read_under(&exit).unwrap()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect();
        assert_eq!(reads.iter().filter(|read| read.migrated).count(), 1, "exactly one reader migrates");
        assert!(reads.iter().all(|read| read.folders == reads[0].folders));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn choosing_a_recordings_folder_keeps_the_previous_one_as_a_session_root() {
        let root = scratch("choose");
        let store = store(&root);
        let exit = Exit::new();
        let default = store.default_recordings.clone();
        let chosen = root.join("chosen");
        let applied = store.change_under(&exit, |folders| folders.choose_recordings(chosen.clone(), &default)).unwrap();
        assert_eq!(applied.value.recordings.as_deref(), Some(chosen.as_path()));
        assert_eq!(applied.value.earlier_recordings, std::slice::from_ref(&default), "the default it replaced is still searched for waiting sessions");
        assert_eq!(applied.value.session_roots(&default), [chosen.clone(), default.clone()]);
        let back = store.change_under(&exit, |folders| folders.choose_recordings(default.clone(), &default)).unwrap().value;
        assert_eq!((back.recordings.as_deref(), back.earlier_recordings.as_slice()), (Some(default.as_path()), std::slice::from_ref(&chosen)), "the chosen folder leaves the earlier list");
        let refused = store.change_under(&exit, |folders| folders.choose_recordings(PathBuf::from("relative"), &default));
        assert!(refused.unwrap_err().to_string().contains("not a full path"));
        assert_eq!(store.read_under(&exit).unwrap().folders, back, "a refused choice writes nothing");
        let mut kept = back.clone();
        assert!(kept.keep_session_root(root.join("other"), &default));
        if cfg!(windows) {
            assert!(!kept.keep_session_root(root.join("OTHER"), &default), "a folder differing only in case is the same folder on Windows");
        }
        kept.forget_recordings(&root.join("other"));
        assert_eq!(kept, back);
        fs::remove_dir_all(root).unwrap();
    }
}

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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Source {
    #[default]
    Neither,
    Battleplan,
    Recorder,
    Both,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Merged {
    pub recordings_from: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battleplan_recordings: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorder_recordings: Option<PathBuf>,
    pub user_from: Source,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battleplan_user: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorder_user: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes: Vec<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub noticed: bool,
}

impl Merged {
    pub fn library_changed(&self) -> Option<(&Path, &Path)> {
        match (self.recordings_from, &self.battleplan_recordings, &self.recorder_recordings) {
            (Source::Recorder, Some(battleplan), Some(recorder)) if !self.noticed => Some((battleplan, recorder)),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedFolders {
    pub version: u32,
    pub recordings: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_recordings: Vec<PathBuf>,
    pub user: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub merged: Option<Merged>,
}

impl Default for SharedFolders {
    fn default() -> Self {
        Self { version: VERSION, recordings: None, earlier_recordings: Vec::new(), user: None, merged: None }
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

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Legacy {
    pub recordings: Option<PathBuf>,
    pub earlier: Vec<PathBuf>,
    pub user: Option<PathBuf>,
    pub unread: Option<String>,
}

#[derive(Deserialize)]
struct BattleplanFile {
    #[serde(default)]
    document: BattleplanDocument,
}

#[derive(Default, Deserialize)]
struct BattleplanDocument {
    #[serde(default)]
    folders: BattleplanFolders,
}

#[derive(Default, Deserialize)]
struct BattleplanFolders {
    #[serde(default)]
    user: Option<PathBuf>,
    #[serde(default)]
    recordings: Option<PathBuf>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecorderFile {
    #[serde(default)]
    save_folder: Option<PathBuf>,
    #[serde(default)]
    earlier_save_folders: Vec<PathBuf>,
    #[serde(default)]
    user_folder: Option<PathBuf>,
}

fn read_legacy<T: for<'de> Deserialize<'de>>(path: &Path, take: impl FnOnce(T) -> Legacy) -> Legacy {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Legacy::default(),
        Err(error) => return Legacy { unread: Some(format!("{}: {error}", path.display())), ..Legacy::default() },
    };
    match serde_json::from_slice::<T>(&bytes) {
        Ok(file) => take(file),
        Err(error) => Legacy { unread: Some(format!("{}: {error}", path.display())), ..Legacy::default() },
    }
}

pub fn battleplan_legacy(path: &Path) -> Legacy {
    read_legacy(path, |file: BattleplanFile| Legacy { recordings: file.document.folders.recordings, earlier: Vec::new(), user: file.document.folders.user, unread: None })
}

pub fn recorder_legacy(path: &Path) -> Legacy {
    read_legacy(path, |file: RecorderFile| Legacy { recordings: file.save_folder, earlier: file.earlier_save_folders, user: file.user_folder, unread: None })
}

fn pick(battleplan: Option<PathBuf>, recorder: Option<PathBuf>, wins: Source, exists: &dyn Fn(&Path) -> bool) -> (Option<PathBuf>, Source) {
    match (battleplan, recorder) {
        (None, None) => (None, Source::Neither),
        (Some(battleplan), None) => (Some(battleplan), Source::Battleplan),
        (None, Some(recorder)) => (Some(recorder), Source::Recorder),
        (Some(battleplan), Some(recorder)) if same_path(&battleplan, &recorder) => (Some(recorder), Source::Both),
        (Some(battleplan), Some(recorder)) => {
            let (first, second) = match wins {
                Source::Battleplan => ((battleplan, Source::Battleplan), (recorder, Source::Recorder)),
                _ => ((recorder, Source::Recorder), (battleplan, Source::Battleplan)),
            };
            let chosen = if !exists(&first.0) && exists(&second.0) { second } else { first };
            (Some(chosen.0), chosen.1)
        }
    }
}

pub fn merge(battleplan: Legacy, recorder: Legacy, exists: &dyn Fn(&Path) -> bool) -> SharedFolders {
    let mut notes = Vec::new();
    notes.extend(battleplan.unread.iter().map(|unread| format!("BattlePlan’s settings were unreadable, so their folders counted as unset: {unread}")));
    notes.extend(recorder.unread.iter().map(|unread| format!("BattlePlan Recorder’s settings were unreadable, so their folders counted as unset: {unread}")));
    let b_recordings = full("BattlePlan recordings folder", battleplan.recordings, &mut notes);
    let r_recordings = full("BattlePlan Recorder save folder", recorder.recordings, &mut notes);
    let b_user = full("BattlePlan Paradox user folder", battleplan.user, &mut notes);
    let r_user = full("BattlePlan Recorder Paradox user folder", recorder.user, &mut notes);
    let (recordings, recordings_from) = pick(b_recordings.clone(), r_recordings.clone(), Source::Recorder, exists);
    let (user, user_from) = pick(b_user.clone(), r_user.clone(), Source::Battleplan, exists);
    let mut earlier: Vec<PathBuf> = Vec::new();
    for folder in recorder.earlier.into_iter().filter_map(|folder| full("earlier save folder", Some(folder), &mut notes)) {
        if !earlier.iter().any(|known| same_path(known, &folder)) && !recordings.as_ref().is_some_and(|chosen| same_path(chosen, &folder)) {
            earlier.push(folder);
        }
    }
    if recordings_from == Source::Battleplan
        && let Some(recorder) = &r_recordings
        && !earlier.iter().any(|known| same_path(known, recorder))
    {
        earlier.push(recorder.clone());
    }
    let merged = Merged {
        recordings_from,
        battleplan_recordings: b_recordings,
        recorder_recordings: r_recordings,
        user_from,
        battleplan_user: b_user,
        recorder_user: r_user,
        notes,
        noticed: false,
    };
    SharedFolders { version: VERSION, recordings, earlier_recordings: earlier, user, merged: Some(merged) }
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
    pub battleplan: PathBuf,
    pub recorder: PathBuf,
    pub default_recordings: PathBuf,
}

pub type Stamp = Option<(std::time::SystemTime, u64)>;

impl Store {
    pub fn in_folders(folders: &platform::Folders) -> io::Result<Self> {
        let data = folders.data()?;
        Ok(Self { path: data.join(FILE), battleplan: folders.config()?.join("settings.json"), recorder: data.join("recorder").join("settings.json"), default_recordings: folders.captures()? })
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
        let folders = merge(battleplan_legacy(&self.battleplan), recorder_legacy(&self.recorder), &|path| path.is_dir());
        let _ = self.write(receipt, &folders)?.logged("the shared folders");
        Ok(Read { folders, warnings: Vec::new(), migrated: true })
    }

    pub fn read(&self) -> io::Result<Read> {
        self.read_under(&EXIT)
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
        let root = std::env::temp_dir().join(format!("battleplan-shared-folders-{name}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn store(root: &Path) -> Store {
        Store { path: root.join("local").join(FILE), battleplan: root.join("roaming").join("settings.json"), recorder: root.join("local").join("recorder").join("settings.json"), default_recordings: root.join("local").join("captures") }
    }

    fn set(path: &str) -> Option<PathBuf> {
        Some(PathBuf::from(path))
    }

    fn legacy(recordings: Option<PathBuf>, user: Option<PathBuf>) -> Legacy {
        Legacy { recordings, user, ..Legacy::default() }
    }

    #[test]
    fn the_recordings_folder_merges_with_the_recorders_choice_winning_unless_it_is_missing() {
        let all = |_: &Path| true;
        let only = |kept: &'static str| move |path: &Path| same_path(path, Path::new(kept));
        let cases: [(Option<PathBuf>, Option<PathBuf>, &dyn Fn(&Path) -> bool, Option<PathBuf>, Source); 7] = [
            (None, None, &all, None, Source::Neither),
            (set(r"E:\Library"), None, &all, set(r"E:\Library"), Source::Battleplan),
            (None, set(r"D:\Recordings"), &all, set(r"D:\Recordings"), Source::Recorder),
            (set(r"D:\RECORDINGS"), set(r"\\?\d:\Recordings"), &all, set(r"\\?\d:\Recordings"), Source::Both),
            (set(r"E:\Library"), set(r"D:\Recordings"), &all, set(r"D:\Recordings"), Source::Recorder),
            (set(r"E:\Library"), set(r"D:\Recordings"), &only(r"E:\Library"), set(r"E:\Library"), Source::Battleplan),
            (set(r"E:\Library"), set(r"D:\Recordings"), &only(r"D:\Recordings"), set(r"D:\Recordings"), Source::Recorder),
        ];
        for (at, (battleplan, recorder, exists, recordings, from)) in cases.into_iter().enumerate() {
            let merged = merge(legacy(battleplan.clone(), None), legacy(recorder.clone(), None), exists);
            assert_eq!((&merged.recordings, merged.merged.as_ref().map(|merged| merged.recordings_from)), (&recordings, Some(from)), "row {at}");
        }
        let neither = merge(legacy(set(r"E:\Library"), None), legacy(set(r"D:\Recordings"), None), &|_| false);
        assert_eq!(neither.recordings, set(r"D:\Recordings"), "when neither exists the recorder’s folder still wins");
    }

    #[test]
    fn the_user_folder_merges_with_battleplans_choice_winning_unless_it_is_missing() {
        let all = |_: &Path| true;
        let only = |kept: &'static str| move |path: &Path| same_path(path, Path::new(kept));
        let cases: [(Option<PathBuf>, Option<PathBuf>, &dyn Fn(&Path) -> bool, Option<PathBuf>, Source); 8] = [
            (None, None, &all, None, Source::Neither),
            (set(r"C:\B"), None, &all, set(r"C:\B"), Source::Battleplan),
            (None, set(r"C:\R"), &all, set(r"C:\R"), Source::Recorder),
            (set(r"c:\same"), set(r"C:\SAME"), &all, set(r"C:\SAME"), Source::Both),
            (set(r"C:\B"), set(r"C:\R"), &all, set(r"C:\B"), Source::Battleplan),
            (set(r"C:\B"), set(r"C:\R"), &only(r"C:\R"), set(r"C:\R"), Source::Recorder),
            (set(r"C:\B"), set(r"C:\R"), &only(r"C:\B"), set(r"C:\B"), Source::Battleplan),
            (set(r"C:\B"), set(r"C:\R"), &|_| false, set(r"C:\B"), Source::Battleplan),
        ];
        for (at, (battleplan, recorder, exists, user, from)) in cases.into_iter().enumerate() {
            let merged = merge(legacy(None, battleplan), legacy(None, recorder), exists);
            assert_eq!((&merged.user, merged.merged.as_ref().map(|merged| merged.user_from)), (&user, Some(from)), "row {at}");
        }
    }

    #[test]
    fn earlier_folders_come_from_the_recorder_and_a_battleplan_win_keeps_the_recorders_sessions_findable() {
        let recorder = Legacy { recordings: set(r"D:\Recordings"), earlier: vec![PathBuf::from(r"C:\Old"), PathBuf::from(r"c:\old"), PathBuf::from(r"D:\Recordings")], ..Legacy::default() };
        let merged = merge(legacy(set(r"E:\Library"), None), recorder.clone(), &|_| true);
        assert_eq!(merged.earlier_recordings, [PathBuf::from(r"C:\Old")], "BattlePlan’s former folder is never added and the chosen one isn’t earlier");
        let notice = merged.merged.as_ref().unwrap().library_changed();
        assert_eq!(notice, Some((Path::new(r"E:\Library"), Path::new(r"D:\Recordings"))), "BattlePlan tells the user its library moved");
        let missing = merge(legacy(set(r"E:\Library"), None), recorder, &|path| same_path(path, Path::new(r"E:\Library")));
        assert_eq!(missing.earlier_recordings, [PathBuf::from(r"C:\Old"), PathBuf::from(r"D:\Recordings")], "the recorder’s folder stays a session root");
        assert_eq!(missing.merged.unwrap().library_changed(), None);
    }

    #[test]
    fn unreadable_settings_count_as_unset_and_paths_that_arent_full_are_ignored_by_name() {
        let root = scratch("unreadable");
        let store = store(&root);
        fs::create_dir_all(store.battleplan.parent().unwrap()).unwrap();
        fs::create_dir_all(store.recorder.parent().unwrap()).unwrap();
        fs::write(&store.battleplan, b"{ not json").unwrap();
        fs::write(&store.recorder, br#"{"saveFolder":"captures","userFolder":"C:\\Users\\Player\\Paradox","earlierSaveFolders":["relative"]}"#).unwrap();
        let read = store.read_under(&Exit::new()).unwrap();
        assert!(read.migrated);
        assert_eq!((read.folders.recordings, read.folders.user.as_deref()), (None, Some(Path::new(r"C:\Users\Player\Paradox"))));
        assert!(read.folders.earlier_recordings.is_empty());
        let notes = read.folders.merged.unwrap().notes;
        assert!(notes.iter().any(|note| note.starts_with("BattlePlan’s settings were unreadable")), "{notes:?}");
        assert!(notes.iter().any(|note| note.contains("save folder captures is not a full path")), "{notes:?}");
        assert!(notes.iter().any(|note| note.contains("earlier save folder relative is not a full path")), "{notes:?}");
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
    fn the_first_reader_migrates_once_from_both_apps_files_and_later_reads_change_nothing() {
        let root = scratch("once");
        let store = store(&root);
        fs::create_dir_all(store.battleplan.parent().unwrap()).unwrap();
        fs::create_dir_all(store.recorder.parent().unwrap()).unwrap();
        let library = root.join("library");
        let saves = root.join("saves");
        fs::write(&store.battleplan, serde_json::to_vec(&serde_json::json!({"version": 9, "document": {"folders": {"recordings": library, "user": null, "game": "C:\\Game"}}})).unwrap()).unwrap();
        fs::write(&store.recorder, serde_json::to_vec(&serde_json::json!({"saveFolder": saves, "earlierSaveFolders": [root.join("older")]})).unwrap()).unwrap();
        let first = store.read_under(&Exit::new()).unwrap();
        assert_eq!((first.migrated, first.folders.recordings.as_deref()), (true, Some(saves.as_path())), "neither folder exists, so the recorder’s wins");
        assert_eq!(first.folders.earlier_recordings, [root.join("older")]);
        let written = fs::read(&store.path).unwrap();
        fs::write(&store.recorder, b"{}").unwrap();
        let again = store.read_under(&Exit::new()).unwrap();
        assert_eq!((again.migrated, &again.folders), (false, &first.folders));
        assert_eq!(fs::read(&store.path).unwrap(), written, "a second read writes nothing");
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
        assert!(!kept.keep_session_root(root.join("OTHER"), &default) || !cfg!(windows));
        kept.forget_recordings(&root.join("other"));
        assert_eq!(kept, back);
        fs::remove_dir_all(root).unwrap();
    }
}

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::disk_cache::{CACHE_ROOT, Digest, HEADER_LEN, MAGIC, WITNESSED_MAGIC, run_on_writer, written_by};

const STACKS: &str = "stacks";
const LOCKS: &str = ".locks";
const RECORDED: &str = "recorded";
const INSTALLED: &str = "installed-";
const NONE: &str = "none";

pub(crate) type InUse = Arc<Lock>;

#[derive(Debug)]
pub(crate) struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Clone, Debug)]
pub struct SavedIn {
    recorded: PathBuf,
    installed: PathBuf,
    outdated: Vec<PathBuf>,
    in_use: Option<InUse>,
}

pub(crate) struct InstalledFiles {
    pub(crate) digest: [u8; 32],
    pub(crate) game: Option<[u8; 32]>,
}

impl SavedIn {
    pub(crate) fn of(cache_dir: &Path, recorded: Option<[u8; 32]>, files: Option<&InstalledFiles>) -> Option<Self> {
        let root = cache_dir.join(CACHE_ROOT);
        let Some(recorded) = recorded else {
            return Some(Self { recorded: root.clone(), installed: root, outdated: Vec::new(), in_use: None });
        };
        let stack = root.join(STACKS).join(tag(recorded));
        let game = files.and_then(|files| files.game).map(tag);
        let name = files.map_or_else(|| NONE.to_owned(), |files| format!("{}-{}", tag(files.digest), game.as_deref().unwrap_or(NONE)));
        let installed = stack.join(format!("{INSTALLED}{name}"));
        let lock = lock_of(&installed).ok()?;
        let in_use = match lock.0.try_lock_shared() {
            Ok(()) => Some(Arc::new(lock)),
            Err(TryLockError::Error(error)) if means_no_locks(&error) => None,
            Err(_) => return None,
        };
        let is_older = |state: &Path| {
            let files = game.as_ref().and_then(|game| named(state).strip_prefix(INSTALLED)?.strip_suffix(game.as_str())?.strip_suffix('-'));
            *state != *installed && files.is_some_and(is_tag)
        };
        let outdated = folders(&stack).filter(|state| is_older(state)).collect();
        Some(Self { recorded: stack.join(RECORDED), installed, outdated, in_use })
    }

    pub fn entry(&self, namespace: &str, name: &str) -> PathBuf {
        file_in(&self.installed, namespace, name)
    }

    pub fn recorded_entry(&self, namespace: &str, name: &str) -> PathBuf {
        file_in(&self.recorded, namespace, name)
    }

    pub(crate) fn keyed(&self, namespace: &str, name: &str, key: Digest) -> PathBuf {
        let name = format!("{name}-{}", tag(key.bytes));
        if key.of_recording { self.recorded_entry(namespace, &name) } else { self.entry(namespace, &name) }
    }

    pub(crate) fn in_use(&self) -> Option<InUse> {
        self.in_use.clone()
    }

    pub fn tidy_after_the_first_picture(self) {
        let outdated = self.outdated;
        if !outdated.is_empty() {
            run_on_writer(move || outdated.iter().for_each(|state| remove_unused(state)));
        }
    }
}

fn lock_of(state: &Path) -> io::Result<Lock> {
    let stack = state.parent().expect("a state lies in its stack");
    let locks = stack.with_file_name(LOCKS);
    fs::create_dir_all(&locks)?;
    let slot = blake3::hash(format!("{}/{}", named(stack), named(state)).as_bytes()).to_hex();
    OpenOptions::new().create(true).truncate(false).write(true).open(locks.join(&slot[..3])).map(Lock)
}

fn means_no_locks(error: &io::Error) -> bool {
    #[cfg(windows)]
    let unsupported = {
        use windows_sys::Win32::Foundation::{ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED};
        error.raw_os_error().is_some_and(|code| [ERROR_INVALID_FUNCTION, ERROR_NOT_SUPPORTED].contains(&code.cast_unsigned()))
    };
    #[cfg(not(windows))]
    let unsupported = error.kind() == io::ErrorKind::Unsupported;
    unsupported
}

fn remove_unused(state: &Path) {
    if !state.ancestors().take(5).all(is_plain_folder) {
        return;
    }
    let Ok(lock) = lock_of(state) else { return };
    if lock.0.try_lock().is_err() {
        return;
    }
    for namespace in folders(state) {
        for file in files(&namespace).filter(|file| is_ours(file)) {
            let _ = fs::remove_file(file);
        }
        remove_empty(&namespace);
    }
    remove_empty(state);
}

fn remove_empty(folder: &Path) {
    if is_plain_folder(folder) {
        let _ = fs::remove_dir(folder);
    }
}

fn is_ours(file: &Path) -> bool {
    let name = named(file);
    let length = if written_by(name).is_some() {
        MAGIC.len()
    } else if name.strip_suffix(".bin").is_some_and(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))) {
        HEADER_LEN
    } else {
        return false;
    };
    let mut head = Vec::with_capacity(HEADER_LEN);
    let read = File::open(file).and_then(|file| file.take(HEADER_LEN as u64).read_to_end(&mut head));
    read.is_ok() && head.len() >= length && [MAGIC, WITNESSED_MAGIC].iter().any(|magic| head.starts_with(magic))
}

fn is_tag(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn folders(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    held(folder).filter(|path| is_plain_folder(path))
}

fn files(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    held(folder).filter(|path| plain(path).is_some_and(|found| found.is_file()))
}

fn held(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let listing = is_plain_folder(folder).then(|| fs::read_dir(folder).ok()).flatten();
    listing.into_iter().flatten().flatten().map(|entry| entry.path())
}

fn is_plain_folder(path: &Path) -> bool {
    plain(path).is_some_and(|found| found.is_dir())
}

fn plain(path: &Path) -> Option<fs::Metadata> {
    let found = fs::symlink_metadata(path).ok()?;
    #[cfg(windows)]
    let leads_elsewhere = {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        found.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let leads_elsewhere = found.is_symlink();
    (!leads_elsewhere).then_some(found)
}

fn tag(digest: [u8; 32]) -> String {
    format!("{:016x}", u64::from_le_bytes(digest[..8].try_into().expect("eight bytes")))
}

fn file_in(folder: &Path, namespace: &str, name: &str) -> PathBuf {
    folder.join(namespace).join(format!("{name}.bin"))
}

fn named(path: &Path) -> &str {
    path.file_name().and_then(|name| name.to_str()).unwrap_or_default()
}

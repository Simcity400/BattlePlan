use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    sync::Arc,
};

use crate::disk_cache::{CACHE_ROOT, Digest, HEADER_LEN, MAGIC, WITNESSED_MAGIC, run_on_writer};

const STACKS: &str = "stacks";
const RECORDED: &str = "recorded";
const INSTALLED: &str = "installed-";
const NOT_INSTALLED: &str = "none";
const IN_USE: &str = ".in-use";
const USED_BY: &str = ".used-by-";
const TRIES: usize = 3;

#[derive(Clone, Debug)]
pub struct SavedIn {
    stack: Option<PathBuf>,
    recorded: PathBuf,
    installed: PathBuf,
    installation: Option<String>,
    in_use: Option<Arc<File>>,
}

pub(crate) struct InstalledFiles {
    pub(crate) digest: [u8; 32],
    pub(crate) game: Option<[u8; 32]>,
}

impl SavedIn {
    pub(crate) fn of(cache_dir: &Path, recorded: Option<[u8; 32]>, files: Option<&InstalledFiles>) -> Option<Self> {
        let root = cache_dir.join(CACHE_ROOT);
        let Some(recorded) = recorded else {
            return Some(Self { stack: None, recorded: root.clone(), installed: root, installation: None, in_use: None });
        };
        let stack = root.join(STACKS).join(tag(recorded));
        let installed = stack.join(format!("{INSTALLED}{}", files.map_or_else(|| NOT_INSTALLED.to_owned(), |files| tag(files.digest))));
        let installation = files.and_then(|files| files.game).map(tag);
        let in_use = match hold(&installed) {
            Hold::Locked(mark) => Some(Arc::new(mark)),
            Hold::Without => None,
            Hold::BeingRemoved => return None,
        };
        if in_use.is_some() && let Some(installation) = &installation {
            create_mark(&installed.join(format!("{USED_BY}{installation}")));
        }
        Some(Self { stack: Some(stack), recorded: root.join(STACKS).join(tag(recorded)).join(RECORDED), installed, installation, in_use })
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

    pub(crate) fn in_use(&self) -> Option<Arc<File>> {
        self.in_use.clone()
    }

    pub fn tidy_after_load(self) {
        let Self { stack: Some(stack), installed, installation: Some(installation), .. } = self else { return };
        if crate::stop::requested() {
            return;
        }
        run_on_writer(move || {
            if !stack.ancestors().take(4).all(is_plain_folder) {
                return;
            }
            for state in folders(&stack).filter(|state| *state != installed && named(state).strip_prefix(INSTALLED).is_some_and(is_tag)) {
                leave(&state, &installation);
            }
        });
    }
}

enum Hold {
    Locked(File),
    Without,
    BeingRemoved,
}

fn hold(state: &Path) -> Hold {
    let path = state.join(IN_USE);
    for _ in 0..TRIES {
        if fs::create_dir_all(state).is_err() {
            return Hold::Without;
        }
        let Some(mark) = create_mark(&path).or_else(|| open_plain(&path)) else { return Hold::Without };
        match mark.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Hold::BeingRemoved,
            Err(TryLockError::Error(_)) => return Hold::Without,
        }
        match is_still_at(&mark, &path) {
            Some(true) if is_mark(&mark) => return Hold::Locked(mark),
            Some(false) => {}
            _ => return Hold::Without,
        }
    }
    Hold::BeingRemoved
}

fn take(state: &Path) -> Option<File> {
    let path = state.join(IN_USE);
    let mark = open_plain(&path)?;
    (is_mark(&mark) && mark.try_lock().is_ok() && is_still_at(&mark, &path) == Some(true)).then_some(mark)
}

fn leave(state: &Path, installation: &str) {
    let own = state.join(format!("{USED_BY}{installation}"));
    if !open_plain(&own).is_some_and(|own| is_mark(&own)) {
        return;
    }
    let Some(taken) = take(state) else { return };
    if held(state).any(|path| path != own && named(&path).starts_with(USED_BY)) {
        let _ = fs::remove_file(own);
        return;
    }
    for namespace in folders(state) {
        for file in files(&namespace).filter(|file| is_ours(file)) {
            let _ = fs::remove_file(file);
        }
        if is_plain_folder(&namespace) {
            let _ = fs::remove_dir(namespace);
        }
    }
    let _ = fs::remove_file(own);
    let _ = fs::remove_file(state.join(IN_USE));
    drop(taken);
    if is_plain_folder(state) {
        let _ = fs::remove_dir(state);
    }
}

fn create_mark(path: &Path) -> Option<File> {
    let mut mark = OpenOptions::new().create_new(true).read(true).write(true).open(path).ok()?;
    mark.write_all(&MAGIC).ok()?;
    Some(mark)
}

fn open_plain(path: &Path) -> Option<File> {
    plain(path).filter(fs::Metadata::is_file)?;
    OpenOptions::new().read(true).write(true).open(path).ok()
}

fn is_mark(mark: &File) -> bool {
    use std::io::{Seek as _, SeekFrom};
    let (mut mark, mut found) = (mark, Vec::new());
    mark.seek(SeekFrom::Start(0)).is_ok() && mark.take(MAGIC.len() as u64 + 1).read_to_end(&mut found).is_ok() && found == MAGIC
}

#[cfg(windows)]
fn is_still_at(mark: &File, path: &Path) -> Option<bool> {
    use std::os::windows::{fs::OpenOptionsExt as _, io::AsRawHandle as _};
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_OPEN_REPARSE_POINT, FILE_ID_INFO, FILE_READ_ATTRIBUTES, FileIdInfo, GetFileInformationByHandleEx};

    let identity = |file: &File| {
        let mut identity = FILE_ID_INFO::default();
        // SAFETY: the handle is borrowed from an open file, and the call fills one live local structure of the size it is told.
        let known = unsafe { GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo, (&raw mut identity).cast(), size_of::<FILE_ID_INFO>() as u32) };
        (known != 0).then_some((identity.VolumeSerialNumber, identity.FileId.Identifier))
    };
    let held = identity(mark)?;
    match OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_OPEN_REPARSE_POINT).open(path) {
        Ok(found) => Some(identity(&found)? == held),
        Err(_) => Some(false),
    }
}

#[cfg(unix)]
fn is_still_at(mark: &File, path: &Path) -> Option<bool> {
    use std::os::unix::fs::MetadataExt as _;
    let held = mark.metadata().ok()?;
    Some(fs::symlink_metadata(path).is_ok_and(|found| (found.dev(), found.ino()) == (held.dev(), held.ino())))
}

fn is_ours(file: &Path) -> bool {
    let name = named(file);
    let length = if let Some((program, count)) = name.strip_prefix(".tmp.").and_then(|numbers| numbers.split_once('.')) {
        if !is_number(program) || !is_number(count) {
            return false;
        }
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

fn is_number(text: &str) -> bool {
    text.parse::<u64>().is_ok_and(|number| number.to_string() == text)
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

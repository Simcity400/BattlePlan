use super::{Listed, generation, link_kind};
use std::{
    collections::HashMap,
    ffi::{OsStr, OsString},
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

pub(super) struct Entry {
    path: PathBuf,
    kind: Kind,
    pub size: u64,
    pub modified: u64,
    pub own: Option<[u64; 4]>,
    pub short: Option<[u16; 12]>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Link,
    Other,
}

impl Entry {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn file_name(&self) -> &OsStr {
        self.path.file_name().unwrap_or_default()
    }

    pub fn is_file(&self) -> bool {
        self.kind == Kind::File
    }

    pub fn is_directory(&self) -> bool {
        self.kind == Kind::Directory
    }

    pub fn is_link(&self) -> bool {
        self.kind == Kind::Link
    }

    pub fn listed(&self) -> io::Result<Listed> {
        Ok(match self.kind {
            Kind::File => Listed::File,
            Kind::Directory => Listed::Directory,
            Kind::Link => link_kind(&self.path)?,
            Kind::Other => Listed::Other,
        })
    }
}

pub(super) struct Listing {
    stamp: generation::Stamp,
    files: [u8; 32],
    entries: Vec<Entry>,
}

impl std::ops::Deref for Listing {
    type Target = [Entry];
    fn deref(&self) -> &[Entry] {
        &self.entries
    }
}

impl Listing {
    fn of(path: &Path) -> io::Result<Self> {
        let (stamp, mut entries) = read(path)?;
        entries.sort_by(|a, b| a.file_name().cmp(b.file_name()));
        let doubted = generation::doubted();
        let whole = doubted.iter().any(|doubted| path.starts_with(doubted));
        for entry in entries.iter_mut().filter(|entry| entry.own.is_some() && (whole || doubted.contains(&entry.path))) {
            if let Ok(stamp) = generation::Stamp::existing(&entry.path) {
                let [size, own @ ..] = stamp.words();
                (entry.size, entry.modified, entry.own) = (size, own[2], Some(own));
            }
        }
        let mut files = blake3::Hasher::new();
        for entry in entries.iter().filter(|entry| entry.is_file()) {
            let name = entry.file_name().as_encoded_bytes();
            files.update(&(name.len() as u64).to_le_bytes());
            files.update(name);
            for word in [entry.size, entry.modified].into_iter().chain(entry.own.into_iter().flatten()) {
                files.update(&word.to_le_bytes());
            }
        }
        Ok(Self { stamp, files: *files.finalize().as_bytes(), entries })
    }

    fn stamp(&self, files: bool) -> generation::Stamp {
        if files { self.stamp.clone().with_files(self.files) } else { self.stamp.clone() }
    }
}

pub(super) type Shared = Mutex<Option<HashMap<PathBuf, Arc<Listing>>>>;

pub(super) fn entries(path: &Path) -> io::Result<Arc<Listing>> {
    witnessed(path, false)
}

#[cfg(windows)]
pub(super) fn names(path: &Path) -> io::Result<Vec<OsString>> {
    Ok(entries(path)?.iter().map(|entry| entry.file_name().to_owned()).collect())
}

#[cfg(not(windows))]
pub(super) fn names(path: &Path) -> io::Result<Vec<OsString>> {
    std::fs::read_dir(path)?.map(|entry| entry.map(|entry| entry.file_name())).collect()
}

pub(super) fn vouching(path: &Path) -> io::Result<Arc<Listing>> {
    witnessed(path, true)
}

pub(super) fn stamped(path: &Path) -> io::Result<Option<generation::Stamp>> {
    match Listing::of(path) {
        Ok(listing) => Ok(Some(listing.stamp(true))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn witnessed(path: &Path, files: bool) -> io::Result<Arc<Listing>> {
    crate::stop::check()?;
    let graph = generation::current();
    let shared = graph.as_ref().map(|graph| &graph.listings);
    let held = shared.and_then(|shared| {
        shared.lock().unwrap_or_else(|error| error.into_inner()).as_ref()?.get(path).cloned()
    });
    generation::listing(path, || {
        let listing = match held {
            Some(held) => held,
            None => {
                let listing = Arc::new(Listing::of(path)?);
                if let Some(shared) = shared
                    && let Some(shared) = shared.lock().unwrap_or_else(|error| error.into_inner()).as_mut()
                {
                    shared.insert(path.to_owned(), Arc::clone(&listing));
                }
                listing
            }
        };
        Ok((listing.stamp(files), listing))
    })
}

pub(super) struct Sharing<'a>(&'a Shared);

impl<'a> Sharing<'a> {
    pub fn begin(shared: &'a Shared) -> Self {
        *shared.lock().unwrap_or_else(|error| error.into_inner()) = Some(HashMap::new());
        Self(shared)
    }
}

impl Drop for Sharing<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(|error| error.into_inner()) = None;
    }
}

#[cfg(windows)]
pub(super) fn read(path: &Path) -> io::Result<(generation::Stamp, Vec<Entry>)> {
    use std::{
        fs::OpenOptions,
        os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_DIRECTORY, ERROR_NO_MORE_FILES},
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_ID_BOTH_DIR_INFO,
            FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FileIdBothDirectoryInfo, GetFileInformationByHandleEx,
        },
    };
    const NAMES_ANOTHER: u32 = 0x2000_0000;
    let folder = OpenOptions::new()
        .access_mode(FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)?;
    let stamp = generation::Stamp::folder(&folder, path)?;
    if !stamp.is_directory() {
        return Err(io::Error::from_raw_os_error(ERROR_DIRECTORY as i32));
    }
    let volume = stamp.listing_vouches().then(|| stamp.own()[0]);
    let mut entries = Vec::new();
    let mut buffer = vec![0_u64; 8 << 10];
    let header = std::mem::offset_of!(FILE_ID_BOTH_DIR_INFO, FileName);
    let malformed = || super::invalid(format!("{}: the folder listing is malformed", path.display()));
    loop {
        // SAFETY: the handle is open for listing, and the buffer is live, writable, aligned to eight bytes and as long as said.
        let read = unsafe {
            GetFileInformationByHandleEx(
                folder.as_raw_handle(),
                FileIdBothDirectoryInfo,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer.as_slice()) as u32,
            )
        };
        if read == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                return Ok((stamp, entries));
            }
            return if entries.is_empty() { read_plainly(path) } else { Err(error) };
        }
        let mut at = 0;
        loop {
            let held = size_of_val(buffer.as_slice());
            if at % size_of::<u64>() != 0 || at + size_of::<FILE_ID_BOTH_DIR_INFO>() > held {
                return Err(malformed());
            }
            // SAFETY: the record starts on an eight-byte boundary and lies whole inside the buffer, whose bytes are all initialised
            // and are not written again while the reference lives; its fields are plain integers.
            let info = unsafe { &*buffer.as_ptr().add(at / size_of::<u64>()).cast::<FILE_ID_BOTH_DIR_INFO>() };
            let length = info.FileNameLength as usize;
            if length % size_of::<u16>() != 0 || length > held - at - header {
                return Err(malformed());
            }
            // SAFETY: the name starts on a two-byte boundary and its whole length was just checked to lie inside the same buffer.
            let name = unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u16>().add((at + header) / size_of::<u16>()), length / size_of::<u16>()) };
            if !matches!(name, [0x2e] | [0x2e, 0x2e]) {
                let has = |attribute| info.FileAttributes & attribute != 0;
                let kind = if has(FILE_ATTRIBUTE_REPARSE_POINT) && info.EaSize & NAMES_ANOTHER != 0 {
                    Kind::Link
                } else if has(FILE_ATTRIBUTE_DIRECTORY) {
                    Kind::Directory
                } else {
                    Kind::File
                };
                entries.push(Entry {
                    path: path.join(OsString::from_wide(name)),
                    kind,
                    size: info.EndOfFile as u64,
                    modified: info.LastWriteTime as u64,
                    own: volume
                        .filter(|_| kind == Kind::File && ![0, -1].contains(&info.FileId) && info.LastWriteTime > 0 && info.ChangeTime > 0)
                        .map(|volume| [volume, info.FileId as u64, info.LastWriteTime as u64, info.ChangeTime as u64]),
                    short: Some(std::array::from_fn(|at| if at * 2 < info.ShortNameLength.max(0) as usize { info.ShortName[at] } else { 0 })),
                });
            }
            if info.NextEntryOffset == 0 {
                break;
            }
            at += info.NextEntryOffset as usize;
        }
    }
}

#[cfg(not(windows))]
pub(super) fn read(path: &Path) -> io::Result<(generation::Stamp, Vec<Entry>)> {
    read_plainly(path)
}

fn read_plainly(path: &Path) -> io::Result<(generation::Stamp, Vec<Entry>)> {
    let missing = || io::Error::new(io::ErrorKind::NotFound, path.display().to_string());
    let stamp = generation::Stamp::path(path)?.ok_or_else(missing)?;
    let entries = std::fs::read_dir(path)?
        .map(|entry| {
            let entry = entry?;
            let file_type = entry.file_type()?;
            let kind = match () {
                () if file_type.is_symlink() => Kind::Link,
                () if file_type.is_dir() => Kind::Directory,
                () if file_type.is_file() => Kind::File,
                () => Kind::Other,
            };
            let metadata = entry.metadata()?;
            #[cfg(windows)]
            let own = None;
            #[cfg(not(windows))]
            let own = (kind == Kind::File).then(|| generation::Stamp::of(&metadata)).transpose()?.map(|stamp| stamp.own());
            let since = metadata.modified().ok().and_then(|modified| modified.duration_since(std::time::UNIX_EPOCH).ok());
            Ok(Entry {
                path: entry.path(),
                kind,
                size: metadata.len(),
                modified: since.map_or(0, |since| since.as_nanos() as u64),
                own,
                short: None,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok((stamp, entries))
}

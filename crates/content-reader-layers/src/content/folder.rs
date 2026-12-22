use super::{Listed, Stamp, generation, link_kind};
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
    pub stamp: Option<Stamp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    File,
    Directory,
    Link,
    #[cfg(not(windows))]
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
            #[cfg(not(windows))]
            Kind::Other => Listed::Other,
        })
    }
}

type Listing = Arc<Vec<Entry>>;

pub(super) type Shared = Mutex<Option<HashMap<PathBuf, (generation::Stamp, Listing)>>>;

pub(super) fn entries(path: &Path) -> io::Result<Listing> {
    crate::stop::check()?;
    let graph = generation::current();
    let shared = graph.as_ref().map(|graph| &graph.listings);
    let held = shared.and_then(|shared| {
        shared.lock().unwrap_or_else(|error| error.into_inner()).as_ref()?.get(path).cloned()
    });
    generation::listing(path, || {
        let (stamp, entries) = match held {
            Some(held) => held,
            None => {
                let (stamp, mut found) = read(path)?;
                found.sort_by(|a, b| a.file_name().cmp(b.file_name()));
                let listing = (stamp, Arc::new(found));
                if let Some(shared) = shared
                    && let Some(shared) = shared.lock().unwrap_or_else(|error| error.into_inner()).as_mut()
                {
                    shared.insert(path.to_owned(), listing.clone());
                }
                listing
            }
        };
        Ok((stamp, entries))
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
fn read(path: &Path) -> io::Result<(generation::Stamp, Vec<Entry>)> {
    use std::{
        fs::OpenOptions,
        os::windows::{ffi::OsStringExt, fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_DIRECTORY, ERROR_NO_MORE_FILES},
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FULL_DIR_INFO,
            FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FileFullDirectoryInfo, GetFileInformationByHandleEx,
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
    let mut entries = Vec::new();
    let mut buffer = vec![0_u64; 8 << 10];
    let header = std::mem::offset_of!(FILE_FULL_DIR_INFO, FileName);
    loop {
        let read = unsafe {
            GetFileInformationByHandleEx(
                folder.as_raw_handle(),
                FileFullDirectoryInfo,
                buffer.as_mut_ptr().cast(),
                size_of_val(buffer.as_slice()) as u32,
            )
        };
        if read == 0 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(ERROR_NO_MORE_FILES as i32) {
                return Ok((stamp, entries));
            }
            return Err(error);
        }
        let mut at = 0;
        loop {
            let (info, name) = unsafe {
                let start = buffer.as_ptr().add(at / size_of::<u64>());
                let info = &*start.cast::<FILE_FULL_DIR_INFO>();
                (info, std::slice::from_raw_parts(start.cast::<u16>().add(header / size_of::<u16>()), info.FileNameLength as usize / 2))
            };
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
                    stamp: (kind == Kind::File).then(|| Stamp::at(info.EndOfFile as u64, info.LastWriteTime)).transpose()?,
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
fn read(path: &Path) -> io::Result<(generation::Stamp, Vec<Entry>)> {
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
            Ok(Entry {
                path: entry.path(),
                kind,
                size: metadata.len(),
                stamp: (kind == Kind::File).then(|| Stamp::of(&metadata)).transpose()?,
            })
        })
        .collect::<io::Result<Vec<_>>>()?;
    Ok((stamp, entries))
}

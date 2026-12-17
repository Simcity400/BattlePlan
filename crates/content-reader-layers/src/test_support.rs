
use crate::ResolvedLayers;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use std::{fs::File, io, os::windows::io::AsRawHandle};
#[cfg(windows)]
use windows_sys::Win32::Storage::FileSystem::{
    FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx, SetFileInformationByHandle,
};

#[cfg(windows)]
pub(crate) fn file_timestamps(file: &File) -> (i64, i64) {
    let mut info = FILE_BASIC_INFO::default();
    assert_ne!(
        unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw mut info).cast(),
                std::mem::size_of_val(&info) as u32,
            )
        },
        0,
        "{}",
        io::Error::last_os_error()
    );
    (info.LastWriteTime, info.ChangeTime)
}

#[cfg(windows)]
pub(crate) fn set_file_timestamps(file: &File, modified: i64, changed: i64) {
    let info = FILE_BASIC_INFO {
        LastWriteTime: modified,
        ChangeTime: changed,
        ..Default::default()
    };
    assert_ne!(
        unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileBasicInfo,
                (&raw const info).cast(),
                std::mem::size_of_val(&info) as u32,
            )
        },
        0,
        "{}",
        io::Error::last_os_error()
    );
}

#[cfg(windows)]
const FILETIME_TICKS_PER_SECOND: i64 = 10_000_000;

#[cfg(windows)]
pub fn rewrite_preserving_modified_time(path: &Path, bytes: &[u8]) {
    let original = File::open(path).unwrap();
    assert_eq!(original.metadata().unwrap().len(), bytes.len() as u64);
    let (modified, changed) = file_timestamps(&original);
    drop(original);
    std::fs::write(path, bytes).unwrap();
    let changed = changed + FILETIME_TICKS_PER_SECOND;
    let attributes = File::options().write(true).open(path).unwrap();
    set_file_timestamps(&attributes, modified, changed);
    drop(attributes);
    assert_eq!(file_timestamps(&File::open(path).unwrap()), (modified, changed));
}

pub struct Stack {
    root: PathBuf,
}

impl Stack {
    pub fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!(
            "hoi4_mod_layers_{name}_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        Self { root }
    }

    pub fn base(&self) -> PathBuf {
        self.root.join("base")
    }

    pub fn addon(&self) -> PathBuf {
        self.root.join("mod")
    }

    pub fn write(&self, layer: &Path, path: &str, text: &str) {
        let path = layer.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    pub fn layers(&self, replace_paths: &[&str]) -> ResolvedLayers {
        let (base, addon) = (self.base(), self.addon());
        std::fs::create_dir_all(&base).unwrap();
        std::fs::create_dir_all(&addon).unwrap();
        ResolvedLayers::from_folders(&[(&base, &[]), (&addon, replace_paths)]).unwrap()
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

pub struct Record<'a> {
    pub name: &'a [u8],
    pub host: u8,
    pub flags: u16,
    pub deflate: bool,
    pub data: &'a [u8],
}


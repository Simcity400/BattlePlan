use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

use crate::disk_cache::{CACHE_ROOT, Digest, HEADER_LEN, entry_version, run_on_writer};

const STACKS: &str = "stacks";
const RECORDED: &str = "recorded";
const INSTALLED: &str = "installed-";
const NOT_INSTALLED: &str = "none";
const IN_USE: &str = ".in-use";

#[derive(Clone, Debug)]
pub struct SavedIn {
    stack: Option<PathBuf>,
    recorded: PathBuf,
    installed: PathBuf,
    _in_use: Option<Arc<File>>,
}

impl SavedIn {
    pub(crate) fn of(cache_dir: &Path, recorded: Option<[u8; 32]>, installed: Option<[u8; 32]>) -> Self {
        let root = cache_dir.join(CACHE_ROOT);
        let Some(recorded) = recorded else {
            return Self { stack: None, recorded: root.clone(), installed: root, _in_use: None };
        };
        let stack = root.join(STACKS).join(tag(recorded));
        let installed = stack.join(format!("{INSTALLED}{}", installed.map_or_else(|| NOT_INSTALLED.to_owned(), tag)));
        Self { recorded: stack.join(RECORDED), _in_use: hold(&installed).map(Arc::new), installed, stack: Some(stack) }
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

    pub fn tidy_after_load(self) {
        let is_installed = |state: &Path| named(state).strip_prefix(INSTALLED).is_some_and(is_tag);
        let Some(stack) = self.stack.clone().filter(|_| is_installed(&self.installed)) else { return };
        run_on_writer(move || {
            if !stack.ancestors().take(4).all(is_plain_folder) {
                return;
            }
            for state in folders(&stack).filter(|state| *state != self.installed && is_installed(state)) {
                if let Some(taken) = take(&state) {
                    remove_state(&state, taken);
                }
            }
            for state in [&self.recorded, &self.installed] {
                folders(state).for_each(|namespace| remove_older_formats(&namespace));
            }
        });
    }
}

fn hold(state: &Path) -> Option<File> {
    let mark = state.join(IN_USE);
    loop {
        fs::create_dir_all(state).ok()?;
        match OpenOptions::new().create(true).truncate(false).write(true).open(&mark) {
            Ok(file) => {
                file.lock_shared().ok()?;
                if mark.exists() {
                    return Some(file);
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return None,
        }
    }
}

fn take(state: &Path) -> Option<File> {
    OpenOptions::new().create(true).truncate(false).write(true).open(state.join(IN_USE)).ok().filter(|file| file.try_lock().is_ok())
}

fn remove_state(state: &Path, taken: File) {
    folders(state).for_each(|namespace| remove_namespace(&namespace));
    let _ = fs::remove_file(state.join(IN_USE));
    drop(taken);
    remove_empty(state);
}

fn remove_namespace(namespace: &Path) {
    for file in files(namespace) {
        if is_ours(&file) {
            let _ = fs::remove_file(file);
        }
    }
    remove_empty(namespace);
}

fn remove_empty(folder: &Path) {
    if is_plain_folder(folder) {
        let _ = fs::remove_dir(folder);
    }
}

fn remove_older_formats(namespace: &Path) {
    let mut same_name = BTreeMap::<String, Vec<PathBuf>>::new();
    for file in files(namespace) {
        if let Some((name, tag)) = named(&file).strip_suffix(".bin").and_then(|name| name.rsplit_once('-'))
            && is_tag(tag)
        {
            same_name.entry(name.to_owned()).or_default().push(file);
        }
    }
    for files in same_name.into_values().filter(|files| files.len() > 1) {
        let known: Vec<(SystemTime, u32, PathBuf)> = files.into_iter().filter_map(|file| Some((fs::metadata(&file).ok()?.modified().ok()?, version(&file)?, file))).collect();
        let Some(newest) = known.iter().max_by_key(|(written, ..)| *written).map(|(_, version, _)| *version) else { continue };
        for (_, _, file) in known.into_iter().filter(|(_, version, _)| *version != newest) {
            let _ = fs::remove_file(file);
        }
    }
}

fn is_ours(file: &Path) -> bool {
    let name = named(file);
    if let Some((program, count)) = name.strip_prefix(".tmp.").and_then(|numbers| numbers.split_once('.')) {
        return is_number(program) && is_number(count) && head(file).is_ok_and(|head| b"BPCACHE".starts_with(&head[..head.len().min(7)]));
    }
    name.strip_suffix(".bin").is_some_and(|name| !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))) && version(file).is_some()
}

fn version(file: &Path) -> Option<u32> {
    entry_version(&head(file).ok()?)
}

fn head(file: &Path) -> io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(HEADER_LEN);
    File::open(file)?.take(HEADER_LEN as u64).read_to_end(&mut head)?;
    Ok(head)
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

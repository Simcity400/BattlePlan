use std::{
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

use crate::disk_cache::{CACHE_ROOT, Digest, run_on_writer};

const STACKS: &str = "stacks";
const RECORDED: &str = "recorded";
const INSTALLED: &str = "installed-";
const NOT_INSTALLED: &str = "installed-none";
const NOT_OLD: [&str; 3] = [STACKS, "shaders", "executable"];

static IN_USE: Mutex<Vec<Weak<PathBuf>>> = Mutex::new(Vec::new());

#[derive(Clone, Debug)]
pub struct SavedIn {
    cache: PathBuf,
    stack: Option<PathBuf>,
    installed: Arc<PathBuf>,
}

impl SavedIn {
    pub(crate) fn of(cache_dir: &Path, recorded: Option<[u8; 32]>, installed: Option<[u8; 32]>) -> Self {
        let root = cache_dir.join(CACHE_ROOT);
        let stack = recorded.map(|recorded| root.join(STACKS).join(tag(recorded)));
        let installed = Arc::new(match &stack {
            Some(stack) => stack.join(installed.map_or_else(|| NOT_INSTALLED.to_owned(), |files| format!("{INSTALLED}{}", tag(files)))),
            None => root,
        });
        let mut in_use = IN_USE.lock().unwrap_or_else(|error| error.into_inner());
        in_use.retain(|folder| folder.strong_count() > 0);
        in_use.push(Arc::downgrade(&installed));
        Self { cache: cache_dir.to_owned(), stack, installed }
    }

    pub fn entry(&self, namespace: &str, name: &str) -> PathBuf {
        file_in(&self.installed, namespace, name)
    }

    pub fn recorded_entry(&self, namespace: &str, name: &str) -> PathBuf {
        match &self.stack {
            Some(stack) => file_in(&stack.join(RECORDED), namespace, name),
            None => self.entry(namespace, name),
        }
    }

    pub(crate) fn keyed(&self, namespace: &str, name: &str, key: Digest) -> PathBuf {
        let name = format!("{name}-{}", tag(key.bytes));
        if key.of_recording { self.recorded_entry(namespace, &name) } else { self.entry(namespace, &name) }
    }

    pub fn tidy_after_load(self) {
        run_on_writer(move || {
            if let Some(stack) = &self.stack
                && let Ok(outdated) = self.outdated(stack)
            {
                outdated.remove();
            }
        });
    }

    fn outdated(&self, stack: &Path) -> io::Result<Outdated> {
        let root = self.cache.join(CACHE_ROOT);
        for level in [&self.cache, &root, &root.join(STACKS)] {
            refuse_link(level)?;
        }
        let mut outdated = Outdated::default();
        for namespace in Listing::of(&root)?.folders {
            if !NOT_OLD.contains(&named(&namespace)) {
                outdated.add_namespace(namespace)?;
            }
        }
        let states = Listing::of(stack)?.folders;
        if !self.installed.ends_with(NOT_INSTALLED) {
            for state in states.into_iter().filter(|state| is_installed_state(state) && !is_in_use(state)) {
                for namespace in Listing::of(&state)?.folders {
                    outdated.add_namespace(namespace)?;
                }
                outdated.folders.push(state);
            }
        }
        Ok(outdated)
    }
}

#[derive(Default)]
struct Outdated {
    files: Vec<PathBuf>,
    folders: Vec<PathBuf>,
}

impl Outdated {
    fn add_namespace(&mut self, namespace: PathBuf) -> io::Result<()> {
        for file in Listing::of(&namespace)?.files {
            if is_ours(&file)? {
                self.files.push(file);
            }
        }
        self.folders.push(namespace);
        Ok(())
    }

    fn remove(self) {
        for file in self.files {
            let _ = fs::remove_file(file);
        }
        for folder in self.folders {
            let _ = fs::remove_dir(folder);
        }
    }
}

struct Listing {
    folders: Vec<PathBuf>,
    files: Vec<PathBuf>,
}

impl Listing {
    fn of(folder: &Path) -> io::Result<Self> {
        refuse_link(folder)?;
        let mut listing = Self { folders: Vec::new(), files: Vec::new() };
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            refuse_link(&path)?;
            if fs::symlink_metadata(&path)?.is_dir() { &mut listing.folders } else { &mut listing.files }.push(path);
        }
        Ok(listing)
    }
}

fn refuse_link(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    #[cfg(windows)]
    let leads_elsewhere = {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    };
    #[cfg(not(windows))]
    let leads_elsewhere = metadata.is_symlink();
    if leads_elsewhere {
        return Err(io::Error::other(format!("{} leads elsewhere, so nothing is cleaned", path.display())));
    }
    Ok(())
}

fn is_ours(file: &Path) -> io::Result<bool> {
    let name = named(file);
    if let Some((process, count)) = name.strip_prefix(".tmp.").and_then(|numbers| numbers.split_once('.')) {
        return Ok([process, count].iter().all(|number| !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit())));
    }
    if !name.ends_with(".bin") {
        return Ok(false);
    }
    let mut head = Vec::new();
    fs::File::open(file)?.take(8).read_to_end(&mut head)?;
    Ok(matches!(&head[..], [b'B', b'P', b'C', b'A', b'C', b'H', b'E', 1 | 2]))
}

fn is_installed_state(folder: &Path) -> bool {
    named(folder).strip_prefix(INSTALLED).is_some_and(|tag| tag.len() == 16 && tag.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
}

fn is_in_use(folder: &Path) -> bool {
    IN_USE.lock().unwrap_or_else(|error| error.into_inner()).iter().filter_map(Weak::upgrade).any(|used| *used == *folder)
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

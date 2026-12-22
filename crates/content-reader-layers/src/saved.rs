use std::{
    collections::HashMap,
    fs,
    io::{self, Read as _},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
};

use crate::disk_cache::{CACHE_ROOT, Digest, run_on_writer, write_atomic_with};

const STACKS: &str = "stacks";
const RECORDED: &str = "recorded";
const RECORDINGS: &str = "recordings";
const INSTALLED: &str = "installed-";
const NOT_INSTALLED: &str = "installed-none";
const OF_NO_STACK: [&str; 2] = ["shaders", "executable"];

static IN_USE: Mutex<Vec<Weak<PathBuf>>> = Mutex::new(Vec::new());

#[derive(Clone, Debug)]
pub struct SavedIn {
    stack: PathBuf,
    installed: Arc<PathBuf>,
}

impl SavedIn {
    pub(crate) fn of(cache_dir: &Path, recorded: [u8; 32], installed: Option<[u8; 32]>) -> Self {
        let stack = cache_dir.join(CACHE_ROOT).join(STACKS).join(tag(recorded));
        let installed = stack.join(installed.map_or_else(|| NOT_INSTALLED.to_owned(), |files| format!("{INSTALLED}{}", tag(files))));
        let installed = Arc::new(installed);
        let mut in_use = IN_USE.lock().unwrap_or_else(|error| error.into_inner());
        in_use.retain(|folder| folder.strong_count() > 0);
        in_use.push(Arc::downgrade(&installed));
        Self { stack, installed }
    }

    pub fn entry(&self, namespace: &str, name: &str) -> PathBuf {
        file_in(&self.installed, namespace, name)
    }

    pub fn recorded_entry(&self, namespace: &str, name: &str) -> PathBuf {
        file_in(&self.stack.join(RECORDED), namespace, name)
    }

    pub(crate) fn keyed(&self, namespace: &str, name: &str, key: Digest) -> PathBuf {
        let name = format!("{name}-{}", tag(key.bytes));
        if key.of_recording { self.recorded_entry(namespace, &name) } else { self.entry(namespace, &name) }
    }

    pub fn belongs_to(&self, recording: &Path) {
        let (saved, recording) = (self.clone(), recording.to_owned());
        run_on_writer(move || {
            let _ = saved.note(&recording);
        });
    }

    pub fn tidy_after_load(self) {
        run_on_writer(move || {
            let _ = self.tidy();
        });
    }

    fn tidy(&self) -> io::Result<()> {
        let stacks = self.stack.parent().expect("a stack lies in the stacks' folder");
        let root = stacks.parent().expect("the stacks lie in the saved data's folder");
        if !self.installed.ends_with(NOT_INSTALLED) {
            for folder in folders(&self.stack)? {
                if named(&folder).starts_with(INSTALLED) && !folder.ends_with(NOT_INSTALLED) && !is_in_use(&folder) {
                    let _ = fs::remove_dir_all(folder);
                }
            }
        }
        for folder in [self.installed.as_path(), &self.stack.join(RECORDED)] {
            for namespace in folders(folder).unwrap_or_default() {
                drop_older_versions(&namespace)?;
            }
        }
        for stack in folders(stacks)? {
            if stack != self.stack && recordings(&stack).is_some_and(|all| all.iter().all(|recording| is_gone(recording))) {
                let _ = fs::remove_dir_all(stack);
            }
        }
        for folder in folders(root)? {
            if folder != stacks && !OF_NO_STACK.contains(&named(&folder)) {
                let _ = fs::remove_dir_all(folder);
            }
        }
        Ok(())
    }

    fn note(&self, recording: &Path) -> io::Result<()> {
        let recording = std::path::absolute(recording)?;
        let mut all = recordings(&self.stack).unwrap_or_default();
        if all.contains(&recording) {
            return Ok(());
        }
        all.push(recording);
        let listed = serde_json::to_vec(&all)?;
        write_atomic_with(&self.stack.join(RECORDINGS), None, |file| io::Write::write_all(file, &listed))
    }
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

fn named(folder: &Path) -> &str {
    folder.file_name().and_then(|name| name.to_str()).unwrap_or_default()
}

fn folders(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            found.push(entry.path());
        }
    }
    Ok(found)
}

fn recordings(stack: &Path) -> Option<Vec<PathBuf>> {
    serde_json::from_slice(&fs::read(stack.join(RECORDINGS)).ok()?).ok()
}

fn is_gone(recording: &Path) -> bool {
    let there = |path: &Path| path.try_exists().ok();
    recording.ancestors().last().and_then(there) == Some(true) && there(recording) == Some(false)
}

fn drop_older_versions(namespace: &Path) -> io::Result<()> {
    let mut found = Vec::new();
    for entry in fs::read_dir(namespace)? {
        let path = entry?.path();
        let Some(stem) = path.extension().is_some_and(|kind| kind == "bin").then(|| path.file_stem()?.to_str().map(str::to_owned)).flatten() else {
            continue;
        };
        let tagged = |tag: &str| tag.len() == 16 && tag.bytes().all(|byte| byte.is_ascii_hexdigit());
        let name = stem.rsplit_once('-').filter(|(_, tag)| tagged(tag)).map_or(stem.as_str(), |(name, _)| name).to_owned();
        let mut head = [0; 12];
        let mut file = fs::File::open(&path)?;
        if file.read_exact(&mut head).is_ok() {
            found.push((name, file.metadata()?.modified()?, u32::from_le_bytes(head[8..].try_into().expect("four bytes")), path));
        }
    }
    let mut newest = HashMap::new();
    for (name, written, version, _) in &found {
        let held = newest.entry(name.as_str()).or_insert((*written, *version));
        *held = (*held).max((*written, *version));
    }
    for (name, _, version, path) in &found {
        if newest[name.as_str()].1 != *version {
            let _ = fs::remove_file(path);
        }
    }
    Ok(())
}

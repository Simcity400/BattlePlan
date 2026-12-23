use super::{folder, generation::Stamp, generation::Witnesses, graph::Graph, invalid, path_hash};
use crate::disk_cache::Staged;
use std::{
    collections::{HashMap, HashSet},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) struct Load {
    as_it_stands: AtomicBool,
    pub staged: Arc<Staged>,
    trusting: AtomicBool,
    layers: RwLock<HashMap<PathBuf, Arc<Below>>>,
}

#[derive(Default)]
struct Below(RwLock<HashMap<Box<str>, Arc<Folder>>>);

struct Folder {
    path: PathBuf,
    holds: Holds,
    stamp: Option<Stamp>,
    witnessed: AtomicBool,
    said_absent: Mutex<HashSet<u64>>,
}

enum Holds {
    Names(Box<[u64]>),
    Nothing,
    Missing,
    Unsure,
}

impl Load {
    pub fn settled() -> Self {
        Self { as_it_stands: AtomicBool::new(false), staged: Arc::default(), trusting: AtomicBool::new(cfg!(windows)), layers: RwLock::default() }
    }

    pub fn as_it_stands() -> Self {
        Self { as_it_stands: AtomicBool::new(true), staged: Arc::default(), trusting: AtomicBool::new(false), layers: RwLock::default() }
    }

    pub fn takes_files_as_they_stand(&self) -> bool {
        self.as_it_stands.load(Ordering::Acquire)
    }

    pub fn close(&self) {
        self.trusting.store(false, Ordering::SeqCst);
        self.as_it_stands.store(false, Ordering::Release);
        self.layers.write().unwrap_or_else(|error| error.into_inner()).clear();
        self.staged.close();
    }

    pub fn asked<'a>(&'a self, relative: &'a [u8]) -> Option<Asked<'a>> {
        let relative = std::str::from_utf8(relative).ok()?;
        (self.trusting.load(Ordering::SeqCst) && relative.split('/').all(ordinary)).then(|| {
            let (folder, name) = relative.rsplit_once('/').unwrap_or(("", relative));
            Asked { load: self, folder, name: folded(name) }
        })
    }

    pub fn settle(&self) -> io::Result<()> {
        self.trusting.store(false, Ordering::SeqCst);
        let layers: Vec<Arc<Below>> = self.layers.read().unwrap_or_else(|error| error.into_inner()).values().cloned().collect();
        for below in layers {
            for folder in below.0.read().unwrap_or_else(|error| error.into_inner()).values() {
                if !folder.stands()? {
                    return Err(invalid(format!("content folder changed since it was listed: {}", folder.path.display())));
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    load: &'a Load,
    folder: &'a str,
    name: u64,
}

impl Asked<'_> {
    pub fn lacking(self, graph: &Graph, root: &Path, inventory: &Witnesses) -> io::Result<Option<bool>> {
        let held = self.load.layers.read().unwrap_or_else(|error| error.into_inner()).get(root).cloned();
        let below = held.unwrap_or_else(|| {
            Arc::clone(self.load.layers.write().unwrap_or_else(|error| error.into_inner()).entry(root.to_owned()).or_default())
        });
        let folder = below.folder(root, self.folder);
        if matches!(folder.holds, Holds::Unsure) {
            return Ok(None);
        }
        if !folder.witnessed.swap(true, Ordering::AcqRel) {
            graph.witnesses.adopt(&folder.path, inventory, || Ok(folder.stamp.clone()))?;
        }
        let lacks = folder.lacks(self.name);
        Ok(self.load.trusting.load(Ordering::SeqCst).then_some(lacks))
    }
}

impl Below {
    fn folder(&self, root: &Path, folder: &str) -> Arc<Folder> {
        let held = self.0.read().unwrap_or_else(|error| error.into_inner()).get(folder).cloned();
        if let Some(held) = held {
            return held;
        }
        let path = if folder.is_empty() { root.to_owned() } else { root.join(folder) };
        let missing = !folder.is_empty() && {
            let (above, name) = folder.rsplit_once('/').unwrap_or(("", folder));
            self.folder(root, above).lacks(folded(name))
        };
        let (holds, stamp) = if missing { (Holds::Missing, None) } else { list(&path) };
        let found = Arc::new(Folder { path, holds, stamp, witnessed: AtomicBool::default(), said_absent: Mutex::default() });
        Arc::clone(self.0.write().unwrap_or_else(|error| error.into_inner()).entry(folder.into()).or_insert(found))
    }
}

impl Folder {
    fn lacks(&self, name: u64) -> bool {
        let lacks = self.holds.lack(name);
        if lacks {
            self.said_absent.lock().unwrap_or_else(|error| error.into_inner()).insert(name);
        }
        lacks
    }

    fn stands(&self) -> io::Result<bool> {
        let said_absent = self.said_absent.lock().unwrap_or_else(|error| error.into_inner());
        Ok(said_absent.is_empty()
            || matches!(self.holds, Holds::Missing)
            || Stamp::path(&self.path)? == self.stamp
            || {
                let (now, _) = list(&self.path);
                said_absent.iter().all(|&name| now.lack(name))
            })
    }
}

impl Holds {
    fn lack(&self, name: u64) -> bool {
        match self {
            Self::Names(names) => names.binary_search(&name).is_err(),
            Self::Nothing | Self::Missing => true,
            Self::Unsure => false,
        }
    }
}

fn list(path: &Path) -> (Holds, Option<Stamp>) {
    match folder::read(path) {
        Ok((stamp, entries)) => {
            let folds_to_ascii = |entry: &folder::Entry| entry.file_name().to_string_lossy().contains(['\u{130}', '\u{131}', '\u{17f}', '\u{212a}']);
            if entries.iter().any(|entry| entry.short.is_none() || folds_to_ascii(entry)) {
                return (Holds::Unsure, None);
            }
            let mut names: Vec<u64> = entries.iter().map(|entry| path_hash(&entry.file_name().as_encoded_bytes().to_ascii_lowercase())).collect();
            names.extend(entries.iter().filter_map(|entry| entry.short).filter(|short| short[0] != 0).map(|short| {
                let length = short.iter().position(|&unit| unit == 0).unwrap_or(short.len());
                folded(&String::from_utf16_lossy(&short[..length]))
            }));
            names.sort_unstable();
            (Holds::Names(names.into()), Some(stamp))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (Holds::Nothing, None),
        Err(_) => (Holds::Unsure, None),
    }
}

fn folded(name: &str) -> u64 {
    path_hash(name.to_ascii_lowercase().as_bytes())
}

fn ordinary(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let stem = lower.split('.').next().unwrap_or_default().trim_ascii_end();
    let device = match stem.as_bytes() {
        b"con" | b"prn" | b"aux" | b"nul" | b"conin$" | b"conout$" => true,
        [name @ .., _] => matches!(name, b"com" | b"lpt"),
        [] => false,
    };
    !device
        && part.len() < 256
        && !part.ends_with(['.', ' '])
        && !part.is_empty()
        && part.bytes().all(|byte| matches!(byte, b' '..=b'}') && !b"\"*/:<>?\\|".contains(&byte))
}

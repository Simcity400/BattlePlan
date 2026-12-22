use super::{folder, generation::Stamp, generation::Witnesses, graph::Graph, path_hash};
use std::{
    collections::HashMap,
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, RwLock,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone, Copy)]
pub(super) struct Asked<'a> {
    folder: &'a str,
    name: u64,
}

impl<'a> Asked<'a> {
    pub fn of(lower: &'a [u8]) -> Option<Self> {
        let lower = std::str::from_utf8(lower).ok()?;
        lower.split('/').all(|part| ordinary(part.as_bytes())).then(|| {
            let (folder, name) = lower.rsplit_once('/').unwrap_or(("", lower));
            Self { folder, name: path_hash(name.as_bytes()) }
        })
    }
}

fn ordinary(part: &[u8]) -> bool {
    let stem = part.split(|byte| *byte == b'.').next().unwrap_or_default().trim_ascii_end();
    let device = match stem {
        b"con" | b"prn" | b"aux" | b"nul" | b"conin$" | b"conout$" => true,
        [name @ .., _] => matches!(name, b"com" | b"lpt"),
        [] => false,
    };
    !device
        && part.len() < 256
        && !matches!(part.last(), None | Some(b'.' | b' '))
        && part.iter().all(|byte| matches!(byte, b' '..=b'}') && !b"\"*/:<>?\\|".contains(byte))
}

enum Holds {
    Names { all: Box<[u64]>, links: Box<[u64]> },
    Nothing,
    Unsure,
}

struct Folder {
    holds: Holds,
    stamp: Option<Stamp>,
    linked: bool,
    asked: AtomicU64,
}

impl Folder {
    fn lacks(&self, name: u64) -> bool {
        match &self.holds {
            Holds::Names { all, .. } => all.binary_search(&name).is_err(),
            Holds::Nothing => true,
            Holds::Unsure => false,
        }
    }

    fn links(&self, name: u64) -> bool {
        matches!(&self.holds, Holds::Names { links, .. } if links.contains(&name))
    }
}

fn list(path: &Path) -> (Holds, Option<Stamp>) {
    let hashed = |entry: &folder::Entry| path_hash(&entry.file_name().as_encoded_bytes().to_ascii_lowercase());
    let folds_to_ascii = |entry: &folder::Entry| {
        entry.file_name().to_string_lossy().contains(['\u{130}', '\u{131}', '\u{17f}', '\u{212a}'])
    };
    match folder::read(path) {
        Ok((stamp, entries)) if entries.iter().any(folds_to_ascii) => (Holds::Unsure, Some(stamp)),
        Ok((stamp, entries)) => {
            let mut all: Box<[u64]> = entries.iter().map(hashed).collect();
            all.sort_unstable();
            (Holds::Names { all, links: entries.iter().filter(|entry| entry.is_link()).map(hashed).collect() }, Some(stamp))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => (Holds::Nothing, None),
        Err(_) => (Holds::Unsure, None),
    }
}

#[derive(Default)]
pub(super) struct ListedFolders(RwLock<HashMap<PathBuf, Arc<Below>>>);

#[derive(Default)]
struct Below(RwLock<HashMap<Box<str>, Arc<Folder>>>);

impl ListedFolders {
    pub fn lack(&self, graph: &Graph, root: &Path, inventory: &Witnesses, asked: Asked<'_>) -> io::Result<Option<bool>> {
        let Some(now) = graph.reported_changes() else {
            return Ok(None);
        };
        let held = self.0.read().unwrap_or_else(|error| error.into_inner()).get(root).cloned();
        let below = held.unwrap_or_else(|| {
            Arc::clone(self.0.write().unwrap_or_else(|error| error.into_inner()).entry(root.to_owned()).or_default())
        });
        let folder = below.at(graph, root, inventory, asked.folder, now)?;
        Ok((!matches!(folder.holds, Holds::Unsure)).then(|| folder.lacks(asked.name)))
    }
}

impl Below {
    fn at(&self, graph: &Graph, root: &Path, inventory: &Witnesses, folder: &str, now: u64) -> io::Result<Arc<Folder>> {
        let held = self.0.read().unwrap_or_else(|error| error.into_inner()).get(folder).cloned();
        if let Some(held) = &held
            && held.asked.load(Ordering::Acquire) == now
        {
            return Ok(Arc::clone(held));
        }
        let (mut path, mut linked) = (root.to_owned(), false);
        if !folder.is_empty() {
            path.push(folder);
            let (above, name) = folder.rsplit_once('/').unwrap_or(("", folder));
            let (above, name) = (self.at(graph, root, inventory, above, now)?, path_hash(name.as_bytes()));
            if above.lacks(name) {
                return Ok(self.hold(folder, Folder { holds: Holds::Nothing, stamp: None, linked, asked: now.into() }));
            }
            linked = above.linked || above.links(name);
        }
        if let Some(held) = held
            && held.linked == linked
            && !matches!(held.holds, Holds::Unsure)
            && Stamp::path(&path).is_ok_and(|stamp| stamp == held.stamp)
        {
            held.asked.store(now, Ordering::Release);
            return Ok(held);
        }
        if linked && let Ok(target) = path.canonicalize() {
            graph.watch_root(&target, true);
        }
        let (holds, stamp) = list(&path);
        if stamp.is_some() || matches!(holds, Holds::Nothing) {
            graph.witnesses.adopt(&path, inventory, || Ok(stamp.clone()))?;
        }
        Ok(self.hold(folder, Folder { holds, stamp, linked, asked: now.into() }))
    }

    fn hold(&self, folder: &str, found: Folder) -> Arc<Folder> {
        let found = Arc::new(found);
        self.0.write().unwrap_or_else(|error| error.into_inner()).insert(folder.into(), Arc::clone(&found));
        found
    }
}

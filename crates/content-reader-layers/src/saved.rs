use std::path::{Path, PathBuf};

use crate::disk_cache::{CACHE_ROOT, Digest};

#[derive(Clone, Debug)]
pub struct SavedIn {
    recorded: PathBuf,
    installed: PathBuf,
}

impl SavedIn {
    pub(crate) fn of(cache_dir: &Path, recorded: Option<[u8; 32]>, installed: Option<[u8; 32]>) -> Self {
        let root = cache_dir.join(CACHE_ROOT);
        let Some(recorded) = recorded else {
            return Self { recorded: root.clone(), installed: root };
        };
        let stack = root.join("stacks").join(tag(recorded));
        let files = installed.map_or_else(|| "none".to_owned(), tag);
        Self { recorded: stack.join("recorded"), installed: stack.join(format!("installed-{files}")) }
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
}

fn tag(digest: [u8; 32]) -> String {
    format!("{:016x}", u64::from_le_bytes(digest[..8].try_into().expect("eight bytes")))
}

fn file_in(folder: &Path, namespace: &str, name: &str) -> PathBuf {
    folder.join(namespace).join(format!("{name}.bin"))
}

use std::{
    io,
    path::Path,
    sync::{Mutex, PoisonError},
};

use engine_executable::executable_tables::{self, Tables, recorded};

use super::generation::Stamp;
use crate::disk_cache::{self, Digest, KeyHasher};

const VERSION: u32 = 1;

pub fn with_installed_tables<T>(game_dir: &Path, cache_dir: &Path, work: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    if executable_tables::current().is_some() {
        return work();
    }
    let tables = installed(game_dir, cache_dir)
        .map_err(|error| io::Error::new(error.kind(), format!("{}: {error}", game_dir.join("hoi4.exe").display())))?;
    executable_tables::scope(Some(tables), work)
}

fn installed(game_dir: &Path, cache_dir: &Path) -> io::Result<Tables> {
    static READ: Mutex<Vec<(Digest, Tables)>> = Mutex::new(Vec::new());
    let Ok(key) = key(game_dir) else {
        return executable_tables::installed(game_dir);
    };
    let mut read = READ.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, tables)) = read.iter().find(|(kept, _)| *kept == key) {
        return Ok(tables);
    }
    let tables = disk_cache::load_or_build_bytes(
        Some(cache_dir),
        "executable",
        "installed-tables",
        VERSION,
        key,
        || executable_tables::installed(game_dir),
        |tables| recorded::encode(tables),
        |bytes| executable_tables::initialize_recorded(bytes).ok(),
    )?;
    read.push((key, tables));
    Ok(tables)
}

fn key(game_dir: &Path) -> io::Result<Digest> {
    let program = std::env::current_exe()?.metadata()?;
    let mut key = KeyHasher::new();
    key.update_bytes(&disk_cache::encode_serde(&(program.len(), program.modified()?))?);
    key.update_bytes(game_dir.as_os_str().as_encoded_bytes());
    for path in executable_tables::installed_files(game_dir) {
        key.update_str(&format!("{:?}", Stamp::path(&path)?));
    }
    Ok(key.finish())
}

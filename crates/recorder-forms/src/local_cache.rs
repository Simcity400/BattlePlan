use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use recording::{Reader, RecordingSource, Stored};
use recording_format::RecordingFile;

use crate::cache::{expected_groups, version_of};

pub const FORM_CACHE_ENV: &str = "BATTLEPLAN_FORM_CACHE";
pub const FORM_CACHE_MAX_BYTES_ENV: &str = "BATTLEPLAN_FORM_CACHE_MAX_BYTES";
pub const DEFAULT_FORM_CACHE_MAX_BYTES: u64 = 2 << 30;

const USED_MARKER: &str = ".used";
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

pub fn cache_root() -> PathBuf {
    if let Some(dir) = std::env::var_os(FORM_CACHE_ENV)
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var_os("BATTLEPLAN_CACHE")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("form-cache");
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local).join("BattlePlan").join("form-cache");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("battleplan").join("form-cache");
        }
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".cache").join("battleplan").join("form-cache");
        }
    }
    std::env::temp_dir().join("battleplan-form-cache")
}

pub fn max_cache_bytes() -> u64 {
    std::env::var(FORM_CACHE_MAX_BYTES_ENV)
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&v| v > 0)
        .unwrap_or(DEFAULT_FORM_CACHE_MAX_BYTES)
}

pub fn hex_digest(digest: [u8; 16]) -> String {
    let mut out = String::with_capacity(32);
    for byte in digest {
        use std::fmt::Write;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

pub fn recording_fingerprint(file: &RecordingFile) -> String {
    hex_digest(file.revision().root)
}

pub fn recording_dir(file: &RecordingFile) -> PathBuf {
    cache_root().join(recording_fingerprint(file))
}

pub fn bucket_file_name(groups: &[String]) -> String {
    let mut sorted: Vec<(&str, u32)> = groups
        .iter()
        .map(|name| (name.as_str(), version_of(name).unwrap_or(0)))
        .collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"bp-form-cache-v2");
    for (name, version) in sorted {
        hasher.update(&(name.len() as u32).to_le_bytes());
        hasher.update(name.as_bytes());
        hasher.update(&version.to_le_bytes());
    }
    let hash = hasher.finalize();
    let mut short = [0u8; 16];
    short.copy_from_slice(&hash.as_bytes()[..16]);
    format!("{}.form", hex_digest(short))
}

pub fn temp_path_for(final_path: &Path) -> PathBuf {
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let file_name = final_path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("shard.form");
    final_path.with_file_name(format!("{file_name}.{pid}.{seq}.tmp"))
}

pub fn publish_shard(tmp_path: &Path, final_path: &Path) -> io::Result<()> {
    match fs::rename(tmp_path, final_path) {
        Ok(()) => Ok(()),
        Err(err) if final_path.exists() => {
            let _ = fs::remove_file(tmp_path);
            let _ = err;
            Ok(())
        }
        Err(err) => {
            let _ = fs::remove_file(tmp_path);
            Err(err)
        }
    }
}

pub fn touch_used(dir: &Path) {
    let marker = dir.join(USED_MARKER);
    let _ = fs::write(marker, b"");
}

fn overlay_matches_primary(primary: &RecordingFile, overlay: &RecordingFile) -> bool {
    if !overlay.root().open.is_empty() {
        return false;
    }
    let p_runs = primary.runs();
    let o_runs = overlay.runs();
    if p_runs.len() != o_runs.len() {
        return false;
    }
    for (p, o) in p_runs.iter().zip(o_runs.iter()) {
        if p.run != o.run || p.first != o.first || p.through != o.through {
            return false;
        }
    }
    let mut derived_count = 0usize;
    for decl in &overlay.root().forms {
        if !decl.derived {
            continue;
        }
        derived_count += 1;
        if version_of(&decl.name) != Some(decl.version) {
            return false;
        }
    }
    derived_count > 0
}

pub fn open_valid_overlay(primary: &RecordingFile, path: &Path) -> Option<Arc<RecordingSource>> {
    let file = File::open(path).ok()?;
    let source = Reader::open_source(Arc::new(file)).ok()?;
    if overlay_matches_primary(primary, source.recording_file()) {
        Some(source)
    } else {
        None
    }
}

pub fn load_overlays(primary: &RecordingFile) -> Vec<Arc<RecordingSource>> {
    if !primary.root().open.is_empty() || primary.runs().is_empty() {
        return Vec::new();
    }
    let dir = recording_dir(primary);
    let Ok(entries) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|e| e.to_str()) == Some("form"))
        .collect();
    paths.sort();
    if paths.is_empty() {
        return Vec::new();
    }
    touch_used(&dir);
    let mut overlays = Vec::with_capacity(paths.len());
    for path in paths {
        if let Some(source) = open_valid_overlay(primary, &path) {
            overlays.push(source);
        } else {
            let _ = fs::remove_file(&path);
        }
    }
    overlays
}

pub fn cached_groups_on_disk(primary: &RecordingFile) -> BTreeSet<String> {
    let overlays = load_overlays(primary);
    let mut present: BTreeMap<String, u32> = BTreeMap::new();
    for decl in &primary.root().forms {
        if decl.derived {
            present.insert(decl.name.clone(), decl.version);
        }
    }
    for overlay in &overlays {
        for decl in &overlay.recording_file().root().forms {
            if decl.derived {
                present.insert(decl.name.clone(), decl.version);
            }
        }
    }
    let mut ready = BTreeSet::new();
    for group in expected_groups() {
        let ok = group.mandatory.iter().all(|name| present.get(name) == Some(&group.version))
            && group.optional.iter().all(|name| present.get(name).is_none_or(|&v| v == group.version));
        if ok {
            ready.insert(group.name);
        }
    }
    ready
}

pub fn present_groups(reader: &Reader) -> BTreeSet<String> {
    let mut ready = BTreeSet::new();
    for group in expected_groups() {
        let ok = group.mandatory.iter().all(|name| matches!(reader.form(name, group.version), Stored::Current(_)))
            && group.optional.iter().all(|name| !matches!(reader.form(name, group.version), Stored::Stale));
        if ok {
            ready.insert(group.name);
        }
    }
    ready
}

pub fn missing_groups(reader: &Reader) -> BTreeSet<String> {
    let present = present_groups(reader);
    expected_groups()
        .into_iter()
        .map(|g| g.name)
        .filter(|name| !present.contains(name))
        .collect()
}

pub fn evict_lru(root: &Path, keep_fingerprint: &str, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut dirs: Vec<(PathBuf, String, SystemTime, u64)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        let mut size = 0u64;
        let mut touched = fs::metadata(path.join(USED_MARKER))
            .and_then(|m| m.modified())
            .or_else(|_| fs::metadata(&path).and_then(|m| m.modified()))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if let Ok(files) = fs::read_dir(&path) {
            for file in files.flatten() {
                if let Ok(meta) = file.metadata() {
                    if meta.is_file() {
                        size = size.saturating_add(meta.len());
                        if let Ok(m) = meta.modified()
                            && m > touched
                        {
                            touched = m;
                        }
                    }
                }
            }
        }
        total = total.saturating_add(size);
        dirs.push((path, name, touched, size));
    }
    if total <= max_bytes {
        return;
    }
    dirs.sort_by_key(|(_, _, touched, _)| *touched);
    for (path, name, _, size) in dirs {
        if total <= max_bytes {
            break;
        }
        if name == keep_fingerprint {
            continue;
        }
        if fs::remove_dir_all(&path).is_ok() {
            total = total.saturating_sub(size);
        }
    }
}

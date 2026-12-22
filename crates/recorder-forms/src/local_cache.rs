use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError, RwLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

use recording::{Reader, RecordingSource, Stored};
use recording_format::RecordingFile;

use crate::cache::{expected_groups, version_of};

pub const FORM_CACHE_ENV: &str = "BATTLEPLAN_FORM_CACHE";
pub const FORM_CACHE_MAX_BYTES_ENV: &str = "BATTLEPLAN_FORM_CACHE_MAX_BYTES";
pub const DEFAULT_FORM_CACHE_MAX_BYTES: u64 = 2 << 30;
pub const PRIMARY_SECTION: &str = "bp.primary";

const USED_MARKER: &str = ".used";
const CACHE_MARKER: &str = ".bp-form-cache";
const CACHE_VERSION: &[u8] = b"bp-form-cache-v5";
const ACTIVE_LOCK: &str = ".active";
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);
static CACHE_ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);

pub fn set_cache_root(dir: PathBuf) {
    *CACHE_ROOT.write().unwrap_or_else(PoisonError::into_inner) = (!dir.as_os_str().is_empty()).then_some(dir);
}

const BLOB_MAGIC: &[u8; 4] = b"BPBL";
const BLOB_VERSION: u32 = 2;

fn blob_key_digest(prefix: &str, key_bytes: &[u8]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(BLOB_MAGIC);
    hasher.update(&BLOB_VERSION.to_le_bytes());
    hasher.update(&(prefix.len() as u32).to_le_bytes());
    hasher.update(prefix.as_bytes());
    hasher.update(&(key_bytes.len() as u32).to_le_bytes());
    hasher.update(key_bytes);
    *hasher.finalize().as_bytes()
}

fn blob_path(dir: &Path, prefix: &str, digest: &[u8; 32]) -> PathBuf {
    let mut short = [0u8; 16];
    short.copy_from_slice(&digest[..16]);
    dir.join(format!("{prefix}-{}.bin", hex_digest(short)))
}

pub fn read_verified_blob(dir: &Path, prefix: &str, key_bytes: &[u8]) -> Option<Vec<u8>> {
    let digest = blob_key_digest(prefix, key_bytes);
    let path = blob_path(dir, prefix, &digest);
    let bytes = fs::read(&path).ok()?;
    if bytes.len() < 12 || &bytes[0..4] != BLOB_MAGIC {
        return None;
    }
    if u32::from_le_bytes(bytes[4..8].try_into().ok()?) != BLOB_VERSION {
        return None;
    }
    let raw_len = usize::try_from(u32::from_le_bytes(bytes[8..12].try_into().ok()?)).ok()?;
    let raw = recording_format::codec::zstd_decompress_exact(&bytes[12..], raw_len).ok()?;
    if raw.len() < 64 || &raw[..32] != digest.as_slice() {
        return None;
    }
    let payload = &raw[64..];
    if blake3::hash(payload).as_bytes() != &raw[32..64] {
        return None;
    }
    Some(payload.to_vec())
}

pub fn write_verified_blob(dir: &Path, prefix: &str, key_bytes: &[u8], payload: &[u8]) {
    let digest = blob_key_digest(prefix, key_bytes);
    let payload_hash = blake3::hash(payload);
    let mut raw = Vec::with_capacity(64 + payload.len());
    raw.extend_from_slice(&digest);
    raw.extend_from_slice(payload_hash.as_bytes());
    raw.extend_from_slice(payload);
    let Some(compressed) = recording_format::codec::zstd_compress_fast(&raw) else {
        return;
    };
    let Ok(raw_len) = u32::try_from(raw.len()) else {
        return;
    };
    let mut out = Vec::with_capacity(12 + compressed.len());
    out.extend_from_slice(BLOB_MAGIC);
    out.extend_from_slice(&BLOB_VERSION.to_le_bytes());
    out.extend_from_slice(&raw_len.to_le_bytes());
    out.extend_from_slice(&compressed);
    let path = blob_path(dir, prefix, &digest);
    if let Some(parent) = path.parent() {
        let _ = mark(parent);
        touch_used(parent);
    }
    let tmp = temp_path_for(&path);
    if fs::write(&tmp, &out).is_ok() {
        let _ = fs::rename(&tmp, &path).or_else(|_| {
            let _ = fs::remove_file(&path);
            fs::rename(&tmp, &path)
        });
        let _ = fs::remove_file(&tmp);
    }
}

pub struct ActiveCacheGuard {
    #[expect(dead_code, reason = "holds shared OS file lock until the cache operation finishes")]
    lock: File,
}

pub fn cache_root() -> PathBuf {
    if let Some(dir) = std::env::var_os(FORM_CACHE_ENV)
        && !dir.is_empty()
    {
        return PathBuf::from(dir);
    }
    if let Some(dir) = CACHE_ROOT.read().unwrap_or_else(PoisonError::into_inner).clone() {
        return dir;
    }
    if let Some(dir) = std::env::var_os("BATTLEPLAN_CACHE")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("viewer").join("form-cache");
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA")
            && !local.is_empty()
        {
            return PathBuf::from(local).join("BattlePlan").join("viewer").join("form-cache");
        }
    }
    #[cfg(not(windows))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME")
            && !xdg.is_empty()
        {
            return PathBuf::from(xdg).join("battleplan").join("viewer").join("form-cache");
        }
        if let Some(home) = std::env::var_os("HOME")
            && !home.is_empty()
        {
            return PathBuf::from(home).join(".cache").join("battleplan").join("viewer").join("form-cache");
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

fn is_hex_fingerprint(name: &str) -> bool {
    name.len() == 32 && name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub type Lacking = [u8; 32];

static ONCE: std::sync::Mutex<BTreeSet<String>> = std::sync::Mutex::new(BTreeSet::new());

pub fn once(file: &RecordingFile) -> Lacking {
    let mut hasher = blake3::Hasher::new();
    hasher.update(&std::process::id().to_le_bytes());
    hasher.update(&TMP_SEQ.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hasher.update(&SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos().to_le_bytes());
    let once = *hasher.finalize().as_bytes();
    ONCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).insert(recording_fingerprint(file, Some(&once)));
    once
}

pub fn recording_fingerprint(file: &RecordingFile, lacking: Option<&Lacking>) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(CACHE_VERSION);
    hasher.update(&file.identity().root);
    if let Some(lacking) = lacking {
        hasher.update(lacking);
    }
    let mut short = [0u8; 16];
    short.copy_from_slice(&hasher.finalize().as_bytes()[..16]);
    hex_digest(short)
}

pub fn reader_identity(reader: &Reader) -> recording::Revision {
    reader.file().map_or_else(
        || reader.revision(),
        |file| {
            let id = file.identity();
            recording::Revision { number: id.number, length: id.length, root: id.root }
        },
    )
}

pub fn recording_dir_in(root: &Path, file: &RecordingFile, lacking: Option<&Lacking>) -> PathBuf {
    root.join(recording_fingerprint(file, lacking))
}

pub fn recording_dir(file: &RecordingFile, lacking: Option<&Lacking>) -> PathBuf {
    recording_dir_in(&cache_root(), file, lacking)
}

pub fn shorter_lived(file: &RecordingFile, one: PathBuf, other: PathBuf) -> PathBuf {
    let name = |folder: &Path| folder.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let is_once = ONCE.lock().unwrap_or_else(std::sync::PoisonError::into_inner).contains(&name(&other));
    if is_once || name(&one) == recording_fingerprint(file, None) { other } else { one }
}

pub fn dir_told(reader: &Reader, dir: &Path, facts: &dataset::Facts) -> PathBuf {
    let (Some(lacking), Some(file)) = (facts.definitions.lacking(), reader.file()) else { return dir.to_owned() };
    let told = shorter_lived(file, dir.to_owned(), dir.with_file_name(recording_fingerprint(file, Some(&lacking))));
    let _ = mark(&told);
    told
}

fn mark(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let marker = dir.join(CACHE_MARKER);
    if !marker.exists() {
        let _ = fs::write(&marker, CACHE_VERSION);
    }
    Ok(())
}

pub fn mark_and_lock_dir(dir: &Path) -> io::Result<ActiveCacheGuard> {
    mark(dir)?;
    let lock_path = dir.join(ACTIVE_LOCK);
    let lock = fs::OpenOptions::new().create(true).truncate(false).write(true).open(&lock_path)?;
    lock.lock_shared()?;
    Ok(ActiveCacheGuard { lock })
}

fn try_lock_dir_shared(dir: &Path) -> Option<ActiveCacheGuard> {
    let lock_path = dir.join(ACTIVE_LOCK);
    if !lock_path.is_file() {
        return None;
    }
    let lock = fs::OpenOptions::new().write(true).open(&lock_path).ok()?;
    lock.try_lock_shared().ok()?;
    Some(ActiveCacheGuard { lock })
}

pub fn bucket_file_name(groups: &[String]) -> String {
    let mut sorted: Vec<(&str, u32)> = groups
        .iter()
        .map(|name| (name.as_str(), version_of(name).unwrap_or(0)))
        .collect();
    sorted.sort_unstable();
    sorted.dedup();
    let mut hasher = blake3::Hasher::new();
    hasher.update(CACHE_VERSION);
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

pub fn create_temp_for(final_path: &Path) -> io::Result<(PathBuf, File)> {
    loop {
        let path = temp_path_for(final_path);
        match File::options().read(true).write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
}

fn left_behind(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str()?.strip_suffix(".tmp")?.rsplit('.').nth(1)?.parse().ok())
        .is_some_and(platform::meter::ended)
}

pub fn remove_left_behind(dir: &Path) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if left_behind(&path) {
            let _ = fs::remove_file(path);
        }
    }
}

pub fn publish_shard(
    tmp_path: &Path,
    final_path: &Path,
    primary: &RecordingFile,
    groups: &[String],
) -> io::Result<()> {
    match fs::rename(tmp_path, final_path) {
        Ok(()) => Ok(()),
        Err(err) if final_path.exists() => {
            if open_valid_overlay_for_groups(primary, final_path, groups).is_some() {
                let _ = fs::remove_file(tmp_path);
                Ok(())
            } else {
                let _ = fs::remove_file(final_path);
                match fs::rename(tmp_path, final_path) {
                    Ok(()) => Ok(()),
                    Err(retry_err) => {
                        let _ = fs::remove_file(tmp_path);
                        let _ = err;
                        Err(retry_err)
                    }
                }
            }
        }
        Err(err) => {
            let _ = fs::remove_file(tmp_path);
            Err(err)
        }
    }
}

pub fn touch_used(dir: &Path) {
    let marker = dir.join(USED_MARKER);
    if let Ok(meta) = fs::metadata(&marker)
        && let Ok(modified) = meta.modified()
        && let Ok(age) = modified.elapsed()
        && age < std::time::Duration::from_secs(3600)
    {
        return;
    }
    let _ = fs::write(marker, b"");
}

fn source_verified_forms(source: &RecordingSource) -> Option<BTreeMap<String, (u32, bool)>> {
    use recording::source::Source;

    let file = source.recording_file();
    let non_empty_runs: Vec<&recording::source::RunInfo> = source.runs().iter().filter(|run| run.first <= run.last).collect();
    let mut present: BTreeMap<String, (u32, bool)> = BTreeMap::new();
    for (idx, decl) in file.root().forms.iter().enumerate() {
        if !decl.derived {
            continue;
        }
        let Ok(form_id) = u16::try_from(idx) else {
            return None;
        };
        let table_id = recording::TableId::Form(recording::FormId(form_id));
        let complete = non_empty_runs
            .iter()
            .all(|run| run.tables.iter().any(|t| t.table == table_id));
        present
            .entry(decl.name.clone())
            .and_modify(|(v, ok)| {
                if *v == decl.version {
                    *ok |= complete;
                } else {
                    *v = decl.version;
                    *ok = complete;
                }
            })
            .or_insert((decl.version, complete));
    }
    Some(present)
}

fn file_verified_forms(file: &RecordingFile) -> Option<BTreeMap<String, (u32, bool)>> {
    let mut non_empty_dirs = Vec::new();
    for entry in file.runs() {
        let dir = file.run_dir(entry.run).ok()?;
        if entry.first <= entry.through {
            non_empty_dirs.push(dir);
        }
    }
    let mut present: BTreeMap<String, (u32, bool)> = BTreeMap::new();
    for (idx, decl) in file.root().forms.iter().enumerate() {
        if !decl.derived {
            continue;
        }
        let Ok(form_id) = u16::try_from(idx) else {
            return None;
        };
        let table_id = recording_format::TableId::Form(recording_format::FormId(form_id));
        let complete = non_empty_dirs.iter().all(|dir| dir.table(table_id).is_some());
        present
            .entry(decl.name.clone())
            .and_modify(|(v, ok)| {
                if *v == decl.version {
                    *ok |= complete;
                } else {
                    *v = decl.version;
                    *ok = complete;
                }
            })
            .or_insert((decl.version, complete));
    }
    Some(present)
}

fn overlay_matches_primary_forms(
    primary: &RecordingFile,
    overlay: &RecordingFile,
    present: &BTreeMap<String, (u32, bool)>,
) -> bool {
    if !overlay.root().open.is_empty() {
        return false;
    }
    let Ok(Some(bound)) = overlay.named(PRIMARY_SECTION) else {
        return false;
    };
    if bound != primary.identity().root {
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
    if present.is_empty() {
        return false;
    }
    let mut any_complete = false;
    for (name, &(version, complete)) in present {
        if version_of(name) != Some(version) {
            return false;
        }
        if crate::cache::is_mandatory(name) && !complete {
            return false;
        }
        any_complete |= complete;
    }
    any_complete
}

fn present_covers_groups(present: &BTreeMap<String, (u32, bool)>, groups: &[String]) -> bool {
    for wanted in groups {
        let Some(group) = crate::cache::group_by_name(wanted) else {
            return false;
        };
        let ok = group.mandatory.iter().all(|name| present.get(name) == Some(&(group.version, true)))
            && group.optional.iter().all(|name| present.get(name).is_none_or(|&(v, _)| v == group.version));
        if !ok {
            return false;
        }
    }
    !groups.is_empty()
}

pub fn overlay_covers_groups(overlay: &RecordingFile, groups: &[String]) -> bool {
    let Some(present) = file_verified_forms(overlay) else {
        return false;
    };
    present_covers_groups(&present, groups)
}

pub fn open_valid_overlay(primary: &RecordingFile, path: &Path) -> Option<Arc<RecordingSource>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let source = Reader::open_overlay_source(Arc::new(file)).ok()?;
    let present = source_verified_forms(&source)?;
    if overlay_matches_primary_forms(primary, source.recording_file(), &present) {
        Some(source)
    } else {
        None
    }
}

pub fn open_valid_overlay_for_groups(
    primary: &RecordingFile,
    path: &Path,
    groups: &[String],
) -> Option<Arc<RecordingSource>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let source = Reader::open_overlay_source(Arc::new(file)).ok()?;
    let present = source_verified_forms(&source)?;
    if overlay_matches_primary_forms(primary, source.recording_file(), &present) && present_covers_groups(&present, groups) {
        Some(source)
    } else {
        None
    }
}

pub fn load_overlays_in(root: &Path, primary: &RecordingFile, lacking: &[Lacking]) -> Vec<Arc<RecordingSource>> {
    if !primary.root().open.is_empty() || primary.runs().is_empty() {
        return Vec::new();
    }
    let complete_first = std::iter::once(None).chain(lacking.iter().map(Some));
    complete_first.flat_map(|lacking| load_overlays_of(&recording_dir_in(root, primary, lacking), primary)).collect()
}

fn load_overlays_of(dir: &Path, primary: &RecordingFile) -> Vec<Arc<RecordingSource>> {
    use rayon::prelude::*;

    let owned = dir.join(CACHE_MARKER).is_file();
    let guard = owned.then(|| try_lock_dir_shared(dir)).flatten();
    let can_clean = owned && guard.is_some();
    let Ok(entries) = fs::read_dir(dir) else {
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
    if can_clean {
        touch_used(dir);
    }
    let results: Vec<(PathBuf, Option<Arc<RecordingSource>>)> = if paths.len() >= 4 {
        paths
            .into_par_iter()
            .map(|path| {
                let opened = open_valid_overlay(primary, &path);
                (path, opened)
            })
            .collect()
    } else {
        paths
            .into_iter()
            .map(|path| {
                let opened = open_valid_overlay(primary, &path);
                (path, opened)
            })
            .collect()
    };
    let mut overlays = Vec::with_capacity(results.len());
    for (path, opened) in results {
        if let Some(source) = opened {
            overlays.push(source);
        } else if can_clean {
            let _ = fs::remove_file(&path);
        }
    }
    drop(guard);
    overlays
}

pub fn cached_groups_on_disk_in(root: &Path, primary: &RecordingFile, lacking: &[Lacking]) -> BTreeSet<String> {
    let overlays = load_overlays_in(root, primary, lacking);
    let mut present: BTreeMap<String, (u32, bool)> = file_verified_forms(primary).unwrap_or_default();
    for overlay in &overlays {
        if let Some(forms) = source_verified_forms(overlay) {
            for (name, (version, complete)) in forms {
                present
                    .entry(name)
                    .and_modify(|(v, ok)| {
                        if *v == version {
                            *ok |= complete;
                        } else {
                            *v = version;
                            *ok = complete;
                        }
                    })
                    .or_insert((version, complete));
            }
        }
    }
    let mut ready = BTreeSet::new();
    for group in expected_groups() {
        let ok = group.mandatory.iter().all(|name| present.get(name) == Some(&(group.version, true)))
            && group.optional.iter().all(|name| present.get(name).is_none_or(|&(v, _)| v == group.version));
        if ok {
            ready.insert(group.name.clone());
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
            ready.insert(group.name.clone());
        }
    }
    ready
}

pub fn missing_groups(reader: &Reader) -> BTreeSet<String> {
    let present = present_groups(reader);
    expected_groups()
        .iter()
        .map(|g| g.name.as_str())
        .filter(|name| !present.contains(*name))
        .map(str::to_owned)
        .collect()
}

fn is_known_cache_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    name == USED_MARKER
        || name == CACHE_MARKER
        || name == ACTIVE_LOCK
        || (name.starts_with("header-") && name.ends_with(".bin"))
        || (name.starts_with("carry-") && name.ends_with(".bin"))
        || (name.starts_with("monthly-") && name.ends_with(".bin"))
        || (name.starts_with("shut-") && name.ends_with(".bin"))
        || (name.starts_with("feed-") && name.ends_with(".bin"))
        || matches!(path.extension().and_then(|e| e.to_str()), Some("form" | "rows"))
}

fn remove_owned_cache_dir(dir: &Path) -> bool {
    let lock_path = dir.join(ACTIVE_LOCK);
    let lock = if lock_path.exists() {
        let Ok(file) = fs::OpenOptions::new().write(true).open(&lock_path) else {
            return false;
        };
        if file.try_lock().is_err() {
            return false;
        }
        Some(file)
    } else {
        None
    };
    let Ok(entries) = fs::read_dir(dir) else {
        return false;
    };
    let mut to_remove = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return false;
        };
        if !meta.is_file() || !is_known_cache_file(&path) && !left_behind(&path) {
            return false;
        }
        if path.file_name().and_then(|n| n.to_str()) != Some(ACTIVE_LOCK) {
            to_remove.push(path);
        }
    }
    for path in to_remove {
        let _ = fs::remove_file(&path);
    }
    drop(lock);
    let _ = fs::remove_file(&lock_path);
    fs::remove_dir(dir).is_ok()
}

pub fn evict_lru(root: &Path, keep: &[String], max_bytes: u64) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut dirs: Vec<(PathBuf, String, SystemTime, u64, bool)> = Vec::new();
    let mut total: u64 = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned) else {
            continue;
        };
        if !is_hex_fingerprint(&name) {
            continue;
        }
        if !fs::symlink_metadata(path.join(CACHE_MARKER)).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let mut size = 0u64;
        let mut being_written = false;
        let mut touched = fs::metadata(path.join(USED_MARKER))
            .and_then(|m| m.modified())
            .or_else(|_| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if let Ok(files) = fs::read_dir(&path) {
            for file in files.flatten() {
                let fpath = file.path();
                if let Ok(fmeta) = fs::symlink_metadata(&fpath)
                    && fmeta.is_file()
                {
                    if fpath.extension().and_then(|e| e.to_str()) == Some("tmp") && !left_behind(&fpath) {
                        being_written = true;
                    }
                    size = size.saturating_add(fmeta.len());
                    if let Ok(m) = fmeta.modified()
                        && m > touched
                    {
                        touched = m;
                    }
                }
            }
        }
        total = total.saturating_add(size);
        dirs.push((path, name, touched, size, being_written));
    }
    if total <= max_bytes {
        return;
    }
    dirs.sort_by_key(|(_, _, touched, _, _)| *touched);
    for (path, name, _, size, being_written) in dirs {
        if total <= max_bytes {
            break;
        }
        if keep.contains(&name) || being_written {
            continue;
        }
        if remove_owned_cache_dir(&path) {
            total = total.saturating_sub(size);
        }
    }
}

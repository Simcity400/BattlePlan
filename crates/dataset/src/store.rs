use std::fs::File;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::path::Path;

use replay_columnar::container::{self, Open, ReadAt};
use timeline::{CacheKey, Span, ViewKey};

use crate::Instance;

pub const CHUNK_HOURS: i32 = 4320;

pub fn chunks(branch: Span) -> Vec<Span> {
    let mut out = Vec::new();
    let mut start = i64::from(branch.first());
    loop {
        let end = (start.div_euclid(i64::from(CHUNK_HOURS)) + 1) * i64::from(CHUNK_HOURS) - 1;
        let last = end.min(i64::from(branch.last()));
        let (Ok(first), Ok(last)) = (i32::try_from(start), i32::try_from(last)) else { break };
        out.extend(Span::new(first, last));
        if last == branch.last() {
            break;
        }
        start = i64::from(last) + 1;
    }
    out
}

pub fn hours(span: Span) -> i64 {
    i64::from(span.last()) - i64::from(span.first()) + 1
}

pub fn chunk_of(chunks: &[Span], hour: i32) -> Option<usize> {
    let at = chunks.partition_point(|span| span.last() < hour);
    chunks.get(at).filter(|span| span.contains(hour)).map(|_| at)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    pub identity: Vec<u8>,
    pub branch: u64,
    pub segments: Vec<(u32, i32, i32)>,
    pub content: Option<([u8; 32], String)>,
}

impl Recording {
    pub fn coverage(&self) -> Vec<Span> {
        self.segments.iter().filter_map(|&(_, first, last)| Span::new(first, last)).collect()
    }

    fn key_bytes(&self) -> Vec<u8> {
        let mut out = self.identity.clone();
        out.extend_from_slice(&self.branch.to_le_bytes());
        out.extend_from_slice(&u64::try_from(self.segments.len()).unwrap_or(u64::MAX).to_le_bytes());
        for &(run, first, last) in &self.segments {
            out.extend_from_slice(&run.to_le_bytes());
            out.extend_from_slice(&first.to_le_bytes());
            out.extend_from_slice(&last.to_le_bytes());
        }
        out
    }
}

const BLOCK: usize = 1 << 20;

pub fn recording_identity(path: &Path) -> io::Result<Vec<u8>> {
    committed_identity(&File::open(path)?)
}

pub fn committed_identity(held: &(impl ReadAt + ?Sized)) -> io::Result<Vec<u8>> {
    let (_, length) = container::locate(held, Open::Saved)?.ok_or_else(|| io::Error::other("the recording holds no saved revision yet, so it has no key"))?;
    recording_identity_with(length, |at, out| held.read_at(at, out))
}

pub fn recording_identity_with(length: u64, mut read: impl FnMut(u64, &mut [u8]) -> io::Result<()>) -> io::Result<Vec<u8>> {
    let mut hash = blake3::Hasher::new();
    hash.update(b"battleplan-recording-identity/v2");
    hash.update(&length.to_le_bytes());
    let mut buffer = vec![0u8; BLOCK];
    let mut left = length;
    while left > 0 {
        let take = usize::try_from(left.min(BLOCK as u64)).unwrap_or(BLOCK);
        read(length - left, &mut buffer[..take])?;
        hash.update(&buffer[..take]);
        left -= take as u64;
    }
    Ok(hash.finalize().as_bytes().to_vec())
}

pub fn cache_key(recording: &Recording, instance: &Instance, chunk: Span) -> CacheKey {
    let mut view = ViewKey::new(instance.name()).param("chunk", chunk.first().to_string());
    for (name, value) in instance.params.iter() {
        view = view.param(format!("{DATASET_PARAM}{name}"), value);
    }
    let key = CacheKey::new(recording.key_bytes(), u32::try_from(recording.branch).unwrap_or(u32::MAX), view, instance.descriptor.version);
    match (&recording.content, instance.descriptor.content) {
        (Some((content, language)), true) => key.with_content(content.to_vec(), language.clone()),
        _ => key,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Level {
    Hour,
    Shift(u32),
}

impl Level {
    pub fn all() -> impl Iterator<Item = Level> {
        std::iter::once(Level::Hour).chain(crate::level::LEVELS.iter().map(|&s| Level::Shift(s)))
    }

    pub fn span(self, chunk: Span) -> Span {
        match self {
            Level::Hour => chunk,
            Level::Shift(shift) => crate::level::level_span(chunk, shift),
        }
    }
}

const DATASET_PARAM: &str = "param.";

pub fn stream_key(recording: &Recording, instance: &Instance, chunk: Span, level: Level) -> CacheKey {
    let mut view = ViewKey::new(instance.name()).param("chunk", chunk.first().to_string()).param(
        "level",
        match level {
            Level::Hour => "hour".to_owned(),
            Level::Shift(shift) => format!("shift-{shift}-through-{}", chunk.last()),
        },
    );
    for (name, value) in instance.params.iter() {
        view = view.param(format!("{DATASET_PARAM}{name}"), value);
    }
    let key = CacheKey::new(recording.key_bytes(), u32::try_from(recording.branch).unwrap_or(u32::MAX), view, instance.descriptor.version);
    match (&recording.content, instance.descriptor.content) {
        (Some((content, language)), true) => key.with_content(content.to_vec(), language.clone()),
        _ => key,
    }
}

pub fn stream_keys(recording: &Recording, instance: &Instance, chunk: Span) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, stream_key(recording, instance, chunk, level))).collect()
}

pub fn stream_frontier(cache: &timeline::Cache, keys: &[(Level, CacheKey)], chunk: Span) -> Result<Option<i32>, timeline::Error> {
    let mut through = chunk.last();
    for (level, key) in keys {
        let Some(cursor) = cache.open_stream(key, level.span(chunk))? else { return Ok(None) };
        let at = cursor.frontier().fine_through;
        let hour = match level {
            Level::Hour => at,
            Level::Shift(shift) => i32::try_from(((i64::from(at) + 1) << shift) - 1).unwrap_or(i32::MAX).min(chunk.last()),
        };
        through = through.min(hour);
    }
    Ok((through >= chunk.first()).then_some(through))
}

pub fn frontier(cache: &timeline::Cache, recording: &Recording, registration: crate::Registration, instance: &Instance, chunk: Span) -> Result<timeline::Frontier, timeline::Error> {
    let none = timeline::Frontier { fine_through: chunk.first() - 1, coarse_through: None };
    let mut out = timeline::Frontier { fine_through: chunk.last(), coarse_through: Some(chunk.last()) };
    if registration.chain() {
        let Some(cursor) = cache.open(&cache_key(recording, instance, chunk), chunk, crate::StateCodec)? else { return Ok(none) };
        out = cursor.frontier();
    }
    if registration.streams().is_some() {
        let Some(through) = stream_frontier(cache, &stream_keys(recording, instance, chunk), chunk)? else { return Ok(none) };
        out.fine_through = out.fine_through.min(through);
        out.coarse_through = out.coarse_through.map(|coarse| coarse.min(through));
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Damaged { instance: Instance, chunk: Span },
    Other(String),
}

impl Failure {
    pub fn of(error: &timeline::Error, instance: &Instance, chunk: Span) -> Self {
        match error {
            timeline::Error::Corrupt(_) | timeline::Error::Codec(_) => Failure::Damaged { instance: instance.clone(), chunk },
            other => Failure::Other(other.to_string()),
        }
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Damaged { instance, chunk } => write!(f, "the baked file of {instance} for hours {}..{} is damaged and must be rebaked", chunk.first(), chunk.last()),
            Failure::Other(why) => f.write_str(why),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub recording: Recording,
    pub span: Span,
}

fn manifest_dir(cache: &timeline::Cache, identity: &[u8]) -> std::path::PathBuf {
    let probe = CacheKey::new(identity.to_vec(), 0, ViewKey::new("manifest"), 0);
    let path = cache.path(&probe);
    path.parent().map_or(path.clone(), Path::to_path_buf)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Option<Vec<u8>> {
    (0..text.len()).step_by(2).map(|i| text.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok())).collect()
}

fn manifest_name(recording: &Recording) -> String {
    let mut key = CacheKey::new(recording.key_bytes(), u32::try_from(recording.branch).unwrap_or(u32::MAX), ViewKey::new("manifest"), 0);
    if let Some((content, language)) = &recording.content {
        key = key.with_content(content.to_vec(), language.clone());
    }
    let mut low = [0u8; 16];
    low.copy_from_slice(&blake3::hash(&key.canonical()).as_bytes()[..16]);
    format!("branch-{:020}{:039}", recording.branch, u128::from_le_bytes(low))
}

pub fn manifest_path(cache: &timeline::Cache, recording: &Recording) -> std::path::PathBuf {
    manifest_dir(cache, &recording.identity).join(format!("{}.manifest", manifest_name(recording)))
}

pub fn write_manifest(cache: &timeline::Cache, manifest: &Manifest) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = manifest_dir(cache, &manifest.recording.identity);
    std::fs::create_dir_all(&dir)?;
    let mut text = format!("identity={}
branch={}
first={}
last={}
", hex(&manifest.recording.identity), manifest.recording.branch, manifest.span.first(), manifest.span.last());
    for (run, first, last) in &manifest.recording.segments {
        text.push_str(&format!("segment={run},{first},{last}
"));
    }
    if let Some((content, language)) = &manifest.recording.content {
        text.push_str(&format!("content={}
language={language}
", hex(content)));
    }
    let path = manifest_path(cache, &manifest.recording);
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let temp = dir.join(format!("{}.{}-{stamp:x}-{}.manifest-tmp", manifest_name(&manifest.recording), std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&temp, text)?;
    let mut tries = 0;
    loop {
        match std::fs::rename(&temp, &path) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied && tries < 64 => {
                tries += 1;
                std::thread::yield_now();
            }
            Err(error) => {
                let _ = std::fs::remove_file(&temp);
                return Err(error);
            }
        }
    }
}

fn parse_manifest(text: &str) -> Option<Manifest> {
    let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name).and_then(|r| r.strip_prefix('=')));
    let identity = unhex(field("identity")?)?;
    let branch = field("branch")?.parse().ok()?;
    let span = Span::new(field("first")?.parse().ok()?, field("last")?.parse().ok()?)?;
    let mut segments = Vec::new();
    for line in text.lines().filter_map(|l| l.strip_prefix("segment=")) {
        let mut parts = line.split(',');
        let segment: (u32, i32, i32) = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
        let after = segments.last().is_none_or(|&(_, _, last): &(u32, i32, i32)| segment.1 > last);
        if parts.next().is_some() || segment.1 > segment.2 || !span.contains(segment.1) || !span.contains(segment.2) || !after {
            return None;
        }
        segments.push(segment);
    }
    let content = match (field("content"), field("language")) {
        (Some(content), Some(language)) if !language.is_empty() => Some((<[u8; 32]>::try_from(unhex(content)?).ok()?, language.to_owned())),
        (None, None) => None,
        _ => return None,
    };
    Some(Manifest { recording: Recording { identity, branch, segments, content }, span })
}

fn held_manifest(path: &Path) -> io::Result<Option<(String, Option<Manifest>)>> {
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let parsed = parse_manifest(&text);
            Ok(Some((text, parsed)))
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn absent_ok(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

pub fn take_back_manifest(cache: &timeline::Cache, manifest: &Manifest) -> io::Result<()> {
    let path = manifest_path(cache, &manifest.recording);
    if held_manifest(&path)?.is_some_and(|(_, held)| held.as_ref() == Some(manifest)) {
        absent_ok(std::fs::remove_file(&path))?;
    }
    Ok(())
}

pub fn manifest_for(cache: &timeline::Cache, recording: &Recording) -> io::Result<Option<Manifest>> {
    let Some((_, Some(held))) = held_manifest(&manifest_path(cache, recording))? else { return Ok(None) };
    Ok(Some(held).filter(|held| held.recording == *recording))
}

pub fn chain_manifests(cache: &timeline::Cache, identity: &[u8], branch: u64, segments: &[(u32, i32, i32)]) -> io::Result<Vec<Manifest>> {
    let mut out: Vec<(std::time::SystemTime, Manifest)> = listed(cache, identity)?.into_iter().filter(|(_, m)| m.recording.branch == branch && m.recording.segments == segments).collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out.into_iter().map(|(_, m)| m).collect())
}

pub fn read_manifests(cache: &timeline::Cache, identity: &[u8]) -> io::Result<Vec<Manifest>> {
    let mut out: Vec<Manifest> = listed(cache, identity)?.into_iter().map(|(_, m)| m).collect();
    out.sort_by_key(|m| std::cmp::Reverse(hours(m.span)));
    Ok(out)
}

fn listed(cache: &timeline::Cache, identity: &[u8]) -> io::Result<Vec<(std::time::SystemTime, Manifest)>> {
    let dir = manifest_dir(cache, identity);
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("manifest") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let named = |m: &Manifest| path.file_stem().and_then(|s| s.to_str()) == Some(manifest_name(&m.recording).as_str());
        let Some(manifest) = parse_manifest(&text).filter(|m| m.recording.identity == identity && named(m)) else { continue };
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        out.push((modified, manifest));
    }
    Ok(out)
}

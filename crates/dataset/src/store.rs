use std::fs::File;
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::path::Path;

use replay_columnar::container::{self, Open, ReadAt};
use timeline::{CacheKey, Span, ViewKey};

use crate::Instance;
use crate::live::Revision;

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

    fn key_bytes(&self, epoch: u32) -> Vec<u8> {
        let mut out = self.identity.clone();
        out.extend_from_slice(&self.branch.to_le_bytes());
        out.extend_from_slice(&u64::try_from(self.segments.len()).unwrap_or(u64::MAX).to_le_bytes());
        for &(run, first, last) in &self.segments {
            out.extend_from_slice(&run.to_le_bytes());
            out.extend_from_slice(&first.to_le_bytes());
            out.extend_from_slice(&last.to_le_bytes());
        }
        out.extend_from_slice(&epoch.to_le_bytes());
        out
    }
}

pub const BAKE_EPOCH: u32 = 5;

const IDENTITY_DOMAIN: &[u8] = b"battleplan-recording-revision/v3";

pub fn recording_identity(path: &Path) -> io::Result<Vec<u8>> {
    committed_identity(&File::open(path)?)
}

pub fn committed_identity(held: &(impl ReadAt + ?Sized)) -> io::Result<Vec<u8>> {
    committed_revision(held).map(revision_identity)
}

pub fn committed_revision(held: &(impl ReadAt + ?Sized)) -> io::Result<Revision> {
    let (root, length) = container::locate(held, Open::Saved)?.ok_or_else(|| io::Error::other("the recording holds no saved revision yet, so it has no key"))?;
    let number = container::read_root(held, &root)?.revision;
    Ok(Revision { number, length, root: root.digest })
}

pub fn revision_identity(revision: Revision) -> Vec<u8> {
    let mut out = Vec::with_capacity(IDENTITY_DOMAIN.len() + 32);
    out.extend_from_slice(IDENTITY_DOMAIN);
    out.extend_from_slice(&revision.number.to_le_bytes());
    out.extend_from_slice(&revision.length.to_le_bytes());
    out.extend_from_slice(&revision.root);
    out
}

pub fn cache_key(recording: &Recording, instance: &Instance, chunk: Span) -> CacheKey {
    unit_key(BAKE_EPOCH, recording, instance, chunk, None)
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

fn unit_key(epoch: u32, recording: &Recording, instance: &Instance, chunk: Span, level: Option<Level>) -> CacheKey {
    let mut view = ViewKey::new(instance.name()).param("chunk", chunk.first().to_string());
    match level {
        None => {}
        Some(Level::Hour) => view = view.param("level", "hour"),
        Some(Level::Shift(shift)) => view = view.param("level", format!("shift-{shift}-through-{}", chunk.last())),
    }
    for (name, value) in instance.params.iter() {
        view = view.param(format!("{DATASET_PARAM}{name}"), value);
    }
    let key = CacheKey::new(recording.key_bytes(epoch), u32::try_from(recording.branch).unwrap_or(u32::MAX), view, instance.descriptor.version);
    match (&recording.content, instance.descriptor.content) {
        (Some((content, language)), true) => key.with_content(content.to_vec(), language.clone()),
        _ => key,
    }
}

pub fn stream_key(recording: &Recording, instance: &Instance, chunk: Span, level: Level) -> CacheKey {
    unit_key(BAKE_EPOCH, recording, instance, chunk, Some(level))
}

pub fn stream_keys(recording: &Recording, instance: &Instance, chunk: Span) -> Vec<(Level, CacheKey)> {
    Level::all().map(|level| (level, stream_key(recording, instance, chunk, level))).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnitKeys {
    pub chain: Option<CacheKey>,
    pub streams: Vec<(Level, CacheKey)>,
}

fn unit_keys_in(epoch: u32, recording: &Recording, registration: crate::Registration, instance: &Instance, chunk: Span) -> UnitKeys {
    UnitKeys {
        chain: registration.chain().then(|| unit_key(epoch, recording, instance, chunk, None)),
        streams: registration.streams().map_or_else(Vec::new, |_| Level::all().map(|level| (level, unit_key(epoch, recording, instance, chunk, Some(level)))).collect()),
    }
}

pub fn unit_keys(recording: &Recording, registration: crate::Registration, instance: &Instance, chunk: Span) -> UnitKeys {
    unit_keys_in(BAKE_EPOCH, recording, registration, instance, chunk)
}

#[cfg(any(test, feature = "test-support"))]
pub fn unit_keys_at(epoch: u32, recording: &Recording, registration: crate::Registration, instance: &Instance, chunk: Span) -> UnitKeys {
    unit_keys_in(epoch, recording, registration, instance, chunk)
}

impl UnitKeys {
    pub fn paths(&self, cache: &timeline::Cache) -> Vec<std::path::PathBuf> {
        self.chain.iter().map(|key| cache.path(key)).chain(self.streams.iter().map(|(_, key)| cache.stream_path(key))).collect()
    }
}

pub fn discard_unit(cache: &timeline::Cache, recording: &Recording, registration: crate::Registration, instance: &Instance, chunk: Span) -> io::Result<bool> {
    discard_keys(cache, recording, &unit_keys(recording, registration, instance, chunk), || {})
}

#[cfg(any(test, feature = "test-support"))]
pub fn discard_unit_between(cache: &timeline::Cache, recording: &Recording, registration: crate::Registration, instance: &Instance, chunk: Span, between: impl FnMut()) -> io::Result<bool> {
    discard_keys(cache, recording, &unit_keys(recording, registration, instance, chunk), between)
}

fn discard_keys(cache: &timeline::Cache, recording: &Recording, keys: &UnitKeys, mut between: impl FnMut()) -> io::Result<bool> {
    let paths = keys.paths(cache);
    if let Some(path) = paths.iter().find(|path| recording_identity(path).is_ok_and(|held| held == recording.identity)) {
        return Err(io::Error::new(io::ErrorKind::InvalidData, format!("{} is the recording itself, so no file of the unit was removed", path.display())));
    }
    if let Some(key) = &keys.chain {
        cache.discard(key)?;
        between();
    }
    for (_, key) in &keys.streams {
        cache.discard_stream(key)?;
        between();
    }
    for path in &paths {
        if path.try_exists()? {
            return Ok(false);
        }
    }
    Ok(true)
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

pub fn frontier(cache: &timeline::Cache, recording: &Recording, registration: crate::Registration, instance: &Instance, chunk: Span) -> Result<Option<timeline::Frontier>, timeline::Error> {
    let keys = unit_keys(recording, registration, instance, chunk);
    let mut out = timeline::Frontier { fine_through: chunk.last(), coarse_through: Some(chunk.last()) };
    if let Some(key) = &keys.chain {
        let Some(cursor) = cache.open(key, chunk, crate::StateCodec::of(instance.descriptor))? else { return Ok(None) };
        out = cursor.frontier();
    }
    if !keys.streams.is_empty() {
        let Some(through) = stream_frontier(cache, &keys.streams, chunk)? else { return Ok(None) };
        out.fine_through = out.fine_through.min(through);
        out.coarse_through = out.coarse_through.map(|coarse| coarse.min(through));
    }
    Ok(Some(out))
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

fn manifest_name(epoch: u32, manifest: &Manifest) -> String {
    let (recording, span) = (&manifest.recording, manifest.span);
    let view = ViewKey::new("manifest").param("first", span.first().to_string()).param("last", span.last().to_string());
    let mut key = CacheKey::new(recording.key_bytes(epoch), u32::try_from(recording.branch).unwrap_or(u32::MAX), view, 0);
    if let Some((content, language)) = &recording.content {
        key = key.with_content(content.to_vec(), language.clone());
    }
    let mut low = [0u8; 16];
    low.copy_from_slice(&blake3::hash(&key.canonical()).as_bytes()[..16]);
    format!("branch-{:020}{:039}", recording.branch, u128::from_le_bytes(low))
}

pub fn manifest_path(cache: &timeline::Cache, manifest: &Manifest) -> std::path::PathBuf {
    manifest_dir(cache, &manifest.recording.identity).join(format!("{}.manifest", manifest_name(BAKE_EPOCH, manifest)))
}

#[cfg(any(test, feature = "test-support"))]
pub fn manifest_path_at(cache: &timeline::Cache, epoch: u32, manifest: &Manifest) -> std::path::PathBuf {
    manifest_dir(cache, &manifest.recording.identity).join(format!("{}.manifest", manifest_name(epoch, manifest)))
}

fn replace(manifest: &Manifest, path: &Path, text: &str) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = path.parent().unwrap_or(path);
    std::fs::create_dir_all(dir)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let temp = dir.join(format!("{}.{}-{stamp:x}-{}.manifest-tmp", manifest_name(BAKE_EPOCH, manifest), std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    std::fs::write(&temp, text)?;
    let mut tries = 0;
    loop {
        match std::fs::rename(&temp, path) {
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

fn manifest_text(manifest: &Manifest) -> String {
    let mut text = format!("identity={}\nbranch={}\nfirst={}\nlast={}\n", hex(&manifest.recording.identity), manifest.recording.branch, manifest.span.first(), manifest.span.last());
    for (run, first, last) in &manifest.recording.segments {
        text.push_str(&format!("segment={run},{first},{last}\n"));
    }
    if let Some((content, language)) = &manifest.recording.content {
        text.push_str(&format!("content={}\nlanguage={language}\n", hex(content)));
    }
    text
}

pub fn write_manifest(cache: &timeline::Cache, manifest: &Manifest) -> io::Result<()> {
    replace(manifest, &manifest_path(cache, manifest), &manifest_text(manifest))
}

const MANIFEST: &str = "manifest";
const STARTED: &str = "started";

pub fn discovery_path(cache: &timeline::Cache, manifest: &Manifest) -> std::path::PathBuf {
    manifest_dir(cache, &manifest.recording.identity).join(format!("{}.{STARTED}", manifest_name(BAKE_EPOCH, manifest)))
}

pub fn write_discovery(cache: &timeline::Cache, manifest: &Manifest) -> io::Result<()> {
    replace(manifest, &discovery_path(cache, manifest), &manifest_text(manifest))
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

fn absent_ok(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

pub fn take_back_manifest(cache: &timeline::Cache, manifest: &Manifest) -> io::Result<()> {
    absent_ok(std::fs::remove_file(manifest_path(cache, manifest)))
}

pub fn published(cache: &timeline::Cache, manifest: &Manifest) -> io::Result<bool> {
    match std::fs::read_to_string(manifest_path(cache, manifest)) {
        Ok(text) => Ok(parse_manifest(&text).as_ref() == Some(manifest)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub fn chain_manifests(cache: &timeline::Cache, identity: &[u8], branch: u64, segments: &[(u32, i32, i32)]) -> io::Result<Vec<Manifest>> {
    let mut out: Vec<(std::time::SystemTime, Manifest)> = listed(cache, identity, MANIFEST)?.into_iter().filter(|(_, m)| m.recording.branch == branch && m.recording.segments == segments).collect();
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out.into_iter().map(|(_, m)| m).collect())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Discovered {
    pub manifest: Manifest,
    pub certified: bool,
}

pub fn chain_variants(cache: &timeline::Cache, identity: &[u8], branch: u64, segments: &[(u32, i32, i32)]) -> io::Result<Vec<Discovered>> {
    let mut out: Vec<(std::time::SystemTime, Discovered)> = Vec::new();
    for (certified, extension) in [(true, MANIFEST), (false, STARTED)] {
        for (modified, manifest) in listed(cache, identity, extension)?.into_iter().filter(|(_, m)| m.recording.branch == branch && m.recording.segments == segments) {
            match out.iter_mut().find(|(_, held)| held.manifest == manifest) {
                Some((at, held)) => {
                    *at = (*at).max(modified);
                    held.certified |= certified;
                }
                None => out.push((modified, Discovered { manifest, certified })),
            }
        }
    }
    out.sort_by(|a, b| b.0.cmp(&a.0));
    Ok(out.into_iter().map(|(_, d)| d).collect())
}

pub fn read_manifests(cache: &timeline::Cache, identity: &[u8]) -> io::Result<Vec<Manifest>> {
    let mut out: Vec<Manifest> = listed(cache, identity, MANIFEST)?.into_iter().map(|(_, m)| m).collect();
    out.sort_by_key(|m| std::cmp::Reverse(hours(m.span)));
    Ok(out)
}

fn listed(cache: &timeline::Cache, identity: &[u8], extension: &str) -> io::Result<Vec<(std::time::SystemTime, Manifest)>> {
    let dir = manifest_dir(cache, identity);
    let mut out = Vec::new();
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(out),
        Err(error) => return Err(error),
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some(extension) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let named = |m: &Manifest| path.file_stem().and_then(|s| s.to_str()) == Some(manifest_name(BAKE_EPOCH, m).as_str());
        let Some(manifest) = parse_manifest(&text).filter(|m| m.recording.identity == identity && named(m)) else { continue };
        let modified = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
        out.push((modified, manifest));
    }
    Ok(out)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reported {
    Whole,
    Withheld(String),
    Incomplete(String),
}

const REPORT_VERSION: &str = "battleplan-bake-report=2";

pub fn report_path(cache: &timeline::Cache, manifest: &Manifest) -> std::path::PathBuf {
    manifest_dir(cache, &manifest.recording.identity).join(format!("{}.report", manifest_name(BAKE_EPOCH, manifest)))
}

pub fn write_report(cache: &timeline::Cache, manifest: &Manifest, instances: &[(String, u32, Reported)]) -> io::Result<()> {
    let flat = |text: &str| text.replace(['\n', '\r', '\t'], " ");
    let mut text = format!("{REPORT_VERSION}\n");
    for (instance, version, reported) in instances {
        let instance = flat(instance);
        match reported {
            Reported::Whole => text.push_str(&format!("whole={version}\t{instance}\n")),
            Reported::Withheld(why) => text.push_str(&format!("withheld={version}\t{instance}\t{}\n", flat(why))),
            Reported::Incomplete(why) => text.push_str(&format!("incomplete={version}\t{instance}\t{}\n", flat(why))),
        }
    }
    replace(manifest, &report_path(cache, manifest), &text)
}

pub fn read_report(cache: &timeline::Cache, manifest: &Manifest, version: impl Fn(&str) -> Option<u32>) -> io::Result<Option<Vec<(String, Reported)>>> {
    let text = match std::fs::read_to_string(report_path(cache, manifest)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let refused = |why: &str| io::Error::new(io::ErrorKind::InvalidData, format!("the bake's report for branch {} is refused: {why}", manifest.recording.branch));
    let mut lines = text.lines();
    if lines.next() != Some(REPORT_VERSION) {
        return Err(refused("it is not a version this build reads"));
    }
    let mut out = Vec::new();
    for line in lines {
        let (outcome, rest) = line.split_once('=').ok_or_else(|| refused(&format!("it holds a line it does not know: {line}")))?;
        let mut fields = rest.splitn(3, '\t');
        let (Some(written), Some(instance)) = (fields.next().and_then(|v| v.parse::<u32>().ok()), fields.next()) else {
            return Err(refused(&format!("a line names no version and instance: {line}")));
        };
        let why = fields.next().map(str::to_owned);
        let reported = match (outcome, why) {
            ("whole", None) => Reported::Whole,
            ("withheld", Some(why)) => Reported::Withheld(why),
            ("incomplete", Some(why)) => Reported::Incomplete(why),
            _ => return Err(refused(&format!("it holds a line it does not know: {line}"))),
        };
        let name = instance.split_once('?').map_or(instance, |(name, _)| name);
        if version(name) == Some(written) {
            out.push((instance.to_owned(), reported));
        }
    }
    Ok(Some(out))
}

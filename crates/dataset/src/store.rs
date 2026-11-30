use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use timeline::{CacheKey, Span, ViewKey};

use crate::Instance;

pub const CHUNK_HOURS: i32 = 4320;

pub fn chunks(branch: Span) -> Vec<Span> {
    let mut out = Vec::new();
    let mut start = branch.first();
    while start <= branch.last() {
        let end = (start.div_euclid(CHUNK_HOURS) + 1) * CHUNK_HOURS - 1;
        let last = end.min(branch.last());
        out.extend(Span::new(start, last));
        start = last + 1;
    }
    out
}

pub fn chunk_of(chunks: &[Span], hour: i32) -> Option<usize> {
    let at = chunks.partition_point(|span| span.last() < hour);
    chunks.get(at).filter(|span| span.contains(hour)).map(|_| at)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    pub identity: Vec<u8>,
    pub branch: u32,
    pub content: Option<([u8; 32], String)>,
}

const PROBE: u64 = 4 << 20;

pub fn recording_identity(path: &Path) -> io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut hash = blake3::Hasher::new();
    hash.update(b"battleplan-recording-identity/v1");
    hash.update(&len.to_le_bytes());
    let mut buffer = vec![0u8; usize::try_from(PROBE.min(len)).unwrap_or(0)];
    file.read_exact(&mut buffer)?;
    hash.update(&buffer);
    if len > PROBE {
        let tail = PROBE.min(len - PROBE);
        file.seek(SeekFrom::Start(len - tail))?;
        buffer.resize(usize::try_from(tail).unwrap_or(0), 0);
        file.read_exact(&mut buffer)?;
        hash.update(&buffer);
    }
    Ok(hash.finalize().as_bytes().to_vec())
}

pub fn cache_key(recording: &Recording, instance: &Instance, chunk: Span) -> CacheKey {
    let mut view = ViewKey::new(instance.name()).param("chunk", chunk.first().to_string());
    for (name, value) in instance.params.iter() {
        view = view.param(name, value);
    }
    let key = CacheKey::new(recording.identity.clone(), recording.branch, view, instance.descriptor.version);
    match (&recording.content, instance.descriptor.content) {
        (Some((content, language)), true) => key.with_content(content.to_vec(), language.clone()),
        _ => key,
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

pub fn write_manifest(cache: &timeline::Cache, manifest: &Manifest) -> io::Result<()> {
    let dir = manifest_dir(cache, &manifest.recording.identity);
    std::fs::create_dir_all(&dir)?;
    let mut text = format!("identity={}\nbranch={}\nfirst={}\nlast={}\n", hex(&manifest.recording.identity), manifest.recording.branch, manifest.span.first(), manifest.span.last());
    if let Some((content, language)) = &manifest.recording.content {
        text.push_str(&format!("content={}\nlanguage={language}\n", hex(content)));
    }
    let path = dir.join(format!("branch-{}.manifest", manifest.recording.branch));
    let temp = path.with_extension("manifest.tmp");
    std::fs::write(&temp, text)?;
    std::fs::rename(&temp, &path)
}

pub fn read_manifests(cache: &timeline::Cache, identity: &[u8]) -> io::Result<Vec<Manifest>> {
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
        let text = std::fs::read_to_string(&path)?;
        let field = |name: &str| text.lines().find_map(|l| l.strip_prefix(name).and_then(|r| r.strip_prefix('='))).map(str::to_owned);
        let parsed = (|| {
            let identity = unhex(&field("identity")?)?;
            let branch = field("branch")?.parse().ok()?;
            let span = Span::new(field("first")?.parse().ok()?, field("last")?.parse().ok()?)?;
            let content = match (field("content").and_then(|c| unhex(&c)), field("language")) {
                (Some(content), Some(language)) => Some((<[u8; 32]>::try_from(content).ok()?, language)),
                _ => None,
            };
            Some(Manifest { recording: Recording { identity, branch, content }, span })
        })();
        out.extend(parsed.filter(|m| m.recording.identity == identity));
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.span.last() - m.span.first()));
    Ok(out)
}

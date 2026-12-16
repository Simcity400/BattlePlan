use std::{
    fs, io,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use serde::{Serialize, de::DeserializeOwned};

const MAGIC: [u8; 8] = *b"BPCACHE\x01";
const HEADER_LEN: usize = 8 + 4 + 32 + 32;
const CACHE_ROOT: &str = "map-cache";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digest(pub [u8; 32]);

pub struct KeyHasher(blake3::Hasher);

impl Default for KeyHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyHasher {
    pub fn new() -> Self {
        Self(blake3::Hasher::new())
    }

    pub fn update_u8(&mut self, value: u8) {
        self.0.update(&[value]);
    }

    pub fn update_bool(&mut self, value: bool) {
        self.update_u8(u8::from(value));
    }

    pub fn update_u32(&mut self, value: u32) {
        self.0.update(&value.to_le_bytes());
    }

    pub fn update_i32(&mut self, value: i32) {
        self.0.update(&value.to_le_bytes());
    }

    pub fn update_u64(&mut self, value: u64) {
        self.0.update(&value.to_le_bytes());
    }

    pub fn update_fixed(&mut self, bytes: &[u8]) {
        self.0.update(bytes);
    }

    pub fn update_bytes(&mut self, bytes: &[u8]) {
        self.update_u64(bytes.len() as u64);
        self.0.update(bytes);
    }

    pub fn update_str(&mut self, value: &str) {
        self.update_bytes(value.as_bytes());
    }

    pub fn finish(self) -> Digest {
        Digest(*self.0.finalize().as_bytes())
    }
}

pub fn entry_path(cache_dir: &Path, namespace: &str, name: &str) -> PathBuf {
    cache_dir
        .join(CACHE_ROOT)
        .join(namespace)
        .join(format!("{name}.bin"))
}

fn frame_header(version: u32, key: Digest, payload: &[u8]) -> [u8; HEADER_LEN] {
    let mut header = [0; HEADER_LEN];
    header[..8].copy_from_slice(&MAGIC);
    header[8..12].copy_from_slice(&version.to_le_bytes());
    header[12..44].copy_from_slice(&key.0);
    header[44..].copy_from_slice(blake3::hash(payload).as_bytes());
    header
}

pub fn encode_frame(version: u32, key: Digest, payload: &[u8]) -> Vec<u8> {
    [frame_header(version, key, payload).as_slice(), payload].concat()
}

pub fn verify_frame(bytes: &[u8], version: u32, key: Digest) -> Option<&[u8]> {
    if bytes.len() < HEADER_LEN || bytes[0..8] != MAGIC {
        return None;
    }
    let stored_version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if stored_version != version || bytes[12..44] != key.0 {
        return None;
    }
    let payload = &bytes[HEADER_LEN..];
    if blake3::hash(payload).as_bytes() != &bytes[44..HEADER_LEN] {
        return None;
    }
    Some(payload)
}

const WITNESSED_MAGIC: [u8; 8] = *b"BPCACHE\x02";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
pub struct Witnesses(pub(crate) Vec<Witness>);

impl Witnesses {
    pub fn split_by_lower_path(self) -> std::collections::HashMap<Vec<u8>, Self> {
        let mut by_path: std::collections::HashMap<Vec<u8>, Vec<Witness>> =
            std::collections::HashMap::with_capacity(self.0.len());
        for w in self.0 {
            let key = w.path.to_ascii_lowercase();
            by_path.entry(key).or_default().push(w);
        }
        by_path
            .into_iter()
            .map(|(k, v)| (k, Self(v)))
            .collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) struct Witness {
    pub path: Vec<u8>,
    pub layer: Option<u64>,
    pub outcome: WitnessOutcome,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, serde::Deserialize)]
pub(crate) enum WitnessOutcome {
    Bytes { length: u64, digest: [u8; 32] },
    Probe(bool),
    Error { kind: String, message: String, payload: Option<(u64, [u8; 32])> },
}

fn encode_witnessed_frame(version: u32, key: Digest, witnesses: &Witnesses, payload: &[u8]) -> Option<Vec<u8>> {
    let witnessed = encode_serde(witnesses).ok()?;
    let mut body = Vec::with_capacity(4 + witnessed.len() + payload.len());
    body.extend_from_slice(&u32::try_from(witnessed.len()).ok()?.to_le_bytes());
    body.extend_from_slice(&witnessed);
    body.extend_from_slice(payload);
    let mut frame = encode_frame(version, key, &body);
    frame[..8].copy_from_slice(&WITNESSED_MAGIC);
    Some(frame)
}

pub fn write_witnessed(path: PathBuf, version: u32, key: Digest, witnesses: &Witnesses, payload: &[u8]) {
    if crate::stop::requested() {
        return;
    }
    send_write_job(WriteJob::Witnessed {
        path,
        version,
        key,
        witnesses: witnesses.clone(),
        payload: payload.to_vec(),
    });
}

pub fn write_witnessed_lazy(
    path: PathBuf,
    version: u32,
    key: Digest,
    witnesses: Witnesses,
    encode: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
) {
    if crate::stop::requested() {
        return;
    }
    send_write_job(WriteJob::WitnessedLazy {
        path,
        version,
        key,
        witnesses,
        encode: Box::new(encode),
    });
}

pub(crate) fn read_witnessed(
    path: &Path,
    version: u32,
    key: Digest,
    want_witnesses: bool,
) -> Option<(Witnesses, std::sync::Arc<Vec<u8>>, usize)> {
    let mut bytes = fs::read(path).ok()?;
    if bytes.len() < HEADER_LEN || bytes[0..8] != WITNESSED_MAGIC {
        return None;
    }
    bytes[..8].copy_from_slice(&MAGIC);
    let body = verify_frame(&bytes, version, key)?;
    let length = usize::try_from(u32::from_le_bytes(body.get(..4)?.try_into().ok()?)).ok()?;
    let witness_slice = body.get(4..4 + length)?;
    let witnesses = if want_witnesses {
        decode_serde(witness_slice).or_else(|| rmp_serde::from_slice(witness_slice).ok())?
    } else {
        Witnesses::default()
    };
    let offset = HEADER_LEN + 4 + length;
    bytes.drain(..offset);
    bytes.shrink_to_fit();
    Some((witnesses, std::sync::Arc::new(bytes), 0))
}

pub fn read_verified(path: &Path, version: u32, key: Digest) -> Option<Vec<u8>> {
    read_verified_with(path, version, key, |payload| Some(payload.to_vec()))
}

pub fn write_verified(path: &Path, version: u32, key: Digest, payload: &[u8]) -> io::Result<()> {
    write_atomic(path, &frame_header(version, key, payload), payload)
}

pub fn read_verified_with<T>(
    path: &Path,
    version: u32,
    key: Digest,
    decode: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    let bytes = fs::read(path).ok()?;
    let payload = verify_frame(&bytes, version, key)?;
    decode(payload)
}

pub fn write_verified_file(path: &Path, version: u32, key: Digest, payload: &Path) -> io::Result<()> {
    let mut source = fs::File::open(payload)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(&mut source)?;
    let mut header = [0; HEADER_LEN];
    header[..8].copy_from_slice(&MAGIC);
    header[8..12].copy_from_slice(&version.to_le_bytes());
    header[12..44].copy_from_slice(&key.0);
    header[44..].copy_from_slice(hasher.finalize().as_bytes());
    source.seek(io::SeekFrom::Start(0))?;
    write_atomic_with(path, |file| {
        file.write_all(&header)?;
        io::copy(&mut source, file).map(drop)
    })
}

pub fn copy_verified(path: &Path, version: u32, key: Digest, out: &mut dyn Write) -> io::Result<Option<u64>> {
    let mut file = fs::File::open(path)?;
    let mut header = [0; HEADER_LEN];
    if file.read_exact(&mut header).is_err()
        || header[0..8] != MAGIC
        || header[8..12] != version.to_le_bytes()
        || header[12..44] != key.0
    {
        return Ok(None);
    }
    let mut hasher = blake3::Hasher::new();
    let mut buffer = vec![0; 1 << 20];
    let mut copied = 0u64;
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        out.write_all(&buffer[..read])?;
        copied += read as u64;
    }
    Ok((hasher.finalize().as_bytes() == &header[44..]).then_some(copied))
}

fn write_atomic(path: &Path, header: &[u8], bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, |file| file.write_all(header).and_then(|()| file.write_all(bytes)))
}

fn write_atomic_with(path: &Path, fill: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cache path has no parent"));
    };
    fs::create_dir_all(parent)?;
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".tmp.{}.{seq}", std::process::id()));
    let mut file = fs::File::create(&tmp)?;
    let written = fill(&mut file);
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    match fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(first_err) => {
            let _ = fs::remove_file(path);
            match fs::rename(&tmp, path) {
                Ok(()) => Ok(()),
                Err(_) => {
                    let _ = fs::remove_file(&tmp);
                    Err(first_err)
                }
            }
        }
    }
}

enum WriteJob {
    Write { path: PathBuf, header: Option<[u8; HEADER_LEN]>, payload: Vec<u8> },
    Witnessed { path: PathBuf, version: u32, key: Digest, witnesses: Witnesses, payload: Vec<u8> },
    WitnessedLazy { path: PathBuf, version: u32, key: Digest, witnesses: Witnesses, encode: Box<dyn FnOnce() -> Option<Vec<u8>> + Send> },
    Flush(mpsc::SyncSender<()>),
}

fn writer_slot() -> &'static Mutex<Option<mpsc::Sender<WriteJob>>> {
    static SLOT: OnceLock<Mutex<Option<mpsc::Sender<WriteJob>>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn handle_write_job(job: WriteJob) {
    match job {
        WriteJob::Write { path, header, payload } => {
            let _ = write_atomic(&path, header.as_ref().map_or(&[], |bytes| bytes.as_slice()), &payload);
        }
        WriteJob::Witnessed { path, version, key, witnesses, payload } => {
            if let Some(frame) = encode_witnessed_frame(version, key, &witnesses, &payload) {
                let _ = write_atomic(&path, &[], &frame);
            }
        }
        WriteJob::WitnessedLazy { path, version, key, witnesses, encode } => {
            if let Some(payload) = encode()
                && let Some(frame) = encode_witnessed_frame(version, key, &witnesses, &payload)
            {
                let _ = write_atomic(&path, &[], &frame);
            }
        }
        WriteJob::Flush(done) => {
            engine_allocation::collect();
            let _ = done.send(());
        }
    }
}

fn send_write_job(mut job: WriteJob) {
    let mut slot = writer_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(tx) = slot.as_ref() {
        match tx.send(job) {
            Ok(()) => return,
            Err(mpsc::SendError(returned)) => {
                job = returned;
                *slot = None;
            }
        }
    }
    let (tx, rx) = mpsc::channel::<WriteJob>();
    if tx.send(job).is_err() {
        return;
    }
    *slot = Some(tx);
    let _ = std::thread::Builder::new()
        .name("map cache writer".into())
        .spawn(move || {
            let idle = Duration::from_millis(200);
            loop {
                match rx.recv_timeout(idle) {
                    Ok(job) => handle_write_job(job),
                    Err(mpsc::RecvTimeoutError::Timeout) => {
                        let mut slot = writer_slot().lock().unwrap_or_else(|e| e.into_inner());
                        if let Ok(job) = rx.try_recv() {
                            drop(slot);
                            handle_write_job(job);
                            continue;
                        }
                        *slot = None;
                        engine_allocation::collect();
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
}

pub fn write_async(path: PathBuf, bytes: Vec<u8>) {
    if crate::stop::requested() {
        return;
    }
    send_write_job(WriteJob::Write { path, header: None, payload: bytes });
}

fn write_payload(path: PathBuf, version: u32, key: Digest, payload: Vec<u8>) {
    if crate::stop::requested() {
        return;
    }
    let header = frame_header(version, key, &payload);
    send_write_job(WriteJob::Write { path, header: Some(header), payload });
}

pub fn flush_async() {
    let done_rx = {
        let slot = writer_slot().lock().unwrap_or_else(|e| e.into_inner());
        let Some(tx) = slot.as_ref() else {
            return;
        };
        let (done_tx, done_rx) = mpsc::sync_channel(1);
        if tx.send(WriteJob::Flush(done_tx)).is_err() {
            return;
        }
        done_rx
    };
    let _ = done_rx.recv();
}

pub fn load_or_build_bytes<T>(
    cache_dir: Option<&Path>,
    namespace: &str,
    name: &str,
    version: u32,
    key: Digest,
    build: impl FnOnce() -> io::Result<T>,
    encode: impl FnOnce(&T) -> Vec<u8>,
    decode: impl FnOnce(&[u8]) -> Option<T>,
) -> io::Result<T> {
    let path = cache_dir
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| entry_path(dir, namespace, name));
    if let Some(path) = &path
        && let Some(value) = read_verified_with(path, version, key, decode)
    {
        return Ok(value);
    }
    let value = build()?;
    if let Some(path) = path {
        let payload = encode(&value);
        write_payload(path, version, key, payload);
    }
    Ok(value)
}

pub(crate) fn encode_serde<T: Serialize>(value: &T) -> io::Result<Vec<u8>> {
    rmp_serde::to_vec(value).map_err(|error| io::Error::other(error.to_string()))
}

pub(crate) fn decode_serde<T: DeserializeOwned>(payload: &[u8]) -> Option<T> {
    rmp_serde::from_slice(payload).ok()
}

pub fn read_verified_serde<T: DeserializeOwned>(
    path: &Path,
    version: u32,
    key: Digest,
) -> Option<T> {
    read_verified_with(path, version, key, decode_serde)
}

pub fn write_verified_serde<T: Serialize>(
    path: &Path,
    version: u32,
    key: Digest,
    value: &T,
) -> io::Result<()> {
    let payload = encode_serde(value)?;
    write_verified(path, version, key, &payload)
}

pub fn load_or_build_serde<T>(
    cache_dir: Option<&Path>,
    namespace: &str,
    name: &str,
    version: u32,
    key: Digest,
    build: impl FnOnce() -> io::Result<T>,
) -> io::Result<T>
where
    T: Serialize + DeserializeOwned,
{
    let path = cache_dir
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| entry_path(dir, namespace, name));
    if let Some(path) = &path
        && let Some(value) = read_verified_with(path, version, key, decode_serde)
    {
        return Ok(value);
    }
    let value = build()?;
    if let Some(path) = path
        && let Ok(payload) = encode_serde(&value)
    {
        write_payload(path, version, key, payload);
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bp_disk_cache_{name}_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn roundtrip_corruption_version_and_bounded_overwrite() {
        let dir = temp_dir("bounded");
        let mut h1 = KeyHasher::new();
        h1.update_str("vanilla-stack");
        let key_a = h1.finish();
        let mut builds = 0usize;

        let v1: Vec<u32> = load_or_build_serde(Some(&dir), "ns", "entry", 1, key_a, || {
            builds += 1;
            Ok(vec![10, 20, 30])
        })
        .unwrap();
        assert_eq!(v1, vec![10, 20, 30]);
        assert_eq!(builds, 1);
        flush_async();

        let v2: Vec<u32> = load_or_build_serde(Some(&dir), "ns", "entry", 1, key_a, || {
            builds += 1;
            Ok(vec![99])
        })
        .unwrap();
        assert_eq!(v2, vec![10, 20, 30]);
        assert_eq!(builds, 1);

        let path = entry_path(&dir, "ns", "entry");
        let mut raw = fs::read(&path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        fs::write(&path, raw).unwrap();

        let v3: Vec<u32> = load_or_build_serde(Some(&dir), "ns", "entry", 1, key_a, || {
            builds += 1;
            Ok(vec![42, 43])
        })
        .unwrap();
        assert_eq!(v3, vec![42, 43]);
        assert_eq!(builds, 2);
        flush_async();

        let v4: Vec<u32> = load_or_build_serde(Some(&dir), "ns", "entry", 2, key_a, || {
            builds += 1;
            Ok(vec![7, 8, 9])
        })
        .unwrap();
        assert_eq!(v4, vec![7, 8, 9]);
        assert_eq!(builds, 3);
        flush_async();

        let mut h2 = KeyHasher::new();
        h2.update_str("mod-stack-b");
        let key_b = h2.finish();
        assert_ne!(key_a, key_b);
        let v5: Vec<u32> = load_or_build_serde(Some(&dir), "ns", "entry", 2, key_b, || {
            builds += 1;
            Ok(vec![100, 200])
        })
        .unwrap();
        assert_eq!(v5, vec![100, 200]);
        assert_eq!(builds, 4);
        flush_async();

        let ns_dir = dir.join(CACHE_ROOT).join("ns");
        let count = fs::read_dir(&ns_dir).unwrap().count();
        assert_eq!(count, 1, "switching keys overwrites the single bounded slot");

        let _ = fs::remove_dir_all(&dir);
    }
}

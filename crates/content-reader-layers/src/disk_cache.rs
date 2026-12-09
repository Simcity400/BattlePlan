use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

use content_reader_parser::{
    DiagnosticKind,
    parser::{Item, Kind, Operator, Value},
};

const MAGIC: [u8; 8] = *b"BPCR\x00\x02\x00\x00";
const HEADER_LEN: usize = 8 + 4 + 32 + 32;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digest(pub [u8; 32]);

impl Digest {
    pub fn short_hex(&self) -> String {
        let mut out = String::with_capacity(32);
        for byte in &self.0[..16] {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }
}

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

pub fn entry_path(cache_dir: &Path, namespace: &str, key: Digest, name: &str) -> PathBuf {
    cache_dir
        .join("map-derived")
        .join(namespace)
        .join(key.short_hex())
        .join(format!("{name}.bin"))
}

pub fn encode_frame(version: u32, key: Digest, payload: &[u8]) -> Vec<u8> {
    let checksum = blake3::hash(payload);
    let mut out = Vec::with_capacity(HEADER_LEN + payload.len());
    out.extend_from_slice(&MAGIC);
    out.extend_from_slice(&version.to_le_bytes());
    out.extend_from_slice(&key.0);
    out.extend_from_slice(checksum.as_bytes());
    out.extend_from_slice(payload);
    out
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
    let actual = blake3::hash(payload);
    if actual.as_bytes() != &bytes[44..76] {
        return None;
    }
    Some(payload)
}

pub fn read_verified(path: &Path, version: u32, key: Digest) -> Option<Vec<u8>> {
    let mut bytes = fs::read(path).ok()?;
    let _ = verify_frame(&bytes, version, key)?;
    let new_len = bytes.len() - HEADER_LEN;
    bytes.copy_within(HEADER_LEN.., 0);
    bytes.truncate(new_len);
    Some(bytes)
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

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "cache path has no parent",
        ));
    };
    fs::create_dir_all(parent)?;
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{}.{}.{}.tmp",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("cache"),
        std::process::id(),
        seq,
    ));
    fs::write(&tmp, bytes)?;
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
    Write(PathBuf, Vec<u8>),
    Flush(mpsc::SyncSender<()>),
}

fn writer_slot() -> &'static Mutex<Option<mpsc::Sender<WriteJob>>> {
    static SLOT: OnceLock<Mutex<Option<mpsc::Sender<WriteJob>>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn handle_write_job(job: WriteJob) {
    match job {
        WriteJob::Write(path, bytes) => {
            let _ = write_atomic(&path, &bytes);
        }
        WriteJob::Flush(done) => {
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
        .name("content reader cache writer".into())
        .spawn(move || {
            let idle = std::time::Duration::from_millis(200);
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
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }
            }
        });
}

pub fn write_async(path: PathBuf, bytes: Vec<u8>) {
    send_write_job(WriteJob::Write(path, bytes));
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

pub fn load_or_build<T, F, E, D>(
    cache_dir: Option<&Path>,
    namespace: &str,
    name: &str,
    version: u32,
    key: Digest,
    build: F,
    encode: E,
    decode: D,
) -> io::Result<T>
where
    F: FnOnce() -> io::Result<T>,
    E: FnOnce(&T, &mut BinWriter),
    D: FnOnce(&mut BinReader<'_>) -> Option<T>,
{
    let path = cache_dir
        .filter(|dir| !dir.as_os_str().is_empty())
        .map(|dir| entry_path(dir, namespace, key, name));
    if let Some(path) = &path
        && let Some(payload) = read_verified(path, version, key)
    {
        let mut reader = BinReader::new(&payload);
        if let Some(value) = decode(&mut reader)
            && reader.is_empty()
        {
            return Ok(value);
        }
    }
    let value = build()?;
    if let Some(path) = path {
        let mut writer = BinWriter::new();
        encode(&value, &mut writer);
        let frame = encode_frame(version, key, &writer.into_bytes());
        write_async(path, frame);
    }
    Ok(value)
}

pub struct BinWriter(Vec<u8>);

impl Default for BinWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl BinWriter {
    pub fn new() -> Self {
        Self(Vec::new())
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }

    pub fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    pub fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    pub fn u32(&mut self, value: u32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn i32(&mut self, value: i32) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn u64(&mut self, value: u64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn i64(&mut self, value: i64) {
        self.0.extend_from_slice(&value.to_le_bytes());
    }

    pub fn f32(&mut self, value: f32) {
        self.u32(value.to_bits());
    }

    pub fn usize(&mut self, value: usize) {
        self.u64(value as u64);
    }

    pub fn fixed(&mut self, bytes: &[u8]) {
        self.0.extend_from_slice(bytes);
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        self.usize(bytes.len());
        self.0.extend_from_slice(bytes);
    }

    pub fn str(&mut self, value: &str) {
        self.bytes(value.as_bytes());
    }

    pub fn opt_str(&mut self, value: Option<&str>) {
        match value {
            Some(text) => {
                self.bool(true);
                self.str(text);
            }
            None => self.bool(false),
        }
    }

    pub fn u32_slice(&mut self, slice: &[u32]) {
        self.usize(slice.len());
        #[cfg(target_endian = "little")]
        {
            let bytes = unsafe {
                std::slice::from_raw_parts(slice.as_ptr().cast::<u8>(), std::mem::size_of_val(slice))
            };
            self.0.extend_from_slice(bytes);
        }
        #[cfg(not(target_endian = "little"))]
        {
            for &value in slice {
                self.u32(value);
            }
        }
    }

    pub fn diagnostic_kind(&mut self, kind: DiagnosticKind) {
        self.u8(match kind {
            DiagnosticKind::ParseFailure => 0,
            DiagnosticKind::Misread => 1,
            DiagnosticKind::Unsettled => 2,
            DiagnosticKind::Unsupported => 3,
            DiagnosticKind::Refused => 4,
            DiagnosticKind::Ambiguous => 5,
            DiagnosticKind::Fallback => 6,
            DiagnosticKind::Logged => 7,
            DiagnosticKind::Warning => 8,
        });
    }

    pub fn items(&mut self, items: &[Item]) {
        self.usize(items.len());
        for item in items {
            match &item.key {
                Some(key) => {
                    self.bool(true);
                    self.bytes(key);
                }
                None => self.bool(false),
            }
            self.bool(item.key_quoted);
            self.u8(match item.operator {
                Operator::Equals => 0,
                Operator::Less => 1,
                Operator::Greater => 2,
            });
            self.u8(match item.kind {
                Kind::Bare => 0,
                Kind::Quoted => 1,
                Kind::Equals => 2,
                Kind::Less => 3,
                Kind::Greater => 4,
                Kind::Open => 5,
                Kind::Close => 6,
                Kind::Other => 7,
                Kind::End => 8,
                Kind::Comment => 9,
                Kind::Code => 10,
            });
            match &item.value {
                Value::Scalar(bytes) => {
                    self.u8(0);
                    self.bytes(bytes);
                }
                Value::Block(children) => {
                    self.u8(1);
                    self.items(children);
                }
                Value::Tagged { tag, items } => {
                    self.u8(2);
                    self.bytes(tag);
                    self.items(items);
                }
            }
        }
    }
}

pub struct BinReader<'a> {
    bytes: &'a [u8],
    offset: usize,
}

impl<'a> BinReader<'a> {
    pub fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, offset: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.offset == self.bytes.len()
    }

    pub fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let end = self.offset.checked_add(count)?;
        let slice = self.bytes.get(self.offset..end)?;
        self.offset = end;
        Some(slice)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.take(1)?[0])
    }

    pub fn bool(&mut self) -> Option<bool> {
        match self.u8()? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn i32(&mut self) -> Option<i32> {
        Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    pub fn i64(&mut self) -> Option<i64> {
        Some(i64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }

    pub fn f32(&mut self) -> Option<f32> {
        Some(f32::from_bits(self.u32()?))
    }

    pub fn usize(&mut self) -> Option<usize> {
        usize::try_from(self.u64()?).ok()
    }

    pub fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.usize()?;
        self.take(len)
    }

    pub fn vec_u8(&mut self) -> Option<Vec<u8>> {
        Some(self.bytes()?.to_vec())
    }

    pub fn string(&mut self) -> Option<String> {
        std::str::from_utf8(self.bytes()?).ok().map(str::to_owned)
    }

    pub fn opt_string(&mut self) -> Option<Option<String>> {
        if self.bool()? {
            Some(Some(self.string()?))
        } else {
            Some(None)
        }
    }

    pub fn vec_u32(&mut self) -> Option<Vec<u32>> {
        let len = self.usize()?;
        let byte_len = len.checked_mul(4)?;
        let raw = self.take(byte_len)?;
        let mut out = vec![0u32; len];
        #[cfg(target_endian = "little")]
        {
            unsafe {
                std::ptr::copy_nonoverlapping(raw.as_ptr(), out.as_mut_ptr().cast::<u8>(), byte_len);
            }
        }
        #[cfg(not(target_endian = "little"))]
        {
            for (slot, chunk) in out.iter_mut().zip(raw.chunks_exact(4)) {
                *slot = u32::from_le_bytes(chunk.try_into().ok()?);
            }
        }
        Some(out)
    }

    pub fn diagnostic_kind(&mut self) -> Option<DiagnosticKind> {
        Some(match self.u8()? {
            0 => DiagnosticKind::ParseFailure,
            1 => DiagnosticKind::Misread,
            2 => DiagnosticKind::Unsettled,
            3 => DiagnosticKind::Unsupported,
            4 => DiagnosticKind::Refused,
            5 => DiagnosticKind::Ambiguous,
            6 => DiagnosticKind::Fallback,
            7 => DiagnosticKind::Logged,
            8 => DiagnosticKind::Warning,
            _ => return None,
        })
    }

    pub fn items(&mut self) -> Option<Vec<Item>> {
        let len = self.usize()?;
        let mut out = Vec::with_capacity(len.min(4096));
        for _ in 0..len {
            let key = if self.bool()? {
                Some(self.vec_u8()?)
            } else {
                None
            };
            let key_quoted = self.bool()?;
            let operator = match self.u8()? {
                0 => Operator::Equals,
                1 => Operator::Less,
                2 => Operator::Greater,
                _ => return None,
            };
            let kind = match self.u8()? {
                0 => Kind::Bare,
                1 => Kind::Quoted,
                2 => Kind::Equals,
                3 => Kind::Less,
                4 => Kind::Greater,
                5 => Kind::Open,
                6 => Kind::Close,
                7 => Kind::Other,
                8 => Kind::End,
                9 => Kind::Comment,
                10 => Kind::Code,
                _ => return None,
            };
            let value = match self.u8()? {
                0 => Value::Scalar(self.vec_u8()?),
                1 => Value::Block(self.items()?),
                2 => Value::Tagged {
                    tag: self.vec_u8()?,
                    items: self.items()?,
                },
                _ => return None,
            };
            out.push(Item {
                key,
                key_quoted,
                operator,
                value,
                kind,
            });
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "bp_crl_cache_{name}_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn roundtrip_and_corruption_rebuilds() {
        let dir = temp_dir("roundtrip");
        let mut hasher = KeyHasher::new();
        hasher.update_str("mod-stack-a");
        let key = hasher.finish();
        let mut builds = 0usize;
        let v1: Vec<u32> = load_or_build(
            Some(&dir),
            "test-v1",
            "entry",
            1,
            key,
            || {
                builds += 1;
                Ok(vec![10, 20, 30])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v1, vec![10, 20, 30]);
        assert_eq!(builds, 1);
        flush_async();

        let v2: Vec<u32> = load_or_build(
            Some(&dir),
            "test-v1",
            "entry",
            1,
            key,
            || {
                builds += 1;
                Ok(vec![99])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v2, vec![10, 20, 30]);
        assert_eq!(builds, 1);

        let path = entry_path(&dir, "test-v1", key, "entry");
        let mut raw = fs::read(&path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        fs::write(&path, raw).unwrap();

        let v3: Vec<u32> = load_or_build(
            Some(&dir),
            "test-v1",
            "entry",
            1,
            key,
            || {
                builds += 1;
                Ok(vec![42, 43])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v3, vec![42, 43]);
        assert_eq!(builds, 2);
        flush_async();

        let v4: Vec<u32> = load_or_build(
            Some(&dir),
            "test-v1",
            "entry",
            2,
            key,
            || {
                builds += 1;
                Ok(vec![7, 8, 9])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v4, vec![7, 8, 9]);
        assert_eq!(builds, 3);
        flush_async();

        let mut mod_hasher = KeyHasher::new();
        mod_hasher.update_str("mod-stack-b");
        let mod_key = mod_hasher.finish();
        assert_ne!(key, mod_key);
        let v5: Vec<u32> = load_or_build(
            Some(&dir),
            "test-v1",
            "entry",
            2,
            mod_key,
            || {
                builds += 1;
                Ok(vec![100])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v5, vec![100]);
        assert_eq!(builds, 4);
        flush_async();
        let _ = fs::remove_dir_all(&dir);
    }
}

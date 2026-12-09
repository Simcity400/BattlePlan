use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

const MAGIC: [u8; 8] = *b"BPMAP\x00\x01\x00";
const HEADER_LEN: usize = 8 + 4 + 32 + 32;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digest(pub [u8; 32]);

impl Digest {
    pub fn hex(&self) -> String {
        let mut out = String::with_capacity(64);
        for byte in self.0 {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }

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

    pub fn update_u64(&mut self, value: u64) {
        self.0.update(&value.to_le_bytes());
    }

    pub fn update_bool(&mut self, value: bool) {
        self.update_u8(u8::from(value));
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

pub fn read_verified(path: &Path, version: u32, key: Digest) -> Option<Vec<u8>> {
    let bytes = fs::read(path).ok()?;
    let payload = verify_frame(&bytes, version, key)?;
    Some(payload.to_vec())
}

pub fn verify_frame(bytes: &[u8], version: u32, key: Digest) -> Option<&[u8]> {
    if bytes.len() < HEADER_LEN {
        return None;
    }
    if bytes[0..8] != MAGIC {
        return None;
    }
    let stored_version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if stored_version != version {
        return None;
    }
    if bytes[12..44] != key.0 {
        return None;
    }
    let payload = &bytes[HEADER_LEN..];
    let expected = &bytes[44..76];
    let actual = blake3::hash(payload);
    if actual.as_bytes() != expected {
        return None;
    }
    Some(payload)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cache path has no parent"));
    };
    fs::create_dir_all(parent)?;
    let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".{}.{}.{}.tmp",
        path.file_name().and_then(|name| name.to_str()).unwrap_or("cache"),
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
        .name("map derived cache writer".into())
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

pub fn load_or_build<T, F, E, D>(
    path: PathBuf,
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
    if let Some(value) = read_verified_with(&path, version, key, |payload| {
        let mut reader = BinReader::new(payload);
        let value = decode(&mut reader)?;
        reader.is_empty().then_some(value)
    }) {
        return Ok(value);
    }
    let value = build()?;
    let mut writer = BinWriter::new();
    encode(&value, &mut writer);
    let frame = encode_frame(version, key, &writer.into_bytes());
    write_async(path, frame);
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

    pub fn with_capacity(capacity: usize) -> Self {
        Self(Vec::with_capacity(capacity))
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

    pub fn u16(&mut self, value: u16) {
        self.0.extend_from_slice(&value.to_le_bytes());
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

    pub fn f64(&mut self, value: f64) {
        self.u64(value.to_bits());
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

    pub fn u16_slice(&mut self, slice: &[u16]) {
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
                self.u16(value);
            }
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

    pub fn f32_slice(&mut self, slice: &[f32]) {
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
                self.f32(value);
            }
        }
    }
}

pub struct BinReader<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> BinReader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    pub fn is_empty(&self) -> bool {
        self.at == self.data.len()
    }

    pub fn remaining(&self) -> usize {
        self.data.len() - self.at
    }

    pub fn take(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(len)?;
        let slice = self.data.get(self.at..end)?;
        self.at = end;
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

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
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

    pub fn f64(&mut self) -> Option<f64> {
        Some(f64::from_bits(self.u64()?))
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

    pub fn vec_u16(&mut self) -> Option<Vec<u16>> {
        let len = self.usize()?;
        let byte_len = len.checked_mul(2)?;
        let raw = self.take(byte_len)?;
        let mut out = Vec::with_capacity(len);
        #[cfg(target_endian = "little")]
        {
            out.resize(len, 0);
            unsafe {
                std::ptr::copy_nonoverlapping(raw.as_ptr(), out.as_mut_ptr().cast::<u8>(), byte_len);
            }
        }
        #[cfg(not(target_endian = "little"))]
        {
            for chunk in raw.chunks_exact(2) {
                out.push(u16::from_le_bytes([chunk[0], chunk[1]]));
            }
        }
        Some(out)
    }

    pub fn vec_u32(&mut self) -> Option<Vec<u32>> {
        let len = self.usize()?;
        let byte_len = len.checked_mul(4)?;
        let raw = self.take(byte_len)?;
        let mut out = Vec::with_capacity(len);
        #[cfg(target_endian = "little")]
        {
            out.resize(len, 0);
            unsafe {
                std::ptr::copy_nonoverlapping(raw.as_ptr(), out.as_mut_ptr().cast::<u8>(), byte_len);
            }
        }
        #[cfg(not(target_endian = "little"))]
        {
            for chunk in raw.chunks_exact(4) {
                out.push(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
            }
        }
        Some(out)
    }

    pub fn vec_f32(&mut self) -> Option<Vec<f32>> {
        let len = self.usize()?;
        let byte_len = len.checked_mul(4)?;
        let raw = self.take(byte_len)?;
        let mut out = Vec::with_capacity(len);
        #[cfg(target_endian = "little")]
        {
            out.resize(len, 0.0);
            unsafe {
                std::ptr::copy_nonoverlapping(raw.as_ptr(), out.as_mut_ptr().cast::<u8>(), byte_len);
            }
        }
        #[cfg(not(target_endian = "little"))]
        {
            for chunk in raw.chunks_exact(4) {
                out.push(f32::from_bits(u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]])));
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "battleplan_disk_cache_{label}_{}_{}",
            std::process::id(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed),
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn key(tag: &str) -> Digest {
        let mut h = KeyHasher::new();
        h.update_str(tag);
        h.finish()
    }

    #[test]
    fn round_trip_invalidation_and_corruption_recovery() {
        let root = temp_dir("round_trip");
        let k1 = key("stack-a");
        let k2 = key("stack-b");
        let path = entry_path(&root, "v1", k1, "sample");

        let mut built = 0;
        let v1: Vec<u32> = load_or_build(
            path.clone(),
            1,
            k1,
            || {
                built += 1;
                Ok(vec![10, 20, 30, 40])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v1, vec![10, 20, 30, 40]);
        assert_eq!(built, 1);
        flush_async();

        let v2: Vec<u32> = load_or_build(
            path.clone(),
            1,
            k1,
            || {
                built += 1;
                Ok(vec![99])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v2, vec![10, 20, 30, 40]);
        assert_eq!(built, 1);

        let v3: Vec<u32> = load_or_build(
            path.clone(),
            2,
            k1,
            || {
                built += 1;
                Ok(vec![5, 6])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v3, vec![5, 6]);
        assert_eq!(built, 2);
        flush_async();

        let v4: Vec<u32> = load_or_build(
            path.clone(),
            2,
            k2,
            || {
                built += 1;
                Ok(vec![7, 8, 9])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v4, vec![7, 8, 9]);
        assert_eq!(built, 3);
        flush_async();

        let mut raw = fs::read(&path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0x55;
        fs::write(&path, &raw).unwrap();
        let v5: Vec<u32> = load_or_build(
            path.clone(),
            2,
            k2,
            || {
                built += 1;
                Ok(vec![11, 12])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v5, vec![11, 12]);
        assert_eq!(built, 4);
        flush_async();

        fs::write(&path, &raw[..10]).unwrap();
        let v6: Vec<u32> = load_or_build(
            path,
            2,
            k2,
            || {
                built += 1;
                Ok(vec![13])
            },
            |v, w| w.u32_slice(v),
            |r| r.vec_u32(),
        )
        .unwrap();
        assert_eq!(v6, vec![13]);
        assert_eq!(built, 5);

        let _ = fs::remove_dir_all(&root);
    }
}

use std::{
    collections::HashSet,
    fs, io,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, LazyLock, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};

use serde::{Serialize, de::DeserializeOwned};

pub(crate) const MAGIC: [u8; 8] = *b"BPCACHE\x01";
pub(crate) const HEADER_LEN: usize = 8 + 4 + 32 + 32;
pub(crate) const CACHE_ROOT: &str = "map-cache";

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
static CLEARED: LazyLock<Mutex<HashSet<PathBuf>>> = LazyLock::new(Mutex::default);
static ENDED: OnceLock<fn(u32) -> bool> = OnceLock::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Digest {
    pub(crate) bytes: [u8; 32],
    pub(crate) of_recording: bool,
}

impl Digest {
    pub fn of(bytes: [u8; 32]) -> Self {
        Self { bytes, of_recording: false }
    }

    pub fn bytes(&self) -> &[u8; 32] {
        &self.bytes
    }
}

pub struct KeyHasher {
    hash: blake3::Hasher,
    of_recording: bool,
}

impl Default for KeyHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyHasher {
    pub fn new() -> Self {
        Self { hash: blake3::Hasher::new(), of_recording: false }
    }

    pub fn update_u8(&mut self, value: u8) {
        self.hash.update(&[value]);
    }

    pub fn update_bool(&mut self, value: bool) {
        self.update_u8(u8::from(value));
    }

    pub fn update_u32(&mut self, value: u32) {
        self.hash.update(&value.to_le_bytes());
    }


    pub fn update_u64(&mut self, value: u64) {
        self.hash.update(&value.to_le_bytes());
    }

    pub fn update_fixed(&mut self, bytes: &[u8]) {
        self.hash.update(bytes);
    }

    pub fn update_bytes(&mut self, bytes: &[u8]) {
        self.update_u64(bytes.len() as u64);
        self.hash.update(bytes);
    }

    pub fn update_str(&mut self, value: &str) {
        self.update_bytes(value.as_bytes());
    }

    pub fn update_recorded(&mut self, layers: &crate::content::ResolvedLayers) {
        let recorded = layers.recorded_cache_digest();
        self.of_recording = recorded != layers.context_digest();
        self.update_fixed(&recorded);
    }

    pub fn finish(self) -> Digest {
        Digest { bytes: *self.hash.finalize().as_bytes(), of_recording: self.of_recording }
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
    header[12..44].copy_from_slice(&key.bytes);
    header[44..].copy_from_slice(blake3::hash(payload).as_bytes());
    header
}

pub fn encode_frame(version: u32, key: Digest, payload: &[u8]) -> Vec<u8> {
    [frame_header(version, key, payload).as_slice(), payload].concat()
}

pub(crate) fn verify_frame(bytes: &[u8], version: u32, key: Digest) -> Option<&[u8]> {
    if bytes.len() < HEADER_LEN || bytes[0..8] != MAGIC {
        return None;
    }
    let stored_version = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if stored_version != version || bytes[12..44] != key.bytes {
        return None;
    }
    let payload = &bytes[HEADER_LEN..];
    if blake3::hash(payload).as_bytes() != &bytes[44..HEADER_LEN] {
        return None;
    }
    Some(payload)
}

pub(crate) const WITNESSED_MAGIC: [u8; 8] = *b"BPCACHE\x02";

#[derive(Clone, Debug, Default, Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Witnesses {
    pub(crate) reads: Vec<Witness>,
    #[serde(skip)]
    pub(crate) standing: Standing,
}

impl Witnesses {
    pub fn under_the_lock_of(mut self, saved: &crate::saved::SavedIn) -> Self {
        self.standing.in_use = saved.in_use();
        self
    }

    pub fn split_by_lower_path(self) -> std::collections::HashMap<Vec<u8>, Self> {
        let mut by_path: std::collections::HashMap<Vec<u8>, Vec<Witness>> =
            std::collections::HashMap::with_capacity(self.reads.len());
        for w in self.reads {
            let key = w.path.to_ascii_lowercase();
            by_path.entry(key).or_default().push(w);
        }
        by_path
            .into_iter()
            .map(|(path, reads)| (path, Self { reads, standing: self.standing.clone() }))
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
    let payload = payload.to_vec();
    write_witnessed_lazy(path, version, key, witnesses.clone(), move || Some(payload));
}

pub fn write_witnessed_lazy(
    path: PathBuf,
    version: u32,
    key: Digest,
    witnesses: Witnesses,
    encode: impl FnOnce() -> Option<Vec<u8>> + Send + 'static,
) {
    save(path, witnesses.standing.clone(), move || Some((Vec::new(), encode_witnessed_frame(version, key, &witnesses, &encode()?)?)));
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
    write_atomic_with(path, None, |file| file.write_all(&frame_header(version, key, payload)).and_then(|()| file.write_all(payload)))
}

pub(crate) fn read_verified_with<T>(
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
    header[12..44].copy_from_slice(&key.bytes);
    header[44..].copy_from_slice(hasher.finalize().as_bytes());
    source.seek(io::SeekFrom::Start(0))?;
    write_atomic_with(path, None, |file| {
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
        || header[12..44] != key.bytes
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

pub fn clear_after_ended_programs(ended: fn(u32) -> bool) {
    let _ = ENDED.set(ended);
}

pub(crate) fn clear_left_behind(folder: &Path) {
    let Some(ended) = ENDED.get() else { return };
    if !CLEARED.lock().unwrap_or_else(|e| e.into_inner()).insert(folder.to_owned()) {
        return;
    }
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.file_name().to_str().and_then(written_by).is_some_and(ended) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_with(path, None, |file| file.write_all(bytes))
}

fn temporary_name(program: u32, number: u64) -> String {
    format!(".tmp.{program}.{number}")
}

pub(crate) fn written_by(name: &str) -> Option<u32> {
    let (program, number) = name.strip_prefix(".tmp.")?.split_once('.')?;
    let (program, number) = (program.parse().ok()?, number.parse().ok()?);
    (name == temporary_name(program, number)).then_some(program)
}

pub(crate) fn create_temporary(folder: &Path) -> io::Result<(PathBuf, fs::File)> {
    loop {
        let path = folder.join(temporary_name(std::process::id(), TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)));
        match fs::File::options().read(true).write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

fn write_atomic_with(path: &Path, load: Option<(&Staged, Option<crate::saved::InUse>)>, fill: impl FnOnce(&mut fs::File) -> io::Result<()>) -> io::Result<()> {
    let Some(parent) = path.parent() else {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "cache path has no parent"));
    };
    fs::create_dir_all(parent)?;
    clear_left_behind(parent);
    let (tmp, mut file) = create_temporary(parent)?;
    let written = fill(&mut file);
    drop(file);
    if let Err(error) = written {
        let _ = fs::remove_file(&tmp);
        return Err(error);
    }
    match load {
        Some((load, in_use)) => load.place(tmp, path, in_use),
        None => publish(&tmp, path),
    }
}

fn publish(tmp: &Path, path: &Path) -> io::Result<()> {
    fs::rename(tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(tmp);
    })
}

#[derive(Clone, Debug, Default)]
pub struct Standing {
    pub(crate) changes: Vec<Arc<OnceLock<String>>>,
    pub(crate) stale: Arc<AtomicBool>,
    pub(crate) load: Option<Arc<Staged>>,
    pub(crate) in_use: Option<crate::saved::InUse>,
}

impl Standing {
    fn is_over(&self) -> bool {
        self.stale.load(Ordering::Acquire) || self.changes.iter().any(|change| change.get().is_some())
    }
}

#[derive(Debug, Default)]
pub(crate) struct Staged {
    kept: AtomicBool,
    stage: Mutex<Stage>,
}

#[derive(Debug)]
struct Waiting {
    tmp: PathBuf,
    path: PathBuf,
    _in_use: Option<crate::saved::InUse>,
}

#[derive(Debug)]
enum Stage {
    Loading(Vec<Waiting>),
    Stood,
    Refused,
}

impl Default for Stage {
    fn default() -> Self {
        Self::Loading(Vec::new())
    }
}

impl Staged {
    fn stage(&self) -> std::sync::MutexGuard<'_, Stage> {
        self.stage.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn is_refused(&self) -> bool {
        matches!(*self.stage(), Stage::Refused)
    }

    fn place(&self, tmp: PathBuf, path: &Path, in_use: Option<crate::saved::InUse>) -> io::Result<()> {
        match &mut *self.stage() {
            Stage::Loading(held) => {
                held.push(Waiting { tmp, path: path.to_owned(), _in_use: in_use });
                Ok(())
            }
            Stage::Stood => publish(&tmp, path),
            Stage::Refused => fs::remove_file(&tmp),
        }
    }

    fn end(&self, stage: Stage) -> Vec<Waiting> {
        match std::mem::replace(&mut *self.stage(), stage) {
            Stage::Loading(held) => held,
            Stage::Stood | Stage::Refused => Vec::new(),
        }
    }

    pub(crate) fn keep(self: &Arc<Self>) {
        self.kept.store(true, Ordering::Release);
        let staged = Arc::clone(self);
        run_on_writer(move || {
            for waiting in staged.end(Stage::Stood) {
                let _ = publish(&waiting.tmp, &waiting.path);
            }
        });
    }

    pub(crate) fn close(&self) {
        if self.kept.load(Ordering::Acquire) {
            return;
        }
        let refused = self.end(Stage::Refused);
        if !refused.is_empty() {
            run_on_writer(move || {
                for waiting in refused {
                    let _ = fs::remove_file(waiting.tmp);
                }
            });
        }
    }
}

enum WriteJob {
    Save { path: PathBuf, load: Option<Arc<Staged>>, in_use: Option<crate::saved::InUse>, framed: Box<dyn FnOnce() -> Option<Framed> + Send> },
    Run(Box<dyn FnOnce() + Send>),
    Flush(mpsc::SyncSender<()>),
}

type Framed = (Vec<u8>, Vec<u8>);

pub(crate) fn run_on_writer(work: impl FnOnce() + Send + 'static) {
    send_write_job(WriteJob::Run(Box::new(work)));
}

fn writer_slot() -> &'static Mutex<Option<mpsc::Sender<WriteJob>>> {
    static SLOT: OnceLock<Mutex<Option<mpsc::Sender<WriteJob>>>> = OnceLock::new();
    SLOT.get_or_init(|| Mutex::new(None))
}

fn handle_write_job(job: WriteJob) {
    match job {
        WriteJob::Save { path, load, in_use, framed } => {
            if !load.as_ref().is_some_and(|load| load.is_refused())
                && let Some((header, payload)) = framed()
            {
                let _ = write_atomic_with(&path, load.as_deref().map(|load| (load, in_use.clone())), |file| file.write_all(&header).and_then(|()| file.write_all(&payload)));
            }
        }
        WriteJob::Run(work) => work(),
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
    save(path, Standing::default(), move || Some((Vec::new(), bytes)));
}

pub fn save_lazy(path: PathBuf, version: u32, key: Digest, standing: Standing, encode: impl FnOnce() -> Option<Vec<u8>> + Send + 'static) {
    save(path, standing, move || encode().map(|payload| (frame_header(version, key, &payload).to_vec(), payload)));
}

fn save(path: PathBuf, standing: Standing, framed: impl FnOnce() -> Option<Framed> + Send + 'static) {
    if !standing.is_over() && !standing.load.as_ref().is_some_and(|load| load.is_refused()) && !crate::stop::requested() {
        send_write_job(WriteJob::Save { path, load: standing.load, in_use: standing.in_use, framed: Box::new(framed) });
    }
}

fn all_written() -> Option<mpsc::Receiver<()>> {
    let slot = writer_slot().lock().unwrap_or_else(|e| e.into_inner());
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    slot.as_ref()?.send(WriteJob::Flush(done_tx)).ok()?;
    Some(done_rx)
}

pub fn flush_async() {
    if let Some(written) = all_written() {
        let _ = written.recv();
    }
}

pub fn flush_async_within(limit: std::time::Duration) {
    if let Some(written) = all_written() {
        let _ = written.recv_timeout(limit);
    }
}

pub fn load_or_build_bytes<T>(
    path: Option<PathBuf>,
    standing: &Standing,
    version: u32,
    key: Digest,
    build: impl FnOnce() -> io::Result<T>,
    encode: impl FnOnce(&T) -> Vec<u8>,
    decode: impl FnOnce(&[u8]) -> Option<T>,
) -> io::Result<T> {
    if let Some(path) = &path
        && let Some(value) = read_verified_with(path, version, key, decode)
    {
        return Ok(value);
    }
    let value = build()?;
    if let Some(path) = path {
        let payload = encode(&value);
        save_lazy(path, version, key, standing.clone(), move || Some(payload));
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
    path: Option<PathBuf>,
    standing: &Standing,
    version: u32,
    key: Digest,
    build: impl FnOnce() -> io::Result<T>,
) -> io::Result<T>
where
    T: Serialize + DeserializeOwned,
{
    if let Some(path) = &path
        && let Some(value) = read_verified_with(path, version, key, decode_serde)
    {
        return Ok(value);
    }
    let value = build()?;
    if let Some(path) = path
        && let Ok(payload) = encode_serde(&value)
    {
        save_lazy(path, version, key, standing.clone(), move || Some(payload));
    }
    Ok(value)
}

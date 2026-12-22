use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::{File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

thread_local! { static COLLECT: RefCell<Option<Arc<Witnesses>>> = const { RefCell::new(None) }; }
thread_local! { static CURRENT: RefCell<Option<Arc<super::graph::Graph>>> = const { RefCell::new(None) }; }

pub(super) fn current() -> Option<Arc<super::graph::Graph>> {
    CURRENT.with(|current| current.borrow().clone())
}

static DOUBTED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static CHANGES_MET: AtomicU64 = AtomicU64::new(0);

pub(super) fn doubt(path: PathBuf) {
    DOUBTED.lock().unwrap_or_else(|error| error.into_inner()).insert(path);
    CHANGES_MET.fetch_add(1, Ordering::AcqRel);
}

pub(super) fn doubted() -> BTreeSet<PathBuf> {
    DOUBTED.lock().unwrap_or_else(|error| error.into_inner()).clone()
}

pub(crate) fn changes_met() -> u64 {
    CHANGES_MET.load(Ordering::Acquire)
}

pub(super) type Snapshot = Arc<SettingsSnapshot>;

pub(super) struct SettingsSnapshot {
    stamp: Stamp,
    bytes: Mutex<Option<super::Bytes>>,
}

pub struct Generation {
    previous: Option<Arc<super::graph::Graph>>,
    loading: Option<Loading>,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

pub struct Loading {
    graph: Arc<super::graph::Graph>,
    packs: Vec<Arc<super::facts::Pack>>,
    open: std::sync::atomic::AtomicBool,
}

impl Loading {
    pub(super) fn new(graph: Arc<super::graph::Graph>) -> Self {
        Self::with_packs(graph, Vec::new())
    }

    pub(super) fn with_packs(
        graph: Arc<super::graph::Graph>,
        packs: Vec<Arc<super::facts::Pack>>,
    ) -> Self {
        graph.acquire();
        Self {
            graph,
            packs,
            open: std::sync::atomic::AtomicBool::new(true),
        }
    }

    pub fn finish(&self) -> bool {
        if self.open.swap(false, std::sync::atomic::Ordering::AcqRel) {
            self.graph.release();
            for pack in &self.packs {
                pack.release_loading();
            }
            true
        } else {
            false
        }
    }

    pub fn counts(&self) -> super::graph::Counts {
        self.graph.snapshot()
    }

    pub fn release_sources(&self) {
        self.graph.release_sources();
    }

    pub fn release_parsers(&self, parsers: &[&str]) {
        self.graph.release_parsers(parsers);
    }

    pub fn enter_generation(&self) -> Generation {
        Generation::attach(Arc::clone(&self.graph))
    }
}

impl Drop for Loading {
    fn drop(&mut self) {
        self.finish();
    }
}

impl Generation {
    pub fn enter() -> Self {
        Self::resume(Some(Arc::new(super::graph::Graph::fresh())))
    }

    pub fn inherit() -> Self {
        Self::resume(Some(
            current().unwrap_or_else(|| Arc::new(super::graph::Graph::fresh())),
        ))
    }

    pub fn loading() -> Option<Loading> {
        current().map(Loading::new)
    }

    pub fn release_source(bytes: &super::Bytes) {
        if let (Some(graph), Some(request)) = (bytes.owner::<super::graph::Graph>(), bytes.origin()) {
            graph.release_source(request);
        }
    }

    pub(super) fn attach(graph: Arc<super::graph::Graph>) -> Self {
        let load = graph.load.clone().or_else(|| graph.current_load());
        Self::resume(Some(match load {
            Some(load) if graph.load.is_none() => Arc::new(graph.shared(Some(load))),
            _ => graph,
        }))
    }

    pub fn derive<T: Clone + Send + Sync + 'static>(
        bytes: &super::Bytes,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        build: impl FnOnce() -> io::Result<T>,
    ) -> io::Result<T> {
        use sha2::{Digest as _, Sha256};
        let graph = bytes
            .owner::<super::graph::Graph>()
            .or_else(current)
            .unwrap_or_else(|| Arc::new(super::graph::Graph::fresh()));
        let mut hash = Sha256::new();
        hash.update(bytes.origin().unwrap_or_default());
        hash.update(bytes.digest());
        let key = super::graph::Key {
            context: hash.finalize().into(),
            parser,
            schema,
            parameters: parameters.to_vec(),
        };
        let (product, _) = graph.product(key, None, |node| {
            let (value, diagnostics) = super::diagnostics::capture(|| {
                if let Some(source) = bytes.origin() {
                    graph.depends_on(node, source)?;
                }
                build()
            });
            (value, Vec::new(), diagnostics)
        })?;
        product.diagnostics.credit();
        product.value::<T>().map(|value| value.as_ref().clone())
    }

    pub fn parse_file<T: Send + Sync + 'static>(
        path: &Path,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        build: impl FnOnce(&[u8]) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        use sha2::{Digest as _, Sha256};
        let graph = current().unwrap_or_else(|| Arc::new(super::graph::Graph::fresh()));
        let source = metadata_in(&graph, path)?;
        let bytes = source.value::<super::Bytes>()?;
        let mut hash = Sha256::new();
        hash.update(bytes.digest());
        hash.update(path.to_string_lossy().as_bytes());
        let key = super::graph::Key {
            context: hash.finalize().into(),
            parser,
            schema,
            parameters: parameters.to_vec(),
        };
        let (product, _) = graph.product(key, None, |node| {
            let (value, diagnostics) = super::diagnostics::capture(|| {
                graph.depends(node, &source)?;
                build(&bytes)
            });
            (value, Vec::new(), diagnostics)
        })?;
        product.diagnostics.credit();
        product.value()
    }

    pub fn parse_snapshot<T: Send + Sync + 'static>(
        path: &Path,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        read: impl FnOnce(&Path) -> io::Result<Vec<u8>>,
        build: impl FnOnce(&[u8]) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        use sha2::{Digest as _, Sha256};
        let Some(graph) = current() else {
            let bytes = read(path)?;
            super::io_counts::external(path, &bytes);
            return build(&bytes).map(Arc::new);
        };
        let canonical = path.canonicalize()?;
        let path = canonical.as_path();
        let stamp = Stamp::path(path)?
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.display().to_string()))?;
        let snapshot = {
            let mut snapshots = graph
                .snapshots
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            let snapshot = snapshots.entry(path.to_owned()).or_insert_with(|| {
                Arc::new(SettingsSnapshot {
                    stamp: stamp.clone(),
                    bytes: Mutex::new(None),
                })
            });
            if snapshot.stamp != stamp {
                *snapshot = Arc::new(SettingsSnapshot {
                    stamp,
                    bytes: Mutex::new(None),
                });
            }
            Arc::clone(snapshot)
        };
        let bytes = {
            let mut cached = snapshot
                .bytes
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            if cached.is_none() {
                let bytes = super::Bytes::from(read(path)?);
                if Stamp::path(path)?.as_ref() != Some(&snapshot.stamp) {
                    return Err(changed(path));
                }
                super::io_counts::external_digest(path, bytes.digest(), bytes.len() as u64);
                *cached = Some(bytes);
            }
            cached.as_ref().expect("successful snapshot read").clone()
        };
        let mut hash = Sha256::new();
        hash.update(b"user-settings-snapshot/v1");
        hash.update(bytes.digest());
        hash.update(path.to_string_lossy().as_bytes());
        let key = super::graph::Key {
            context: hash.finalize().into(),
            parser,
            schema,
            parameters: parameters.to_vec(),
        };
        let (product, _) = graph.product(key, None, |_| {
            let (value, diagnostics) = super::diagnostics::capture(|| build(&bytes));
            (value, Vec::new(), diagnostics)
        })?;
        product.diagnostics.credit();
        product.value()
    }

    fn resume(generation: Option<Arc<super::graph::Graph>>) -> Self {
        let loading = generation
            .as_ref()
            .map(|graph| Loading::new(Arc::clone(graph)));
        Self {
            previous: CURRENT.with(|current| current.replace(generation)),
            loading,
            _thread: std::marker::PhantomData,
        }
    }
}

impl Drop for Generation {
    fn drop(&mut self) {
        CURRENT.with(|current| current.replace(self.previous.take()));
        drop(self.loading.take());
    }
}

pub(crate) struct Captured(Option<Arc<super::graph::Graph>>);

impl Captured {
    pub(crate) fn enter(&self) -> Generation {
        Generation::resume(self.0.clone())
    }
}

pub(crate) fn capture_for_parallel() -> Captured {
    Captured(current())
}

pub fn carry<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let generation = current();
    let pending = generation
        .as_ref()
        .map(|graph| Loading::new(Arc::clone(graph)));
    move || {
        let _scope = Generation::resume(generation);
        drop(pending);
        work()
    }
}

pub(super) fn metadata(path: &Path) -> io::Result<super::Bytes> {
    let graph = current().unwrap_or_else(|| Arc::new(super::graph::Graph::fresh()));
    metadata_in(&graph, path)
        .and_then(|product| product.value::<super::Bytes>())
        .map(|bytes| bytes.as_ref().clone())
}

pub(super) fn source(
    graph: &super::graph::Graph,
    opened: super::OpenedFile,
    watched: bool,
    parent: &Arc<super::graph::Node>,
) -> io::Result<super::Bytes> {
    let super::OpenedFile { mut file, real } = opened;
    if !watched && let Some(parent) = real.parent() {
        graph.watch_root(parent, true);
    }
    source_bytes(graph, b"physical-content-source/v1", &real, Some(parent), || {
        let before = graph.witnesses.record_file_stamp(&real, &file)?;
        let mut bytes = Vec::with_capacity(usize::try_from(before.length).unwrap_or_default());
        std::io::Read::read_to_end(&mut file, &mut bytes)?;
        if Stamp::file(&file)? != before {
            return Err(changed(&real));
        }
        Ok(bytes)
    })
    .and_then(|product| product.value::<super::Bytes>())
    .map(|bytes| bytes.as_ref().clone())
}

fn metadata_in(graph: &super::graph::Graph, path: &Path) -> io::Result<Arc<super::graph::Product>> {
    let path = match path.canonicalize() {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            path.parent().ok_or(error)?.canonicalize()?.join(
                path.file_name()
                    .ok_or_else(|| super::invalid("content source has no filename"))?,
            )
        }
        Err(error) => return Err(error),
    };
    if let Some(parent) = path.parent() {
        graph.watch_root(parent, true);
    }
    source_bytes(graph, b"standalone-content-source/v1", &path, None, || {
        graph.witnesses.directory(&path)?;
        let mut file = File::open(&path)?;
        graph.witnesses.file(&path, &file)?;
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut bytes)?;
        graph.witnesses.file(&path, &file)?;
        Ok(bytes)
    })
}

fn source_bytes(
    graph: &super::graph::Graph,
    kind: &[u8],
    path: &Path,
    parent: Option<&Arc<super::graph::Node>>,
    read: impl FnOnce() -> io::Result<Vec<u8>>,
) -> io::Result<Arc<super::graph::Product>> {
    use sha2::{Digest as _, Sha256};
    let name = path.to_string_lossy();
    let key = super::graph::Key {
        context: Sha256::digest(kind).into(),
        parser: "source bytes",
        schema: 1,
        parameters: name.as_bytes().to_vec(),
    };
    let (product, _) = graph.product(key, parent, |_| {
        let (result, diagnostics) = super::diagnostics::capture(|| {
            let bytes = read().inspect_err(|error| {
                if error.kind() != io::ErrorKind::NotFound {
                    graph.mark_unreadable();
                }
            });
            let bytes = super::Bytes::from(bytes?);
            super::io_counts::external_digest(path, bytes.digest(), bytes.len() as u64);
            io::Result::Ok(bytes)
        });
        let reads = result
            .as_ref()
            .map(|bytes| {
                vec![super::ContentRead {
                    path: name.as_bytes().to_vec(),
                    purpose: String::new(),
                    layer: None,
                    outcome: super::ReadOutcome::Bytes {
                        length: bytes.len() as u64,
                        digest: bytes.digest(),
                    },
                }]
            })
            .unwrap_or_default();
        (result, reads, diagnostics)
    })?;
    Ok(product)
}

pub(super) fn digest_file(path: &Path) -> io::Result<([u8; 32], Stamp)> {
    let graph = current();
    if let Some(graph) = &graph {
        graph.witnesses.directory(path)?;
    }
    let mut file = File::open(path)?;
    let stamp = Stamp::file(&file)?;
    let (hash, size) = super::digest_reader(&mut file)?;
    if size != stamp.length || Stamp::file(&file)? != stamp {
        return Err(super::invalid(format!("content file changed while hashing: {}", path.display())));
    }
    if let Some(graph) = &graph {
        graph.witnesses.file(path, &file)?;
    }
    super::io_counts::external_digest(path, hash, size);
    Ok((hash, stamp))
}

pub(super) fn document(path: &Path) -> io::Result<super::Document> {
    Generation::parse_file(path, "descriptor grammar", 1, &[], |bytes| {
        super::parser::parse(bytes)
            .map_err(|error| super::invalid(format!("{}: {error}", path.display())))
    })
    .map(|document| document.as_ref().clone())
}

pub(super) struct Collect(
    Option<Arc<Witnesses>>,
    std::marker::PhantomData<std::rc::Rc<()>>,
);

impl Collect {
    pub(super) fn enter(witnesses: Arc<Witnesses>) -> Self {
        Self(
            COLLECT.with(|current| current.replace(Some(witnesses))),
            std::marker::PhantomData,
        )
    }
}

impl Drop for Collect {
    fn drop(&mut self) {
        COLLECT.with(|current| current.replace(self.0.take()));
    }
}

pub(super) fn listing<T>(path: &Path, read: impl FnOnce() -> io::Result<(Stamp, T)>) -> io::Result<T> {
    let collected = COLLECT.with(|current| current.borrow().clone());
    let graph = if collected.is_none() { current() } else { None };
    if let Some(graph) = &graph {
        graph.changes.watch_listing(path);
    }
    let read = read();
    let stamp = match &read {
        Ok((stamp, _)) => Some(stamp.clone()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return read.map(|(_, names)| names),
    };
    if let Some(witnesses) = collected.as_deref().or(graph.as_ref().map(|graph| &*graph.witnesses)) {
        witnesses.0.lock().unwrap_or_else(|error| error.into_inner()).entry(path.to_owned()).or_insert(stamp);
    }
    read.map(|(_, names)| names)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Stamp {
    directory: bool,
    length: u64,
    one_name: bool,
    identity: Vec<u64>,
    files: Option<[u8; 32]>,
}

#[cfg(windows)]
pub(super) fn dated(raw: u64) -> Option<(u64, u32)> {
    let ticks = raw.checked_sub(116_444_736_000_000_000)?;
    Some((ticks / 10_000_000, (ticks % 10_000_000) as u32 * 100))
}

#[cfg(not(windows))]
pub(super) fn dated(raw: u64) -> Option<(u64, u32)> {
    let nanos = u64::try_from(raw as i64).ok()?;
    Some((nanos / 1_000_000_000, (nanos % 1_000_000_000) as u32))
}

impl Stamp {
    #[cfg(windows)]
    pub(super) fn file(file: &File) -> io::Result<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_BASIC_INFO, FileBasicInfo,
            GetFileInformationByHandle, GetFileInformationByHandleEx,
        };
        // SAFETY: both structures are plain integers, for which all zeroes is a valid value.
        let (mut basic, mut information): (FILE_BASIC_INFO, BY_HANDLE_FILE_INFORMATION) = unsafe { (std::mem::zeroed(), std::mem::zeroed()) };
        let handle = file.as_raw_handle();
        // SAFETY: the handle is borrowed from an open file, and each call fills one live local structure of the size it is told.
        if unsafe { GetFileInformationByHandle(handle, &raw mut information) } == 0
            || unsafe {
                GetFileInformationByHandleEx(
                    handle,
                    FileBasicInfo,
                    (&raw mut basic).cast(),
                    size_of::<FILE_BASIC_INFO>() as u32,
                )
            } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            directory: information.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
            length: u64::from(information.nFileSizeHigh) << 32 | u64::from(information.nFileSizeLow),
            one_name: information.nNumberOfLinks == 1,
            identity: vec![
                u64::from(information.dwVolumeSerialNumber),
                u64::from(information.nFileIndexHigh) << 32 | u64::from(information.nFileIndexLow),
                basic.LastWriteTime as u64,
                basic.ChangeTime as u64,
            ],
            files: None,
        })
    }

    #[cfg(not(windows))]
    pub(super) fn file(file: &File) -> io::Result<Self> {
        Self::of(&file.metadata()?)
    }

    #[cfg(not(windows))]
    pub(super) fn of(metadata: &std::fs::Metadata) -> io::Result<Self> {
        #[cfg(unix)]
        let identity = {
            use std::os::unix::fs::MetadataExt;
            let nanos = |seconds: i64, part: i64| seconds.wrapping_mul(1_000_000_000).wrapping_add(part) as u64;
            vec![
                metadata.dev(),
                metadata.ino(),
                nanos(metadata.mtime(), metadata.mtime_nsec()),
                nanos(metadata.ctime(), metadata.ctime_nsec()),
            ]
        };
        #[cfg(not(unix))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "content generation cannot verify file identities on this platform",
        ));
        #[cfg(unix)]
        Ok(Self {
            directory: metadata.is_dir(),
            length: metadata.len(),
            one_name: !metadata.is_dir() && std::os::unix::fs::MetadataExt::nlink(metadata) == 1,
            identity,
            files: None,
        })
    }

    pub(super) fn is_directory(&self) -> bool {
        self.directory
    }

    pub(super) fn existing(path: &Path) -> io::Result<Self> {
        Self::path(path)?.ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, path.display().to_string()))
    }

    pub(super) fn has_one_name(&self) -> bool {
        self.one_name
    }

    pub(super) fn length(&self) -> u64 {
        self.length
    }

    pub(super) fn words(&self) -> [u64; 5] {
        let [volume, identity, modified, changed] = self.own();
        [self.length, volume, identity, modified, changed]
    }

    pub(super) fn own(&self) -> [u64; 4] {
        self.identity[..4].try_into().expect("a stamp names its volume, identity and two dates")
    }

    pub(super) fn with_files(mut self, files: [u8; 32]) -> Self {
        self.files = Some(files);
        self
    }

    #[cfg(windows)]
    pub(super) fn listing_vouches(&self) -> bool {
        self.identity.len() == 4
    }

    pub(super) fn folder(folder: &File, path: &Path) -> io::Result<Self> {
        #[cfg_attr(not(windows), expect(unused_mut, reason = "only Windows volumes may lack folder change times"))]
        let mut stamp = Self::file(folder)?;
        #[cfg(windows)]
        if stamp.directory {
            let moves = directory_change_time(folder, stamp.identity[0]);
            #[cfg(feature = "test-support")]
            let moves = moves && !on_an_unknown_drive(path);
            if !moves {
                stamp.identity.extend(
                    directory_digest(path)?
                        .chunks_exact(8)
                        .map(|word| u64::from_le_bytes(word.try_into().expect("digest word"))),
                );
            }
        }
        #[cfg(not(windows))]
        let _ = path;
        Ok(stamp)
    }

    pub(super) fn path(path: &Path) -> io::Result<Option<Self>> {
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
            };
            options
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .access_mode(FILE_READ_ATTRIBUTES);
        }
        match options.open(path) {
            Ok(file) => Self::folder(&file, path).map(Some),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

#[cfg(feature = "test-support")]
static UNKNOWN_DRIVES: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

#[cfg(feature = "test-support")]
pub fn take_for_an_unknown_drive(folder: &Path) -> io::Result<()> {
    UNKNOWN_DRIVES.lock().unwrap_or_else(|error| error.into_inner()).push(folder.canonicalize()?);
    Ok(())
}

#[cfg(all(windows, feature = "test-support"))]
fn on_an_unknown_drive(path: &Path) -> bool {
    UNKNOWN_DRIVES.lock().unwrap_or_else(|error| error.into_inner()).iter().any(|drive| path.starts_with(drive))
}

#[cfg(windows)]
fn directory_change_time(file: &File, volume: u64) -> bool {
    static VOLUMES: Mutex<BTreeMap<u64, bool>> = Mutex::new(BTreeMap::new());
    *VOLUMES
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .entry(volume)
        .or_insert_with(|| dates_folder_changes(file))
}

#[cfg(windows)]
fn dates_folder_changes(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_REMOTE_PROTOCOL_INFO, FileRemoteProtocolInfo, GetFileInformationByHandleEx, GetVolumeInformationByHandleW,
    };
    let mut remote = FILE_REMOTE_PROTOCOL_INFO::default();
    // SAFETY: the handle is borrowed from an open file, and the call fills one live local structure of the size it is told.
    let shared = unsafe {
        GetFileInformationByHandleEx(file.as_raw_handle(), FileRemoteProtocolInfo, (&raw mut remote).cast(), size_of::<FILE_REMOTE_PROTOCOL_INFO>() as u32)
    };
    if shared != 0 {
        return false;
    }
    let mut name = [0_u16; 32];
    if unsafe {
        GetVolumeInformationByHandleW(
            file.as_raw_handle(),
            std::ptr::null_mut(),
            0,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            name.as_mut_ptr(),
            name.len() as u32,
        )
    } == 0
    {
        return false;
    }
    let length = name
        .iter()
        .position(|&character| character == 0)
        .unwrap_or(name.len());
    let name = String::from_utf16_lossy(&name[..length]);
    name.eq_ignore_ascii_case("NTFS") || name.eq_ignore_ascii_case("ReFS")
}

#[cfg(windows)]
fn directory_digest(path: &Path) -> io::Result<[u8; 32]> {
    use sha2::{Digest as _, Sha256};
    let mut names = std::fs::read_dir(path)?
        .map(|entry| {
            let entry = entry?;
            let kind = entry.file_type()?;
            Ok((
                entry.file_name(),
                [
                    u8::from(kind.is_dir()),
                    u8::from(kind.is_file()),
                    u8::from(kind.is_symlink()),
                ],
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    names.sort_unstable();
    let mut digest = Sha256::new();
    for (name, kind) in names {
        let name = name.as_encoded_bytes();
        digest.update((name.len() as u64).to_le_bytes());
        digest.update(name);
        digest.update(kind);
    }
    Ok(digest.finalize().into())
}

#[derive(Debug, PartialEq, Eq)]
struct RootProbe {
    canonical: Result<PathBuf, io::ErrorKind>,
    identity: Result<Option<([u64; 2], bool)>, io::ErrorKind>,
}

impl RootProbe {
    fn read(path: &Path) -> Self {
        Self {
            canonical: path.canonicalize().map_err(|error| error.kind()),
            identity: Stamp::path(path)
                .map(|stamp| stamp.map(|stamp| ([stamp.identity[0], stamp.identity[1]], stamp.directory)))
                .map_err(|error| error.kind()),
        }
    }
}

#[derive(Debug, Default)]
pub(super) struct Witnesses(
    Mutex<BTreeMap<PathBuf, Option<Stamp>>>,
    Mutex<BTreeMap<PathBuf, RootProbe>>,
);

impl Witnesses {
    pub(super) fn root(&self, path: &Path) -> Option<PathBuf> {
        let probe = RootProbe::read(path);
        let canonical = probe.canonical.as_ref().ok().cloned();
        self.1.lock().unwrap_or_else(|error| error.into_inner())
            .entry(path.to_owned()).or_insert(probe);
        canonical
    }

    pub(super) fn inherit_listing(&self, root: &Path, prefix: &[u8], inventory: &Self) {
        let mut prefix_end = prefix.len();
        while prefix_end > 0 && prefix[prefix_end - 1] == b'/' {
            prefix_end -= 1;
        }
        let prefix_lower: Vec<u8> = prefix[..prefix_end]
            .iter()
            .map(|&b| if b == b'\\' { b'/' } else { b.to_ascii_lowercase() })
            .collect();
        let root_bytes = root.as_os_str().as_encoded_bytes();
        let mut root_end = root_bytes.len();
        while root_end > 0 && matches!(root_bytes[root_end - 1], b'/' | b'\\') {
            root_end -= 1;
        }
        let root_trimmed = &root_bytes[..root_end];
        let source = inventory
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let mut selected = Vec::new();
        let mut ancestor = None;
        for (path, stamp) in source.iter() {
            let bytes = path.as_os_str().as_encoded_bytes();
            let Some(tail) = bytes.strip_prefix(root_trimmed) else {
                continue;
            };
            let rel = if tail.is_empty() {
                tail
            } else if matches!(tail[0], b'/' | b'\\') {
                &tail[1..]
            } else {
                continue;
            };
            let norm_byte = |b: u8| if b == b'\\' { b'/' } else { b.to_ascii_lowercase() };
            let starts_with_prefix = rel.len() >= prefix_lower.len()
                && rel[..prefix_lower.len()]
                    .iter()
                    .zip(&prefix_lower)
                    .all(|(&a, &b)| norm_byte(a) == b);
            if starts_with_prefix {
                selected.push((path.clone(), stamp.clone()));
            } else if rel.is_empty()
                || (rel.len() < prefix_lower.len()
                    && prefix_lower[rel.len()] == b'/'
                    && rel
                        .iter()
                        .zip(&prefix_lower)
                        .all(|(&a, &b)| norm_byte(a) == b))
            {
                if ancestor.is_none_or(|(length, _, _)| rel.len() > length) {
                    ancestor = Some((rel.len(), path, stamp));
                }
            }
        }
        if selected.is_empty()
            && let Some((_, path, stamp)) = ancestor
        {
            selected.push((path.clone(), stamp.clone()));
        }
        drop(source);
        let mut own = self.0.lock().unwrap_or_else(|error| error.into_inner());
        for (path, stamp) in selected {
            own.entry(path).or_insert(stamp);
        }
    }

    pub(super) fn adopt(&self, path: &Path, inventory: &Self, now: impl FnOnce() -> io::Result<Option<Stamp>>) -> io::Result<()> {
        if self
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(path)
        {
            return Ok(());
        }
        let known = inventory.0.lock().unwrap_or_else(|error| error.into_inner()).get(path).cloned();
        let expected = match known {
            Some(stamp) => stamp,
            None => {
                let current = now()?;
                let same_folder = |stamp: &&Option<Stamp>| {
                    current.as_ref().zip(stamp.as_ref()).is_some_and(|(current, stamp)| {
                        current.identity[1] != 0 && current.identity[..2] == stamp.identity[..2]
                    })
                };
                let inventory = inventory.0.lock().unwrap_or_else(|error| error.into_inner());
                inventory.values().find(same_folder).cloned().unwrap_or(current)
            }
        };
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(path.to_owned())
            .or_insert(expected);
        Ok(())
    }

    pub(super) fn directory(&self, path: &Path) -> io::Result<()> {
        if self
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .contains_key(path)
        {
            return Ok(());
        }
        let stamp = Stamp::path(path)?;
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(path.to_owned())
            .or_insert(stamp);
        Ok(())
    }

    pub(super) fn record_file(&self, path: &Path, file: &File) -> io::Result<()> {
        self.record_file_stamp(path, file).map(|_| ())
    }

    fn record_file_stamp(&self, path: &Path, file: &File) -> io::Result<Stamp> {
        let stamp = Stamp::file(file)?;
        self.0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(path.to_path_buf())
            .or_insert_with(|| Some(stamp.clone()));
        Ok(stamp)
    }

    pub(super) fn file(&self, path: &Path, file: &File) -> io::Result<()> {
        let stamp = Some(Stamp::file(file)?);
        let mut witnesses = self.0.lock().unwrap_or_else(|error| error.into_inner());
        match witnesses.get(path) {
            Some(previous) if *previous != stamp => Err(changed(path)),
            Some(_) => Ok(()),
            None => {
                witnesses.insert(path.to_path_buf(), stamp);
                Ok(())
            }
        }
    }

    pub(super) fn validate(&self) -> io::Result<()> {
        let roots = self.1.lock().unwrap_or_else(|error| error.into_inner());
        for (path, expected) in roots.iter() {
            if RootProbe::read(path) != *expected {
                return Err(changed(path));
            }
        }
        drop(roots);
        let witnesses = self
            .0
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        for (path, expected) in &witnesses {
            let listed = expected.as_ref().is_some_and(|stamp| stamp.files.is_some());
            let now = if listed { super::folder::stamped(path)? } else { Stamp::path(path)? };
            if now.as_ref() != expected.as_ref() {
                return Err(changed(path));
            }
        }
        Ok(())
    }

}

pub(super) fn changed(path: &Path) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!(
            "content generation changed since resolution: {}",
            path.display()
        ),
    )
}

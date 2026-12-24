
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Instant, UNIX_EPOCH},
};

use replay_identity::{COVERAGE_POLICY_VERSION, Dlc, Identity, Mod, Verification};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use content_reader_parser::parser::{self, Document};
pub use crate::script_files::ScriptPath;

pub mod executable;
pub mod facts;
mod cached;
mod changes;
mod folder;
pub mod graph;
pub use content_reader_image::Bytes;
pub(crate) mod generation;
#[cfg(feature = "test-support")]
pub use generation::take_for_an_unknown_drive;
pub use generation::Generation;
pub use generation::{Loading, carry as carry_generation};
pub mod io_counts;
mod listed;
mod physfs_zip;
pub mod reach;
pub mod visual;

const COVERAGE_ROOTS: [&str; 13] = [
    "map",
    "common",
    "history",
    "events",
    "localisation",
    "interface",
    "gfx/flags",
    "gfx/interface",
    "gfx/texticons",
    "gfx/leaders",
    "gfx/fonts",
    "gfx/fx",
    "gfx/posteffect_volumes.txt",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CoveragePolicy(u32);

impl Default for CoveragePolicy {
    fn default() -> Self {
        Self(COVERAGE_POLICY_VERSION)
    }
}

impl CoveragePolicy {
    fn recorded(version: u32) -> io::Result<Self> {
        match version {
            COVERAGE_POLICY_VERSION => Ok(Self(version)),
            _ => Err(invalid(format!(
                "unsupported recorded content coverage policy {version} (supported {COVERAGE_POLICY_VERSION})"
            ))),
        }
    }

    fn covered_path(self, path: &[u8]) -> bool {
        let lower = path.to_ascii_lowercase();
        self.covered_path_lower(&lower)
    }

    fn covered_path_lower(self, lower: &[u8]) -> bool {
        (is_descriptor(lower) || COVERAGE_ROOTS.iter().any(|root| below(lower, root.as_bytes())))
            && !lower.split(|byte| *byte == b'/').any(|part| {
                matches!(
                    part,
                    b"music"
                        | b"sound"
                        | b"video"
                        | b"videos"
                        | b"loadingscreens"
                        | b"loading_screens"
                        | b"launcher"
                        | b"crash_reporter"
                        | b"logs"
                )
            })
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

#[derive(Clone, Debug)]
pub struct GatherOptions {
    pub game_dir: PathBuf,
    pub user_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub dlc_order: Option<Vec<String>>,
}

#[derive(Clone, Debug)]
pub struct ResolveOptions {
    pub game_dir: PathBuf,
    pub user_dir: PathBuf,
    pub cache_dir: PathBuf,
}

static INSTALL_DIRS: std::sync::RwLock<(PathBuf, PathBuf)> =
    std::sync::RwLock::new((PathBuf::new(), PathBuf::new()));
static INSTALL_DIRS_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static HASH_CACHE_DIR: std::sync::RwLock<PathBuf> = std::sync::RwLock::new(PathBuf::new());

thread_local! {
    static SCOPED_INSTALL_DIRS: std::cell::RefCell<Option<(PathBuf, PathBuf)>> =
        const { std::cell::RefCell::new(None) };
}

pub fn set_install_dirs(game_dir: PathBuf, user_dir: PathBuf) {
    let mut guard = INSTALL_DIRS.write().unwrap_or_else(|error| error.into_inner());
    let next = (game_dir, user_dir);
    if *guard != next {
        *guard = next;
        INSTALL_DIRS_EPOCH.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn replace_install_dirs(held: &(PathBuf, PathBuf), next: (PathBuf, PathBuf)) {
    let mut guard = INSTALL_DIRS.write().unwrap_or_else(|error| error.into_inner());
    if *guard == *held && *guard != next {
        *guard = next;
        INSTALL_DIRS_EPOCH.fetch_add(1, Ordering::AcqRel);
    }
}

pub fn set_hash_cache_dir(cache_dir: PathBuf) {
    let mut guard = HASH_CACHE_DIR.write().unwrap_or_else(|error| error.into_inner());
    *guard = cache_dir;
}

pub fn hash_cache_dir() -> PathBuf {
    HASH_CACHE_DIR
        .read()
        .unwrap_or_else(|error| error.into_inner())
        .clone()
}

pub fn install_dirs_epoch() -> u64 {
    INSTALL_DIRS_EPOCH.load(Ordering::Acquire)
}

pub fn scoped_install_dirs() -> Option<(PathBuf, PathBuf)> {
    SCOPED_INSTALL_DIRS.with(|slot| slot.borrow().clone())
}

fn scoped_to<T>(dirs: (PathBuf, PathBuf), body: impl FnOnce() -> T) -> T {
    struct Reset(Option<(PathBuf, PathBuf)>);
    impl Drop for Reset {
        fn drop(&mut self) {
            let previous = self.0.take();
            SCOPED_INSTALL_DIRS.with(|slot| *slot.borrow_mut() = previous);
        }
    }
    let previous = SCOPED_INSTALL_DIRS.with(|slot| slot.borrow_mut().replace(dirs));
    let _reset = Reset(previous);
    body()
}

pub fn with_install_dirs<T>(game_dir: PathBuf, user_dir: PathBuf, body: impl FnOnce() -> T) -> T {
    scoped_to(or_from_environment(game_dir, user_dir), body)
}

pub fn without_install_dirs<T>(body: impl FnOnce() -> T) -> T {
    scoped_to(Default::default(), body)
}

pub fn install_dirs() -> (PathBuf, PathBuf) {
    scoped_install_dirs().unwrap_or_else(|| {
        let (game, user) = INSTALL_DIRS.read().unwrap_or_else(|error| error.into_inner()).clone();
        or_from_environment(game, user)
    })
}

fn or_from_environment(game: PathBuf, user: PathBuf) -> (PathBuf, PathBuf) {
    let or = |folder: PathBuf, variable: &str| if folder.as_os_str().is_empty() { std::env::var_os(variable).map(PathBuf::from).unwrap_or_default() } else { folder };
    (or(game, "BATTLEPLAN_GAME_DIR"), or(user, "BATTLEPLAN_USER_DIR"))
}

fn effective_playback_options(
    facts: &Result<Arc<facts::Pack>, String>,
    options: &ResolveOptions,
) -> ResolveOptions {
    let install_backed = facts.as_ref().is_ok_and(|pack| pack.is_install_backed());
    if !install_backed
        || (!options.game_dir.as_os_str().is_empty()
            && !options.user_dir.as_os_str().is_empty()
            && !options.cache_dir.as_os_str().is_empty())
    {
        return options.clone();
    }
    let (default_game, default_user) = install_dirs();
    let default_cache = hash_cache_dir();
    ResolveOptions {
        game_dir: if options.game_dir.as_os_str().is_empty() {
            default_game
        } else {
            options.game_dir.clone()
        },
        user_dir: if options.user_dir.as_os_str().is_empty() {
            default_user
        } else {
            options.user_dir.clone()
        },
        cache_dir: if options.cache_dir.as_os_str().is_empty() {
            default_cache
        } else {
            options.cache_dir.clone()
        },
    }
}

#[derive(Clone, Debug)]
pub struct ResolvedContent {
    pub layers: ResolvedLayers,
    pub stats: HashStats,
    pub changed: Vec<ChangedLayer>,
    pub notes: Vec<String>,
}

impl ResolvedContent {
    pub fn exact(self) -> io::Result<Self> {
        match self.changed.first() {
            Some(changed) => Err(changed.refusal()),
            None => Ok(self),
        }
    }

    pub fn as_recorded(&self) -> Result<(), String> {
        if let Some(changed) = self.changed.first() {
            return Err(changed.to_string());
        }
        let installed = |layer: &&ResolvedLayer| layer.facts.as_ref().is_some_and(|facts| facts.pack.is_install_backed());
        if !self.layers.layers.iter().any(|layer| installed(&layer)) {
            return Ok(());
        }
        let unproven = |layer: &ResolvedLayer| {
            let why = layer.unproven.as_deref()?;
            Some(format!("{} cannot be compared with the recording's: {why}", layer.display_name().unwrap_or(&layer.id)))
        };
        match self.layers.layers.iter().filter(installed).find_map(unproven) {
            Some(why) => Err(why),
            None if self.layers.base_uncompared => Err("The installed game was not compared with the recording's".to_owned()),
            None => Ok(()),
        }
    }

    pub fn append_changed_to(&self, warnings: &mut Vec<String>) {
        warnings.retain(|line| {
            !line.ends_with(CHANGED_LAYER) && !self.notes.iter().any(|note| note == line)
        });
        warnings.extend(self.changed.iter().map(ToString::to_string));
        warnings.extend(self.notes.iter().cloned());
    }
}

const CHANGED_LAYER: &str = "changed since the recording (content hash mismatch)";

pub(crate) const WINDOWS_EXECUTABLE: &str = "hoi4.exe";
pub(crate) const NATIVE_EXECUTABLE: &str = "hoi4";
pub(crate) const NATIVE_EXECUTABLE_UNPROVEN: &str = "Game hoi4: this installation is the native build, whose executable cannot be compared with the recorded Windows one; its executable facts come from the recording";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameExecutable {
    Windows(PathBuf),
    Native(PathBuf),
}

impl GameExecutable {
    pub fn find(game_dir: &Path) -> Option<Self> {
        let windows = game_dir.join(WINDOWS_EXECUTABLE);
        if windows.is_file() {
            return Some(Self::Windows(windows));
        }
        let native = game_dir.join(NATIVE_EXECUTABLE);
        (!cfg!(windows) && native.is_file()).then_some(Self::Native(native))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChangedLayer {
    pub kind: &'static str,
    pub id: String,
    pub recorded: [u8; 32],
    pub installed: [u8; 32],
}

impl ChangedLayer {
    pub fn refusal(&self) -> io::Error {
        invalid(format!(
            "{} {}: content hash mismatch (expected {}, found {})",
            self.kind,
            self.id,
            hex(self.recorded),
            hex(self.installed)
        ))
    }
}

impl std::fmt::Display for ChangedLayer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} {} {CHANGED_LAYER}", self.kind, self.id)
    }
}

fn hex(hash: [u8; 32]) -> String {
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[derive(Clone, Debug, Default)]
pub struct HashStats {
    pub files: u64,
    pub bytes: u64,
    pub files_read: u64,
    pub bytes_read: u64,
    pub cache_hits: u64,
    pub elapsed_ms: u128,
    pub cache_unsaved: Option<String>,
}

#[derive(Clone, Debug)]
pub enum LayerSource {
    Folder(PathBuf),
    Archive(PathBuf),
}

pub type LayerPath = Vec<u8>;
type InventoryPath = Arc<[u8]>;

pub mod diagnostics;

#[derive(Clone, Debug)]
pub struct UncoveredReads {
    policy: u32,
    paths: std::sync::Arc<std::sync::Mutex<Option<BTreeSet<LayerPath>>>>,
    overlays: OverlayReads,
}

type OverlayReads = std::sync::Arc<std::sync::Mutex<OverlayDiagnostics>>;

#[derive(Debug, Default)]
struct OverlayDiagnostics {
    reads: BTreeMap<String, BTreeSet<LayerPath>>,
    refusals: BTreeSet<String>,
    refused: BTreeSet<String>,
}

const PRESENTATION_ROOTS: [&str; 7] = [
    "gfx",
    "interface",
    "localisation",
    "map/terrain",
    "map/world_normal.dds",
    "map/world_normal.tga",
    "map/world_normal.bmp",
];
const DEFINES_ROOT: &str = "common/defines";

fn overlay_sees(defines_visible: bool, lower: &[u8]) -> bool {
    PRESENTATION_ROOTS
        .iter()
        .any(|root| below(lower, root.as_bytes()))
        || (defines_visible && below(lower, DEFINES_ROOT.as_bytes()))
}

fn aircraft_catalogue_path(path: &[u8]) -> bool {
    below(path, b"common/units/equipment") || below(path, b"common/country_tags")
}

const OVERLAY_READS: &str = "Artwork from visual mods";

pub fn is_overlay_refusal_line(line: &str) -> bool {
    line.strip_prefix(OVERLAY_READS).is_some_and(|rest| rest.starts_with(" not shown: "))
}

pub fn overlay_refusal_line(refusals: &BTreeSet<String>) -> Option<String> {
    (!refusals.is_empty()).then(|| {
        format!(
            "{OVERLAY_READS} not shown: {} file(s) could not be loaded, so the recorded artwork is drawn: {}.",
            refusals.len(),
            refusals.iter().cloned().collect::<Vec<_>>().join("; ")
        )
    })
}

thread_local! {
    static OVERLAY_OBSERVERS: std::cell::RefCell<Vec<BTreeSet<String>>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static OVERLAY_ISOLATED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static STRICT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[must_use]
pub(crate) struct StrictGuard(bool, std::marker::PhantomData<std::rc::Rc<()>>);

impl Drop for StrictGuard {
    fn drop(&mut self) {
        STRICT.with(|strict| strict.set(self.0));
    }
}

pub(crate) fn enter_strict(value: bool) -> StrictGuard {
    StrictGuard(
        STRICT.with(|strict| strict.replace(value)),
        std::marker::PhantomData,
    )
}

pub fn strict<T>(run: impl FnOnce() -> T) -> T {
    let _exit = enter_strict(true);
    run()
}

pub fn is_strict() -> bool {
    STRICT.with(std::cell::Cell::get)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ArtworkMode {
    #[default]
    Ordinary,
    Strict,
}

pub fn artwork_mode() -> ArtworkMode {
    if is_strict() {
        ArtworkMode::Strict
    } else {
        ArtworkMode::Ordinary
    }
}

#[derive(Default)]
pub struct ByMode<T> {
    ordinary: T,
    strict: T,
}

impl<T> ByMode<T> {
    pub fn current(&self) -> &T {
        match artwork_mode() {
            ArtworkMode::Ordinary => &self.ordinary,
            ArtworkMode::Strict => &self.strict,
        }
    }

    pub fn ordinary(&self) -> &T {
        &self.ordinary
    }
}

pub fn observe_overlay_refusals<T>(run: impl FnOnce() -> T) -> (T, BTreeSet<String>) {
    struct Exit<'a>(&'a mut BTreeSet<String>);
    impl Drop for Exit<'_> {
        fn drop(&mut self) {
            if let Some(seen) = OVERLAY_OBSERVERS.with(|observers| observers.borrow_mut().pop()) {
                *self.0 = seen;
            }
        }
    }
    OVERLAY_OBSERVERS.with(|observers| observers.borrow_mut().push(BTreeSet::new()));
    let mut seen = BTreeSet::new();
    let value = {
        let _exit = Exit(&mut seen);
        run()
    };
    (value, seen)
}

pub fn observe_overlay_refusals_isolated<T>(run: impl FnOnce() -> T) -> (T, BTreeSet<String>) {
    struct Exit(usize);
    impl Drop for Exit {
        fn drop(&mut self) {
            OVERLAY_ISOLATED.with(|isolated| isolated.set(self.0));
        }
    }
    let depth = OVERLAY_OBSERVERS.with(|observers| observers.borrow().len());
    let _exit = Exit(OVERLAY_ISOLATED.with(|isolated| isolated.replace(depth)));
    observe_overlay_refusals(run)
}

pub fn credit_overlay_refusals(refusals: &BTreeSet<String>) {
    if refusals.is_empty() {
        return;
    }
    diagnostics::Diagnostics::credit_fallbacks(refusals);
}

fn credit_overlay_observers(refusals: &BTreeSet<String>) {
    let from = OVERLAY_ISOLATED.with(std::cell::Cell::get);
    OVERLAY_OBSERVERS.with(|observers| {
        for seen in observers.borrow_mut().iter_mut().skip(from) {
            seen.extend(refusals.iter().cloned());
        }
    });
}

impl UncoveredReads {
    pub fn warning(&self) -> Option<String> {
        let paths = self.paths.lock().unwrap_or_else(|error| error.into_inner());
        let paths = paths.as_ref().filter(|paths| !paths.is_empty())?;
        Some(format!(
            "Content: {} file(s) read outside the recorded content coverage policy {}; these bytes are not hash-verified: {}.",
            paths.len(),
            self.policy,
            paths
                .iter()
                .map(|path| display(path))
                .collect::<Vec<_>>()
                .join(", ")
        ))
    }

    pub(crate) fn overlay_warning(&self) -> Option<String> {
        let diagnostics = self
            .overlays
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let total: usize = diagnostics.reads.values().map(BTreeSet::len).sum();
        (total > 0).then(|| {
            format!(
                "{OVERLAY_READS}: {total} file(s) shown from mods that are not part of the recording, not its recorded artwork: {}.",
                diagnostics
                    .reads
                    .iter()
                    .map(|(name, paths)| format!("{name} ({})", paths.len()))
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
    }

    pub fn refused(&self) -> BTreeSet<String> {
        self.overlays
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .refused
            .clone()
    }

    pub fn overlay_refusals(&self) -> Option<String> {
        overlay_refusal_line(
            &self
                .overlays
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .refusals,
        )
    }

    pub fn append_to(&self, warnings: &mut Vec<String>) {
        warnings.retain(|line| {
            let uncovered = line.starts_with("Content: ")
                && line.contains("file(s) read outside the recorded content coverage policy");
            !uncovered && !line.starts_with(OVERLAY_READS)
        });
        warnings.extend(self.warning());
        warnings.extend(self.overlay_warning());
        warnings.extend(self.overlay_refusals());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayerRole {
    Vanilla,
    Builtin,
    UserDirectory,
    Dlc,
    Mod,
    AboveMods,
    Visual,
}

impl LayerRole {
    fn byte(self) -> u8 {
        match self {
            Self::Vanilla => 0,
            Self::Builtin => 1,
            Self::UserDirectory => 2,
            Self::Dlc => 3,
            Self::Mod => 4,
            Self::AboveMods => 5,
            Self::Visual => 6,
        }
    }

    fn from_byte(byte: u8) -> io::Result<Self> {
        Ok(match byte {
            0 => Self::Vanilla,
            1 => Self::Builtin,
            3 => Self::Dlc,
            4 => Self::Mod,
            5 => Self::AboveMods,
            _ => return Err(invalid("unknown recorded layer role")),
        })
    }
}

#[derive(Clone, Debug)]
struct Facts {
    pack: Arc<facts::Pack>,
    layer: usize,
}

impl Facts {
    fn layer(&self) -> &facts::PackLayer {
        &self.pack.layers[self.layer]
    }
}

fn cmp_ascii_lower(orig: &[u8], lower: &[u8]) -> std::cmp::Ordering {
    for (&a, &b) in orig.iter().zip(lower.iter()) {
        let ord = a.to_ascii_lowercase().cmp(&b);
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    orig.len().cmp(&lower.len())
}

#[derive(Clone, Debug, Default)]
struct PathList {
    bytes: Box<[u8]>,
    ends: Box<[u32]>,
}

impl PathList {
    fn from_set(paths: BTreeSet<InventoryPath>) -> Self {
        let total: usize = paths.iter().map(|p| p.len()).sum();
        let mut bytes = Vec::with_capacity(total);
        let mut ends = Vec::with_capacity(paths.len());
        for path in paths {
            bytes.extend_from_slice(&path);
            ends.push(u32::try_from(bytes.len()).expect("path list fits in u32"));
        }
        Self { bytes: bytes.into_boxed_slice(), ends: ends.into_boxed_slice() }
    }

    fn from_sorted_paths(paths: Vec<InventoryPath>) -> Self {
        let total: usize = paths.iter().map(|p| p.len()).sum();
        let mut bytes = Vec::with_capacity(total);
        let mut ends = Vec::with_capacity(paths.len());
        for path in paths {
            bytes.extend_from_slice(&path);
            ends.push(u32::try_from(bytes.len()).expect("path list fits in u32"));
        }
        Self { bytes: bytes.into_boxed_slice(), ends: ends.into_boxed_slice() }
    }

    fn entry(&self, index: usize) -> &[u8] {
        let start = index.checked_sub(1).map_or(0, |i| self.ends[i] as usize);
        let end = self.ends[index] as usize;
        &self.bytes[start..end]
    }

    fn iter(&self) -> impl Iterator<Item = &[u8]> {
        (0..self.ends.len()).map(|i| self.entry(i))
    }

    fn position(&self, path: &[u8]) -> Option<usize> {
        let (mut from, mut to) = (0, self.ends.len());
        while from < to {
            let middle = from.midpoint(to);
            match self.entry(middle).cmp(path) {
                std::cmp::Ordering::Less => from = middle + 1,
                std::cmp::Ordering::Equal => return Some(middle),
                std::cmp::Ordering::Greater => to = middle,
            }
        }
        None
    }

    fn retain(&mut self, mut keep: impl FnMut(&[u8]) -> bool) {
        let mut bytes = Vec::new();
        let mut ends = Vec::new();
        for i in 0..self.ends.len() {
            let path = self.entry(i);
            if keep(path) {
                bytes.extend_from_slice(path);
                ends.push(u32::try_from(bytes.len()).expect("path list fits in u32"));
            }
        }
        self.bytes = bytes.into_boxed_slice();
        self.ends = ends.into_boxed_slice();
    }
}

#[derive(Clone, Debug, Default)]
struct FolderMap {
    bytes: Box<[u8]>,
    ends: Box<[u32]>,
}

impl FolderMap {
    fn from_sorted_pairs(pairs: Vec<(InventoryPath, InventoryPath)>) -> Self {
        let total: usize = pairs.iter().map(|(_, p)| p.len()).sum();
        let mut bytes = Vec::with_capacity(total);
        let mut ends = Vec::with_capacity(pairs.len());
        for (_, path) in pairs {
            bytes.extend_from_slice(&path);
            ends.push(u32::try_from(bytes.len()).expect("folder map fits in u32"));
        }
        Self { bytes: bytes.into_boxed_slice(), ends: ends.into_boxed_slice() }
    }

    fn entry(&self, index: usize) -> &[u8] {
        let start = index.checked_sub(1).map_or(0, |i| self.ends[i] as usize);
        let end = self.ends[index] as usize;
        &self.bytes[start..end]
    }

    fn get(&self, lower: &[u8]) -> Option<&[u8]> {
        let (mut lo, mut hi) = (0, self.ends.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            match cmp_ascii_lower(self.entry(mid), lower) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(self.entry(mid)),
            }
        }
        None
    }

    fn values(&self) -> impl Iterator<Item = &[u8]> {
        (0..self.ends.len()).map(|i| self.entry(i))
    }

    fn values_with_prefix<'a>(&'a self, lower_prefix: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + 'a {
        let (mut lo, mut hi) = (0, self.ends.len());
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if cmp_ascii_lower(self.entry(mid), lower_prefix) == std::cmp::Ordering::Less {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        (lo..self.ends.len())
            .map(|i| self.entry(i))
            .take_while(move |path| {
                path.len() >= lower_prefix.len()
                    && path[..lower_prefix.len()].eq_ignore_ascii_case(lower_prefix)
            })
    }

    fn retain(&mut self, mut keep: impl FnMut(&[u8]) -> bool) {
        let mut bytes = Vec::new();
        let mut ends = Vec::new();
        for i in 0..self.ends.len() {
            let path = self.entry(i);
            if keep(path) {
                bytes.extend_from_slice(path);
                ends.push(u32::try_from(bytes.len()).expect("folder map fits in u32"));
            }
        }
        self.bytes = bytes.into_boxed_slice();
        self.ends = ends.into_boxed_slice();
    }
}

fn path_hash(path: &[u8]) -> u64 {
    const FACTOR: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut hash = path.len() as u64;
    for word in path.chunks(8) {
        let mut bytes = [0; 8];
        bytes[..word.len()].copy_from_slice(word);
        hash = (hash.rotate_left(5) ^ u64::from_le_bytes(bytes)).wrapping_mul(FACTOR);
    }
    hash = (hash ^ hash >> 32).wrapping_mul(FACTOR);
    hash ^ hash >> 29
}

#[derive(Clone, Debug, Default)]
struct EffectiveList {
    bytes: Box<[u8]>,
    ends: Box<[u32]>,
    layers: Box<[u32]>,
}

impl EffectiveList {
    fn from_map(effective: HashMap<LayerPath, EffectiveFile>) -> Self {
        let mut entries: Vec<(LayerPath, EffectiveFile)> = effective.into_iter().collect();
        entries.sort_unstable_by(|(a, _), (b, _)| a.cmp(b));
        let total: usize = entries.iter().map(|(_, f)| f.path.len()).sum();
        let mut bytes = Vec::with_capacity(total);
        let mut ends = Vec::with_capacity(entries.len());
        let mut layers = Vec::with_capacity(entries.len());
        for (_, file) in entries {
            bytes.extend_from_slice(&file.path);
            ends.push(u32::try_from(bytes.len()).expect("effective list fits in u32"));
            layers.push(u32::try_from(file.layer).expect("layer index fits in u32"));
        }
        Self { bytes: bytes.into_boxed_slice(), ends: ends.into_boxed_slice(), layers: layers.into_boxed_slice() }
    }

    fn entry(&self, index: usize) -> &[u8] {
        let start = index.checked_sub(1).map_or(0, |i| self.ends[i] as usize);
        let end = self.ends[index] as usize;
        &self.bytes[start..end]
    }

    fn paths(&self) -> impl Iterator<Item = &[u8]> {
        (0..self.ends.len()).map(|i| self.entry(i))
    }

    fn values(&self) -> impl Iterator<Item = (&[u8], usize)> {
        (0..self.ends.len()).map(|i| (self.entry(i), self.layers[i] as usize))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FoldersSeen(u64);

#[derive(Debug)]
struct Released {
    paths: PathList,
    marks: Box<[Option<u64>]>,
}

#[derive(Clone, Debug)]
pub struct ResolvedLayer {
    content_digest: [u8; 32],
    inventory_witnesses: Arc<generation::Witnesses>,
    inventory_paths: Option<Arc<PathList>>,
    released: Option<Arc<Released>>,
    change: Arc<std::sync::OnceLock<String>>,
    coverage: CoveragePolicy,
    pub role: LayerRole,
    facts: Option<Facts>,
    pub id: String,
    pub source: LayerSource,
    pub descriptor: Option<PathBuf>,
    pub replace_paths: Vec<LayerPath>,
    files: std::sync::Arc<BTreeMap<InventoryPath, Member>>,
    lookup: std::sync::Arc<LookupIndex>,
    hashes: std::sync::Arc<BTreeMap<LayerPath, [u8; 32]>>,
    archive_stamp: Option<generation::Stamp>,
    #[cfg(windows)]
    place: Option<Arc<Place>>,
    descriptor_hash: Option<DescriptorHash>,
    overlay: Option<Overlay>,
    pub display_name: Option<String>,
    pub art_unmounted: Option<String>,
    unproven: Option<Arc<str>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtFileSource {
    Mounted { layer: usize, path: LayerPath },
    Unmounted { layer: usize, reason: String },
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtFileRead {
    Mounted {
        layer: usize,
        path: LayerPath,
        bytes: Bytes,
    },
    Unmounted {
        layer: usize,
        reason: String,
    },
    Missing,
}

#[derive(Clone, Copy, Debug)]
struct DescriptorHash {
    bytes: [u8; 32],
    portable: Option<[u8; 32]>,
}

#[derive(Clone, Debug)]
struct Overlay {
    name: String,
    verified: bool,
}

#[derive(Clone, Debug)]
struct Member {
    archive_entry: Option<physfs_zip::Entry>,
    size: u64,
    modified: u64,
    own: Option<[u64; 4]>,
}

impl Member {
    fn words(&self) -> Option<[u64; 5]> {
        self.own.map(|[volume, identity, modified, changed]| [self.size, volume, identity, modified, changed])
    }

    fn mark(&self) -> Option<u64> {
        self.words().map(mark)
    }
}

fn mark(words: [u64; 5]) -> u64 {
    let mut hash = blake3::Hasher::new();
    for word in words {
        hash.update(&word.to_le_bytes());
    }
    u64::from_le_bytes(hash.finalize().as_bytes()[..8].try_into().expect("eight bytes"))
}

#[derive(Clone, Debug, Default)]
struct LookupIndex {
    folders: FolderMap,
    folder_aliases: Arc<std::sync::Mutex<BTreeMap<LayerPath, LayerPath>>>,
    #[cfg(windows)]
    short_names: BTreeMap<(String, String), String>,
    archive: Option<physfs_zip::Index>,
}

fn display(path: &[u8]) -> String {
    match std::str::from_utf8(path) {
        Ok(text) => text.to_owned(),
        Err(_) => format!(
            "\u{1}{}",
            path.iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReadPayload {
    pub length: u64,
    pub digest: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadOutcome {
    Bytes {
        length: u64,
        digest: [u8; 32],
    },
    Probe(bool),
    Error {
        kind: String,
        message: String,
        payload: Option<ReadPayload>,
    },
}

#[derive(Clone, Debug)]
pub struct ContentRead {
    pub path: LayerPath,
    pub purpose: String,
    pub layer: Option<usize>,
    pub outcome: ReadOutcome,
}

#[derive(Clone)]
struct ReadTrace {
    callback: std::sync::Arc<dyn Fn(ContentRead) + Send + Sync>,
    purpose: String,
    product: Option<Arc<graph::Node>>,
    credited: Arc<std::sync::Mutex<BTreeSet<(graph::Digest, graph::Digest)>>>,
}

#[derive(Debug)]
enum ReadSuccess<T> {
    Untraced(T),
    Traced { value: T, payload: ReadPayload },
}
impl<T> ReadSuccess<T> {
    fn into_value(self) -> T {
        match self {
            Self::Untraced(value) | Self::Traced { value, .. } => value,
        }
    }

    fn map<U>(self, map: impl FnOnce(T) -> U) -> ReadSuccess<U> {
        match self {
            Self::Untraced(value) => ReadSuccess::Untraced(map(value)),
            Self::Traced { value, payload } => ReadSuccess::Traced {
                value: map(value),
                payload,
            },
        }
    }

    fn verified(self, result: io::Result<()>) -> ObservedResult<Self> {
        match result {
            Ok(()) => Ok(self),
            Err(error) => Err(ReadFailure {
                error,
                payload: match self {
                    Self::Untraced(_) => None,
                    Self::Traced { payload, .. } => Some(payload),
                },
            }),
        }
    }
}

#[derive(Debug)]
struct ReadFailure {
    error: io::Error,
    payload: Option<ReadPayload>,
}
type ObservedResult<T> = Result<T, ReadFailure>;
impl From<io::Error> for ReadFailure {
    fn from(error: io::Error) -> Self {
        Self {
            error,
            payload: None,
        }
    }
}
impl ReadFailure {
    fn outcome(&self) -> ReadOutcome {
        ReadOutcome::Error {
            kind: format!("{:?}", self.error.kind()),
            message: self.error.to_string(),
            payload: self.payload.clone(),
        }
    }

    fn context(mut self, context: impl FnOnce(io::Error) -> io::Error) -> Self {
        self.error = context(self.error);
        self
    }
}

#[derive(Default)]
struct ReadEvidence {
    length: u64,
    digest: Sha256,
}
impl ReadEvidence {
    fn update(&mut self, bytes: &[u8]) {
        self.length += bytes.len() as u64;
        self.digest.update(bytes);
    }

    fn finish(self) -> ReadPayload {
        ReadPayload {
            length: self.length,
            digest: self.digest.finalize().into(),
        }
    }
}

struct EvidenceReader<'a, R> {
    reader: &'a mut R,
    evidence: &'a mut ReadEvidence,
}
impl<R: Read> Read for EvidenceReader<'_, R> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let count = self.reader.read(bytes)?;
        self.evidence.update(&bytes[..count]);
        Ok(count)
    }
}

#[derive(Default)]
struct ReadObservation {
    enabled: bool,
    layer: Option<usize>,
}
impl ReadObservation {
    fn at(&mut self, layer: usize) {
        self.layer = Some(layer);
    }

    fn bytes<T>(&self, value: T, bytes: &[u8]) -> ReadSuccess<T> {
        if self.enabled {
            self.hashed(value, bytes.len() as u64, payload_digest(bytes))
        } else {
            ReadSuccess::Untraced(value)
        }
    }

    fn hashed<T>(&self, value: T, length: u64, digest: [u8; 32]) -> ReadSuccess<T> {
        if self.enabled {
            ReadSuccess::Traced {
                value,
                payload: ReadPayload { length, digest },
            }
        } else {
            ReadSuccess::Untraced(value)
        }
    }
}

fn payload_digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}
impl std::fmt::Debug for ReadTrace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReadTrace")
    }
}
impl ReadTrace {
    fn new(
        callback: std::sync::Arc<dyn Fn(ContentRead) + Send + Sync>,
        purpose: String,
        product: Option<Arc<graph::Node>>,
    ) -> Self {
        Self {
            callback,
            purpose,
            product,
            credited: Arc::default(),
        }
    }

    fn credit_once(&self, product: &graph::Product) -> bool {
        self.credited
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(product.identity())
    }

    fn for_layers(&self, layers: Vec<usize>) -> Self {
        let callback = self.callback.clone();
        Self {
            callback: std::sync::Arc::new(move |mut read: ContentRead| {
                read.layer = read.layer.and_then(|index| layers.get(index).copied());
                callback(read)
            }),
            purpose: self.purpose.clone(),
            product: self.product.clone(),
            credited: Arc::clone(&self.credited),
        }
    }
}

pub struct LoadGuard {
    load: Arc<listed::Load>,
    _generation: Generation,
}

impl Drop for LoadGuard {
    fn drop(&mut self) {
        self.load.close();
    }
}

#[derive(Clone, Debug, Default)]
pub struct ResolvedLayers {
    context: [u8; 32],
    base_uncompared: bool,
    recorded_projection: Arc<std::sync::OnceLock<Result<Arc<ResolvedLayers>, Arc<io::Error>>>>,
    generation: Arc<graph::Graph>,
    read_trace: Option<ReadTrace>,
    coverage: CoveragePolicy,
    pub layers: Vec<ResolvedLayer>,
    above_mods: usize,
    presentation: Option<std::sync::Arc<ResolvedLayers>>,
    presentation_defines: Option<std::sync::Arc<ResolvedLayers>>,
    defines_visible: bool,
    aircraft_catalogue_scope: bool,
    overlay_reads: OverlayReads,
    effective: Arc<EffectiveList>,
    uncovered_reads: std::sync::Arc<std::sync::Mutex<Option<BTreeSet<LayerPath>>>>,
    derived: std::sync::Arc<std::sync::Mutex<Derived>>,
    cache_dir: std::sync::Arc<std::sync::Mutex<SavingPlace>>,
}

#[derive(Clone, Debug, Default)]
enum SavingPlace {
    #[default]
    NotSet,
    Off,
    In(PathBuf, crate::saved::SavedIn),
}

#[derive(Default)]
struct RetainedProducts {
    values: std::sync::Mutex<
        BTreeMap<
            (&'static str, u32, Vec<u8>),
            Arc<std::sync::Mutex<Option<Arc<graph::Product>>>>,
        >,
    >,
}

#[derive(Default)]
struct Derived {
    context: Option<[u8; 32]>,
    roster: Vec<String>,
    values: std::collections::HashMap<
        std::any::TypeId,
        std::sync::Arc<dyn std::any::Any + Send + Sync>,
    >,
}

impl std::fmt::Debug for Derived {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Derived")
            .field("roster", &self.roster)
            .field("entries", &self.values.len())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct EffectiveFile {
    layer: usize,
    path: LayerPath,
    archive: bool,
}

struct OpenedArchive {
    archive: physfs_zip::Archive,
    entry: physfs_zip::Entry,
    password: Option<Vec<u8>>,
}

struct OpenedFile {
    file: File,
    real: PathBuf,
}

struct RecordedHit {
    layer: usize,
    path: LayerPath,
    folder: Option<OpenedFile>,
    archive: Option<OpenedArchive>,
    fact: Option<u32>,
}

struct ResolvedFile {
    layer: usize,
    path: LayerPath,
    folder: std::sync::Mutex<Option<OpenedFile>>,
    archive: std::sync::Mutex<Option<OpenedArchive>>,
    fact: Option<u32>,
}

impl ResolvedFile {
    fn release_handles(&self) {
        self.folder
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        self.archive
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
    }
}

struct ReleaseHandles<'a>(&'a ResolvedFile);

impl Drop for ReleaseHandles<'_> {
    fn drop(&mut self) {
        self.0.release_handles();
    }
}

impl From<RecordedHit> for ResolvedFile {
    fn from(hit: RecordedHit) -> Self {
        Self {
            layer: hit.layer,
            path: hit.path,
            folder: std::sync::Mutex::new(hit.folder),
            archive: std::sync::Mutex::new(hit.archive),
            fact: hit.fact,
        }
    }
}

#[derive(Clone, Debug)]
pub struct GatheredContent {
    pub vanilla_hash: [u8; 32],
    pub dlc: Vec<Dlc>,
    pub mods: Vec<Mod>,
    pub language: String,
    pub layers: ResolvedLayers,
    pub stats: HashStats,
    pub order_notes: Vec<OrderNote>,
    pub expected_mounts: Vec<String>,
    pub mount_layers: Vec<Option<MountLayer>>,
    pub mod_descriptors: Vec<String>,
    pub withheld: BTreeMap<usize, String>,
    pub withheld_causes: BTreeMap<usize, String>,
    pub changed: Vec<ChangedLayer>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderNote {
    pub text: String,
    pub layers: Option<replay_identity::Roster>,
}

impl OrderNote {
    fn whole(text: String) -> Self {
        Self { text, layers: None }
    }

    fn naming_none(text: String) -> Self {
        Self { text, layers: Some(replay_identity::Roster::default()) }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MountLayer {
    Dlc(String),
    Mod(String),
}

pub const UNPROVEN_LAYER: &str = "the game did not prove it loaded this layer as the recording expected";
pub(crate) const UNPROVEN_AFTER_PACKING: &str = "a later session of this recording loaded it differently, after its game facts were packed as proven";

impl GatheredContent {
    pub fn order_note(&self) -> Option<String> {
        (!self.order_notes.is_empty()).then(|| {
            self.order_notes.iter().map(|note| note.text.as_str()).collect::<Vec<_>>().join("; ")
        })
    }

    pub fn unproven_note(&self) -> Option<String> {
        let withheld = self.withheld.iter().map(|(index, reason)| {
            format!("mod {} is withheld: {reason}", self.layers.layers[*index].id)
        });
        let notes: Vec<String> = self.order_note().into_iter().chain(withheld).collect();
        (!notes.is_empty()).then(|| notes.join("; "))
    }

    pub fn identity(
        &self,
        game_version: String,
        exe_hash: [u8; 32],
        exe_size: u64,
        recorder_version: String,
        collector_hash: [u8; 32],
    ) -> io::Result<Identity> {
        let identity = Identity {
            game_version,
            exe_hash,
            exe_size,
            vanilla_hash: self.vanilla_hash,
            dlc: self.dlc.clone(),
            mods: self.mods.clone(),
            coverage_policy: COVERAGE_POLICY_VERSION,
            language: self.language.clone(),
            recorder_version,
            collector_hash,
            verification: Verification::Unchecked,
        };
        identity.validate()?;
        Ok(identity)
    }
}

fn replace_path(path: &[u8]) -> io::Result<LayerPath> {
    let mut end = path.len();
    while end > 0 && matches!(path[end - 1], b'/' | b'\\') {
        end -= 1;
    }
    normalize_path(&path[..end])
}

pub fn normalize_relative(path: &str) -> io::Result<String> {
    normalize_path(path.as_bytes())
        .map(|path| String::from_utf8(path).expect("normalizing keeps UTF-8 text UTF-8"))
}

pub fn normalize_path(path: &[u8]) -> io::Result<LayerPath> {
    let path: LayerPath = path
        .iter()
        .map(|byte| if *byte == b'\\' { b'/' } else { *byte })
        .collect();
    let control = |part: &[u8]| match std::str::from_utf8(part) {
        Ok(text) => text.chars().any(char::is_control),
        Err(_) => part.iter().any(|byte| byte.is_ascii_control()),
    };
    if path.is_empty()
        || path.starts_with(b"/")
        || path.split(|byte| *byte == b'/').any(|part| {
            part.is_empty()
                || part == b"."
                || part == b".."
                || part.contains(&b':')
                || control(part)
        })
    {
        return Err(invalid(format!("unsafe layer path: {:?}", display(&path))));
    }
    Ok(path)
}

pub fn sanitize(request: &[u8]) -> Option<LayerPath> {
    let request = parser::c_string(request);
    let start = request
        .iter()
        .position(|byte| *byte != b'/')
        .unwrap_or(request.len());
    let rest = &request[start..];
    if rest == b"." || rest == b".." {
        return None;
    }
    let mut out = Vec::with_capacity(rest.len());
    let (mut part, mut at) = (0, 0);
    while at < rest.len() {
        let byte = rest[at];
        at += 1;
        match byte {
            b':' | b'\\' => return None,
            b'/' => {
                if matches!(&out[part..], b"." | b"..") {
                    return None;
                }
                while rest.get(at) == Some(&b'/') {
                    at += 1;
                }
                if at == rest.len() {
                    break;
                }
                out.push(b'/');
                part = out.len();
            }
            _ => out.push(byte),
        }
    }
    Some(out)
}

fn folder_opens(relative: &[u8]) -> bool {
    !relative.is_empty()
        && !matches!(
            relative.rsplit(|byte| *byte == b'/').next(),
            Some(b"." | b"..")
        )
}

const RECORD_DIGEST_SCHEME: &str = "archive-record-digest-2";

enum RecordBytes {
    Plain(Vec<u8>),
    Stored(physfs_zip::Stored),
}

fn record_digest(
    archive: &mut physfs_zip::Archive,
    entry: &physfs_zip::Entry,
) -> io::Result<([u8; 32], Option<Vec<u8>>, u64)> {
    record_digest_observed(archive, entry, &mut ReadObservation::default())
        .map(ReadSuccess::into_value)
        .map(|(digest, bytes, size)| {
            let plain = match bytes {
                RecordBytes::Plain(bytes) => Some(bytes),
                RecordBytes::Stored(_) => None,
            };
            (digest, plain, size)
        })
        .map_err(|failure| failure.error)
}

fn record_digest_observed(
    archive: &mut physfs_zip::Archive,
    entry: &physfs_zip::Entry,
    observed: &ReadObservation,
) -> ObservedResult<ReadSuccess<([u8; 32], RecordBytes, u64)>> {
    let plain = if entry.encrypted() {
        None
    } else {
        archive.read_observed(entry, None, observed.enabled)?
    };
    let result = match plain {
        Some(bytes) => {
            let digest = payload_digest(&bytes);
            observed.hashed(
                (digest, RecordBytes::Plain(bytes), entry.size),
                entry.size,
                digest,
            )
        }
        None => {
            let stored = archive.stored_observed(entry, observed.enabled)?;
            let digest_bytes = stored.digest_bytes();
            let mut hash = Sha256::new();
            hash.update(b"\0unopened archive record\0");
            hash.update(entry.opening());
            hash.update(digest_bytes);
            let length = digest_bytes.len() as u64;
            let digest = hash.finalize().into();
            observed
                .bytes((), digest_bytes)
                .map(|()| (digest, RecordBytes::Stored(stored), length))
        }
    };
    Ok(result)
}

fn directory_order(directory: &[u8], suffix: &str, listed: Vec<ScriptPath>) -> Vec<ScriptPath> {
    let mut end = directory.len();
    while end > 0 && directory[end - 1] == b'/' {
        end -= 1;
    }
    let directory = &directory[..end];
    let mut files: Vec<(LayerPath, ScriptPath)> = listed
        .into_iter()
        .filter_map(|path| {
            let bytes = path.as_bytes();
            let split = bytes.iter().rposition(|byte| *byte == b'/')?;
            let (parent, name) = (&bytes[..split], bytes[split + 1..].to_vec());
            (parent.eq_ignore_ascii_case(directory) && name.ends_with(suffix.as_bytes()))
                .then_some((name, path))
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files.into_iter().map(|(_, path)| path).collect()
}

fn below(path: &[u8], directory: &[u8]) -> bool {
    path == directory
        || path
            .strip_prefix(directory)
            .is_some_and(|tail| tail.starts_with(b"/"))
}

fn replaced_by(path: &[u8], replace_path: &[u8]) -> bool {
    path.strip_prefix(replace_path)
        .and_then(|tail| tail.strip_prefix(b"/"))
        .is_some_and(|name| !name.is_empty() && !name.contains(&b'/'))
}

fn replaced_by_lower(lower: &[u8], replace_path: &[u8]) -> bool {
    let prefix_len = replace_path.len();
    lower.len() > prefix_len + 1
        && lower[prefix_len] == b'/'
        && lower[..prefix_len].eq_ignore_ascii_case(replace_path)
        && !lower[prefix_len + 1..].contains(&b'/')
}

const DESCRIPTOR_ROOT: &str = "gfx";

fn is_descriptor(lower: &[u8]) -> bool {
    below(lower, DESCRIPTOR_ROOT.as_bytes())
        && (lower.ends_with(b".asset") || lower.ends_with(b".gfx"))
}

pub fn covered(path: &str) -> bool {
    covered_path(path.as_bytes())
}

pub fn covered_path(path: &[u8]) -> bool {
    CoveragePolicy::default().covered_path(path)
}

pub(crate) fn layer_hash(files: &BTreeMap<LayerPath, [u8; 32]>) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    for (path, digest) in files {
        let length = u32::try_from(path.len()).map_err(|_| invalid("layer path too long"))?;
        hash.update(length.to_le_bytes());
        hash.update(path);
        hash.update(digest);
    }
    Ok(hash.finalize().into())
}

fn text_path(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| invalid("content path is not Unicode"))
}

fn read_document(path: &Path) -> io::Result<Document> {
    generation::document(path)
}

fn scalar(document: &Document, key: &[u8]) -> io::Result<Option<String>> {
    document
        .get(key)
        .map(|value| {
            value.scalar_str().map(str::to_owned).ok_or_else(|| {
                crate::content_error(format!(
                    "descriptor {} is not a UTF-8 scalar",
                    String::from_utf8_lossy(key)
                ))
            })
        })
        .transpose()
}

fn required(document: &Document, key: &[u8]) -> io::Result<String> {
    scalar(document, key)?
        .filter(|value| !value.is_empty())
        .ok_or_else(|| crate::content_error(format!("descriptor lacks {}", String::from_utf8_lossy(key))))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Location {
    Folder,
    Archive,
}

fn source_path(base: &Path, value: &str, absolute_allowed: bool, workshop: Option<&Path>, remote: Option<&str>, location: Location) -> io::Result<PathBuf> {
    if absolute_allowed && !cfg!(windows) && windows_absolute(value) {
        return same_mod_here(value, base, workshop, remote, location);
    }
    let path = Path::new(value);
    if path.is_absolute() {
        if !absolute_allowed {
            return Err(invalid("DLC source must be relative to the game folder"));
        }
        return fs::canonicalize(path).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => io::Error::new(io::ErrorKind::NotFound, format!("its descriptor names {value}, which is not on this system")),
            _ => io::Error::new(error.kind(), format!("its descriptor names {value}, which can't be opened: {error}")),
        });
    }
    located(base, &normalize_relative(value)?, location)
}

pub(super) fn located(base: &Path, relative: &str, location: Location) -> io::Result<PathBuf> {
    let exact = base.join(relative);
    let wanted = |path: &Path| fs::metadata(path).is_ok_and(|kind| if location == Location::Folder { kind.is_dir() } else { kind.is_file() });
    if wanted(&exact) {
        return fs::canonicalize(exact);
    }
    match folded_candidates(base, relative, location == Location::Folder)?.into_iter().next() {
        Some(found) => fs::canonicalize(found),
        None => Err(io::Error::new(io::ErrorKind::NotFound, format!("{} is not installed", exact.display()))),
    }
}

fn windows_absolute(value: &str) -> bool {
    let bytes = value.as_bytes();
    let drive = bytes.len() >= 3 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' && matches!(bytes[2], b'/' | b'\\');
    drive || value.starts_with("\\\\") || value.starts_with("//")
}

pub(super) fn windows_parts(value: &str) -> Vec<&str> {
    value.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".").collect()
}

fn same_mod_here(value: &str, user_dir: &Path, workshop: Option<&Path>, remote: Option<&str>, location: Location) -> io::Result<PathBuf> {
    let parts = windows_parts(value);
    let same = |part: &str, name: &str| part.eq_ignore_ascii_case(name);
    let refused = |why: String| invalid(format!("its descriptor names the Windows path {value}, {why}"));
    let missing = || refused("and no mod of the same id is installed in this system's mod or Workshop folder".to_owned());
    let find = |root: &Path, from: usize| -> io::Result<PathBuf> {
        let rest = &parts[from..];
        if rest.is_empty() || rest.contains(&"..") {
            return Err(missing());
        }
        located(root, &rest.join("/"), location).map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => missing(),
            _ => refused(format!("and {error}")),
        })
    };
    let claimed = |folder: &Path, own: &str| -> io::Result<()> {
        match installed_mod_id(folder).map_err(|error| refused(format!("and {error}")))? {
            Some(installed) if !same_mod_id(&installed, own) => {
                Err(refused(format!("whose installed descriptor names mod {installed}, not {own}")))
            }
            _ => Ok(()),
        }
    };
    if let Some(at) = parts.windows(2).position(|window| same(window[0], "workshop") && same(window[1], "content")) {
        let (Some(app), Some(item)) = (parts.get(at + 2), parts.get(at + 3)) else {
            return Err(missing());
        };
        let Some(root) = workshop else {
            return Err(refused(format!("Workshop app {app} item {item}, and no Workshop folder is installed here")));
        };
        let here = root.file_name().and_then(|name| name.to_str()).unwrap_or_default();
        if !same(app, here) {
            return Err(refused(format!("in Workshop app {app}, but this system's Workshop folder is for app {here}")));
        }
        if let Some(remote) = remote.filter(|remote| !same_mod_id(remote, item)) {
            return Err(refused(format!("in Workshop item {item}, but its own id is {remote}")));
        }
        let path = find(root, at + 3)?;
        claimed(&root.join(item), item)?;
        return Ok(path);
    }
    let roots: Vec<usize> = (0..parts.len()).filter(|&at| same(parts[at], "mod")).collect();
    let at = match roots.as_slice() {
        [] => return Err(missing()),
        [at] => *at,
        _ => return Err(refused(format!("whose mod folder is ambiguous: {} of its folders are named mod", roots.len()))),
    };
    let mods = user_dir.join("mod");
    let path = find(&mods, at + 1)?;
    if let (Some(remote), Location::Folder) = (remote, location) {
        claimed(&path, remote)?;
    }
    Ok(path)
}

pub(super) fn installed_mod_id(folder: &Path) -> io::Result<Option<String>> {
    let Some(descriptor) = folded_path(folder, "descriptor.mod")? else {
        return Ok(None);
    };
    let unreadable = |error: io::Error| invalid(format!("the installed descriptor {} cannot be read: {error}", descriptor.display()));
    let document = parser::parse(&fs::read(&descriptor).map_err(unreadable)?).map_err(unreadable)?;
    Ok(scalar(&document, b"remote_file_id").map_err(unreadable)?.filter(|id| !id.is_empty()))
}

pub(super) use replay_identity::{exact_id, mod_id_key, same_mod_id};

fn descriptor_layer(
    id: String,
    path: PathBuf,
    base: &Path,
    is_mod: bool,
    workshop: Option<&Path>,
    coverage: CoveragePolicy,
) -> io::Result<(ResolvedLayer, Document)> {
    let descriptor_bytes = generation::metadata(&path)?;
    let document = generation::document(&path)?;
    let descriptor_hash = descriptor_bytes.digest();
    let folder = scalar(&document, b"path")?;
    let archive = scalar(&document, b"archive")?;
    let remote = scalar(&document, b"remote_file_id").ok().flatten().filter(|id| !id.is_empty());
    let remote = remote.as_deref();
    let source = match (folder, archive) {
        (Some(folder), None) => LayerSource::Folder(source_path(
            base,
            folder.trim_end_matches(['/', '\\']),
            is_mod,
            workshop,
            remote,
            Location::Folder,
        )?),
        (None, Some(archive)) => LayerSource::Archive(source_path(base, &archive, is_mod, workshop, remote, Location::Archive)?),
        _ => {
            return Err(invalid("its descriptor must declare exactly one of path or archive"));
        }
    };
    let replace_paths = document
        .get_all(b"replace_path")
        .map(|value| {
            value
                .scalar()
                .ok_or_else(|| invalid("replace_path is not a scalar"))
                .and_then(replace_path)
        })
        .collect::<io::Result<Vec<_>>>()?;
    if !is_mod && !replace_paths.is_empty() {
        return Err(invalid(
            "DLC replace_path is not supported by this coverage policy",
        ));
    }
    let portable = is_mod
        .then(|| portable_descriptor(&document, &replace_paths))
        .transpose()?;
    Ok((
        ResolvedLayer {
            descriptor: Some(path),
            replace_paths,
            descriptor_hash: Some(DescriptorHash {
                bytes: descriptor_hash,
                portable,
            }),
            display_name: scalar(&document, b"name").ok().flatten().filter(|name| !name.is_empty()),
            ..ResolvedLayer::new(if is_mod { LayerRole::Mod } else { LayerRole::Dlc }, id, source, coverage)
        },
        document,
    ))
}

const PORTABLE_DESCRIPTOR: &[u8] = b"\0descriptor";

fn portable_descriptor(document: &Document, replace_paths: &[LayerPath]) -> io::Result<[u8; 32]> {
    let mut hash = Sha256::new();
    update_count(&mut hash, replace_paths.len())?;
    for path in replace_paths {
        update_framed(&mut hash, path)?;
    }
    let dependencies: Vec<_> = document.get_all(b"dependencies").collect();
    update_count(&mut hash, dependencies.len())?;
    for value in dependencies {
        update_value(&mut hash, value)?;
    }
    Ok(hash.finalize().into())
}

fn update_count(hash: &mut Sha256, count: usize) -> io::Result<()> {
    let count = u32::try_from(count).map_err(|_| invalid("descriptor value too large"))?;
    hash.update(count.to_le_bytes());
    Ok(())
}

fn update_framed(hash: &mut Sha256, bytes: &[u8]) -> io::Result<()> {
    update_count(hash, bytes.len())?;
    hash.update(bytes);
    Ok(())
}

fn update_value(hash: &mut Sha256, value: &parser::Value) -> io::Result<()> {
    let (tag, items) = match value {
        parser::Value::Scalar(bytes) => {
            hash.update([0u8]);
            return update_framed(hash, bytes);
        }
        parser::Value::Block(items) => (None, items),
        parser::Value::Tagged { tag, items } => (Some(tag), items),
    };
    match tag {
        None => hash.update([1u8]),
        Some(tag) => {
            hash.update([2u8]);
            update_framed(hash, tag)?;
        }
    }
    update_count(hash, items.len())?;
    for item in items {
        match &item.key {
            None => hash.update([0u8]),
            Some(key) => {
                hash.update([1u8]);
                update_framed(hash, key)?;
            }
        }
        hash.update(item.operator.text());
        update_value(hash, &item.value)?;
    }
    Ok(())
}

fn collect_folder(
    root: &Path,
    path: &Path,
    files: &mut BTreeMap<InventoryPath, Member>,
    coverage: CoveragePolicy,
    overlay: bool,
    inventory_paths: &mut BTreeSet<InventoryPath>,
) -> io::Result<()> {
    collect_folder_with(
        root,
        path,
        files,
        coverage,
        overlay,
        &folder::Entry::listed,
        inventory_paths,
    )
}

fn collect_folder_with(
    root: &Path,
    path: &Path,
    files: &mut BTreeMap<InventoryPath, Member>,
    coverage: CoveragePolicy,
    overlay: bool,
    kind: &dyn Fn(&folder::Entry) -> io::Result<Listed>,
    inventory_paths: &mut BTreeSet<InventoryPath>,
) -> io::Result<()> {
    let names_folder = |link: &Path| fs::metadata(link).is_ok_and(|metadata| metadata.is_dir());
    let refused = |link: &Path| {
        invalid(format!(
            "symbolic link {} names a folder, whose files the game lists only from a folder below it",
            link.display()
        ))
    };
    if overlay
        && fs::symlink_metadata(path)?.file_type().is_symlink()
        && link_kind(path)? == Listed::LinkedFile
        && names_folder(path)
    {
        return Err(refused(path));
    }
    let checked = |entry: &folder::Entry| -> io::Result<Listed> {
        let listed = kind(entry)?;
        if overlay && listed == Listed::LinkedFile && names_folder(entry.path()) {
            return Err(refused(entry.path()));
        }
        Ok(listed)
    };
    walk_folder(root, path, overlay, &checked, &mut |relative, entry| {
        let relative: InventoryPath = relative.into();
        inventory_paths.insert(Arc::clone(&relative));
        if coverage.covered_path(&relative) {
            files.insert(
                relative,
                Member {
                    archive_entry: None,
                    size: entry.size,
                    modified: entry.modified,
                    own: entry.own,
                },
            );
        }
        Ok(())
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listed {
    File,
    Directory,
    LinkedFile,
    LinkedDirectory,
    Other,
}

#[cfg(windows)]
fn link_kind(path: &Path) -> io::Result<Listed> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::{
        Foundation::INVALID_HANDLE_VALUE,
        Storage::FileSystem::{
            FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FindClose, FindFirstFileW,
            WIN32_FIND_DATAW,
        },
    };
    const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
    let handle = unsafe { FindFirstFileW(name.as_ptr(), &raw mut data) };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    unsafe { FindClose(handle) };
    let symbolic = data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        && data.dwReserved0 == IO_REPARSE_TAG_SYMLINK;
    Ok(
        if !symbolic && data.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
            Listed::LinkedDirectory
        } else {
            Listed::LinkedFile
        },
    )
}

#[cfg(not(windows))]
fn link_kind(_path: &Path) -> io::Result<Listed> {
    Ok(Listed::LinkedFile)
}

#[cfg(windows)]
fn check_find_error(dir: &Path, error: io::Error, done: u32) -> io::Result<()> {
    if error.raw_os_error() == Some(done as i32) {
        return Ok(());
    }
    Err(io::Error::new(
        error.kind(),
        format!("short-name enumeration {}: {error}", dir.display()),
    ))
}

#[cfg(windows)]
fn collect_folder_short_names(
    root: &Path,
    files: &BTreeMap<InventoryPath, Member>,
) -> io::Result<BTreeMap<(String, String), String>> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use windows_sys::Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
        },
        Storage::FileSystem::{FindClose, FindFirstFileW, FindNextFileW, WIN32_FIND_DATAW},
    };
    struct FindHandle(HANDLE);
    impl Drop for FindHandle {
        fn drop(&mut self) {
            // SAFETY: self.0 is a valid search handle returned by FindFirstFileW.
            unsafe { FindClose(self.0) };
        }
    }
    let mut dirs = BTreeSet::new();
    for path in files.keys() {
        let Ok(text) = std::str::from_utf8(path) else {
            continue;
        };
        let mut current = text;
        while let Some((parent, _)) = current.rsplit_once('/') {
            if !dirs.insert(parent.to_owned()) {
                break;
            }
            current = parent;
        }
        dirs.insert(String::new());
    }
    let mut short_names = BTreeMap::new();
    for dir in dirs {
        let mut dir_path = root.to_path_buf();
        if !dir.is_empty() {
            for part in dir.split('/') {
                dir_path.push(part);
            }
        }
        let pattern = dir_path.join("*");
        let wide: Vec<u16> = pattern.as_os_str().encode_wide().chain([0]).collect();
        // SAFETY: WIN32_FIND_DATAW is plain data that accepts all-zero initialization.
        let mut data: WIN32_FIND_DATAW = unsafe { std::mem::zeroed() };
        // SAFETY: wide is NUL-terminated and data is a valid mutable pointer.
        let handle = unsafe { FindFirstFileW(wide.as_ptr(), &raw mut data) };
        if handle == INVALID_HANDLE_VALUE {
            check_find_error(&dir_path, io::Error::last_os_error(), ERROR_FILE_NOT_FOUND)?;
            continue;
        }
        let _guard = FindHandle(handle);
        let parent_folded = dir.to_lowercase();
        loop {
            let alt_len = data
                .cAlternateFileName
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(data.cAlternateFileName.len());
            if alt_len > 0 {
                let name_len = data
                    .cFileName
                    .iter()
                    .position(|&unit| unit == 0)
                    .unwrap_or(data.cFileName.len());
                if let (Ok(short), Ok(long)) = (
                    OsString::from_wide(&data.cAlternateFileName[..alt_len]).into_string(),
                    OsString::from_wide(&data.cFileName[..name_len]).into_string(),
                ) && long != "."
                    && long != ".."
                {
                    short_names.insert((parent_folded.clone(), short.to_lowercase()), long);
                }
            }
            // SAFETY: handle is open and valid until _guard drops.
            if unsafe { FindNextFileW(handle, &raw mut data) } == 0 {
                check_find_error(&dir_path, io::Error::last_os_error(), ERROR_NO_MORE_FILES)?;
                break;
            }
        }
    }
    Ok(short_names)
}

fn walk_folder(
    root: &Path,
    directory: &Path,
    overlay: bool,
    kind: &dyn Fn(&folder::Entry) -> io::Result<Listed>,
    visit: &mut dyn FnMut(LayerPath, &folder::Entry) -> io::Result<()>,
) -> io::Result<()> {
    let start = if !overlay {
        directory.to_path_buf()
    } else {
        if fs::symlink_metadata(directory)?.file_type().is_symlink()
            && link_kind(directory)? == Listed::LinkedFile
        {
            return Ok(());
        }
        match fs::canonicalize(directory) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            start => start?,
        }
    };
    if overlay && let Some(graph) = generation::current() {
        graph.watch_root(&start, true);
    }
    walk_below(root, directory, &mut vec![start], overlay, kind, visit)
}

fn walk_below(
    root: &Path,
    directory: &Path,
    held: &mut Vec<PathBuf>,
    overlay: bool,
    kind: &dyn Fn(&folder::Entry) -> io::Result<Listed>,
    visit: &mut dyn FnMut(LayerPath, &folder::Entry) -> io::Result<()>,
) -> io::Result<()> {
    let outside = || invalid("layer path escaped root");
    let below = match directory.strip_prefix(root).map_err(|_| outside())? {
        below if below.as_os_str().is_empty() => Vec::new(),
        below => {
            let mut below = normalize_path(text_path(below)?.as_bytes())?;
            below.push(b'/');
            below
        }
    };
    for entry in folder::vouching(directory)?.iter() {
        let full_path = entry.path();
        let listed = kind(entry)?;
        if !overlay && matches!(listed, Listed::LinkedFile | Listed::LinkedDirectory) {
            return Err(invalid(format!(
                "content layer contains a symbolic link: {}",
                full_path.display()
            )));
        }
        let real = match listed {
            Listed::File | Listed::LinkedFile => {
                let relative = [below.as_slice(), text_path(Path::new(entry.file_name()))?.as_bytes()].concat();
                visit(normalize_path(&relative)?, entry)?;
                continue;
            }
            Listed::Other => continue,
            Listed::Directory => held
                .last()
                .expect("a walk holds its own folder")
                .join(entry.file_name()),
            Listed::LinkedDirectory => {
                let target = match fs::canonicalize(full_path) {
                    Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                    target => target?,
                };
                if held.iter().any(|folder| folder.starts_with(&target)) {
                    return Err(invalid(format!(
                        "folder link {} leads back to {}, which the game lists only as deep as its own limits allow",
                        full_path.display(),
                        target.display()
                    )));
                }
                if let Some(graph) = generation::current() {
                    graph.watch_root(&target, true);
                }
                target
            }
        };
        held.push(real);
        let walked = walk_below(root, full_path, held, overlay, kind, visit);
        held.pop();
        walked?;
    }
    Ok(())
}

impl ResolvedLayer {
    fn new(role: LayerRole, id: String, source: LayerSource, coverage: CoveragePolicy) -> Self {
        Self {
            content_digest: [0; 32],
            inventory_witnesses: Default::default(),
            inventory_paths: Default::default(),
            released: Default::default(),
            change: Default::default(),
            coverage,
            role,
            facts: None,
            id,
            source,
            #[cfg(windows)]
            place: None,
            descriptor: None,
            replace_paths: Vec::new(),
            files: Default::default(),
            lookup: Default::default(),
            hashes: Default::default(),
            archive_stamp: None,
            descriptor_hash: None,
            overlay: None,
            display_name: None,
            art_unmounted: None,
            unproven: None,
        }
    }

    pub fn visual_mod_name(&self) -> Option<&str> {
        self.overlay.as_ref().map(|overlay| overlay.name.as_str())
    }

    pub fn display_name(&self) -> Option<&str> {
        self.display_name
            .as_deref()
            .or_else(|| self.visual_mod_name())
    }

    pub fn art_unmounted(&self) -> Option<&str> {
        self.art_unmounted.as_deref()
    }

    fn verifies(&self) -> bool {
        self.facts.is_none() && self.overlay.as_ref().is_none_or(|overlay| overlay.verified)
    }

    fn listed_as_game(&self) -> bool {
        self.overlay.is_some() || self.facts.is_some()
    }

    fn fact_path(&self, path: &[u8]) -> bool {
        let lower = path.to_ascii_lowercase();
        self.fact_path_lower(&lower)
    }

    fn fact_path_lower(&self, lower: &[u8]) -> bool {
        self.facts.as_ref().is_some_and(|facts| {
            !facts.pack.is_install_backed()
                && fact_class_lower(lower)
                && !facts.pack.is_art_lower(lower)
        })
    }

    fn fact_lookup_lower(&self, path: &[u8], lower: &[u8]) -> io::Result<Option<(LayerPath, u32)>> {
        let Some(facts) = self.facts.as_ref().filter(|_| self.fact_path_lower(lower)) else {
            return Ok(None);
        };
        if !self.coverage.covered_path_lower(lower) {
            return Err(unproven(path, self.coverage));
        }
        let found = facts.layer().find(path)?;
        if let (Some(_), Some(reason)) = (&found, &self.unproven) {
            return Err(self.unproven_refusal(path, reason));
        }
        Ok(found.map(|(real, file)| (real.to_vec(), file)))
    }

    fn unproven_fact(&self, path: &[u8]) -> Option<&str> {
        self.unproven.as_deref().filter(|_| fact_class(path) && !facts::is_art(path))
    }

    fn unproven_refusal(&self, path: &[u8], reason: &str) -> io::Error {
        invalid(format!("game facts of {} at {} are withheld: {reason}", self.id, display(path)))
    }

    fn fact_listing_refusal(&self, prefix: &[u8], suffixes: &[String]) -> Option<io::Error> {
        let facts = self.facts.as_ref()?;
        if !lists_facts(prefix, suffixes) {
            return None;
        }
        if let Some(reason) = facts.layer().withheld() {
            return Some(invalid(format!(
                "game facts of {} are withheld: {reason}",
                self.id
            )));
        }
        if facts.pack.is_install_backed()
            && let Some(reason) = &self.art_unmounted
        {
            return Some(invalid(format!(
                "game files of {} are not installed: {reason}",
                self.id
            )));
        }
        (!self.coverage.covered_path(prefix) && fact_class(prefix))
            .then(|| unproven(prefix, self.coverage))
    }

    pub fn dlc_name(&self) -> io::Result<Option<String>> {
        if let Some(facts) = &self.facts {
            let layer = facts.layer();
            return match (&layer.dlc_name, self.role) {
                (Some(name), _) => Ok(Some(name.clone())),
                (None, LayerRole::Dlc) => Err(crate::content_error(format!(
                    "the name of DLC {} is withheld: {}",
                    self.id,
                    layer.withheld().unwrap_or("the recording does not give it")
                ))),
                (None, _) => Ok(None),
            };
        }
        let Some(descriptor) = self.descriptor.as_ref().filter(|path| {
            path.extension()
                .and_then(std::ffi::OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("dlc"))
        }) else {
            return Ok(None);
        };
        let bytes = generation::metadata(descriptor)?;
        let actual: [u8; 32] = Sha256::digest(&bytes).into();
        if self.descriptor_hash.map(|parsed| parsed.bytes) != Some(actual) {
            return Err(invalid(format!(
                "DLC descriptor {} changed after content verification",
                descriptor.display()
            )));
        }
        required(&parser::parse(&bytes)?, b"name").map(Some)
    }

    fn exact_names(&self) -> bool {
        match &self.facts {
            Some(facts) if !facts.pack.is_install_backed() => facts.layer().archive,
            _ => matches!(self.source, LayerSource::Archive(_)),
        }
    }

    fn listed_keys_with_prefix<'a>(&'a self, lower_prefix: &'a [u8]) -> impl Iterator<Item = &'a [u8]> + 'a {
        let facts = self
            .facts
            .as_ref()
            .and_then(|facts| facts.layer().paths_with_prefix(lower_prefix).ok())
            .into_iter()
            .flatten();
        let use_folders = !lower_prefix.is_empty() && self.lookup.folders.ends.len() == self.files.len();
        let from_folders = use_folders
            .then(|| self.lookup.folders.values_with_prefix(lower_prefix))
            .into_iter()
            .flatten();
        let from_files = (!use_folders)
            .then(|| {
                self.files
                    .keys()
                    .map(AsRef::as_ref)
                    .filter(move |path: &&[u8]| {
                        path.len() >= lower_prefix.len()
                            && path[..lower_prefix.len()].eq_ignore_ascii_case(lower_prefix)
                    })
            })
            .into_iter()
            .flatten();
        facts.chain(from_folders).chain(from_files)
    }

    fn listed_keys(&self) -> impl Iterator<Item = &[u8]> {
        let facts = self
            .facts
            .as_ref()
            .and_then(|facts| facts.layer().paths().ok())
            .into_iter()
            .flatten();
        facts
            .chain(self.files.keys().map(AsRef::as_ref))
            .chain(self.released.iter().flat_map(|released| released.paths.iter()))
    }

    fn installed_file(&self, relative: &str) -> io::Result<Option<Vec<u8>>> {
        match &self.source {
            LayerSource::Folder(root) => folded_path(root, relative)?.map(fs::read).transpose(),
            LayerSource::Archive(path) => {
                let mut archive = physfs_zip::Archive::open(path)?;
                let mounted = archive.mount()?;
                let found = mounted
                    .lookup(relative.as_bytes())
                    .map(|(entry, password)| (entry.clone(), password.map(<[u8]>::to_vec)));
                match found {
                    Some((entry, password)) => archive.read(&entry, password.as_deref()),
                    None => Ok(None),
                }
            }
        }
    }

    fn release_files(&mut self) {
        if self.facts.as_ref().is_none_or(|facts| facts.pack.is_install_backed())
            || self.files.is_empty()
        {
            return;
        }
        let marks = self.files.values().map(Member::mark).collect();
        let paths = PathList::from_sorted_paths(self.files.keys().cloned().collect());
        self.released = Some(Arc::new(Released { paths, marks }));
        self.files = Default::default();
    }

    fn inventory(&mut self) -> io::Result<()> {
        self.take_inventory(false)
    }

    fn take_inventory(&mut self, art_only: bool) -> io::Result<()> {
        let _collection = generation::Collect::enter(Arc::clone(&self.inventory_witnesses));
        crate::stop::check()?;
        if let LayerSource::Folder(root) = &mut self.source {
            if let Some(graph) = generation::current() {
                graph.watch_root(root, true);
                graph.witnesses.directory(root)?;
            }
            *root = fs::canonicalize(&*root)?;
            #[cfg(windows)]
            {
                self.place = Place::of_folder(root).map(Arc::new);
            }
        }
        match &self.source {
            LayerSource::Folder(root) => {
                let listed_as_game = self.listed_as_game();
                self.inventory_witnesses.directory(root)?;
                let walked = COVERAGE_ROOTS
                    .iter()
                    .copied()
                    .filter(|directory| !below(directory.as_bytes(), DESCRIPTOR_ROOT.as_bytes()))
                    .chain(std::iter::once(DESCRIPTOR_ROOT));
                let mut folder_paths = Vec::new();
                for directory in walked {
                    folder_paths.extend(folded_paths(root, directory)?);
                }
                let witnesses = Arc::clone(&self.inventory_witnesses);
                let coverage = self.coverage;
                let per_folder = crate::parallel::map(&folder_paths, |path| {
                    let _collection = generation::Collect::enter(Arc::clone(&witnesses));
                    let mut local_files = BTreeMap::new();
                    let mut local_paths = BTreeSet::new();
                    collect_folder(
                        root,
                        path,
                        &mut local_files,
                        coverage,
                        listed_as_game,
                        &mut local_paths,
                    )?;
                    Ok::<_, io::Error>((local_files, local_paths))
                });
                let files = std::sync::Arc::make_mut(&mut self.files);
                let mut paths = BTreeSet::new();
                for entry in per_folder {
                    let (local_files, local_paths) = entry?;
                    files.extend(local_files);
                    paths.extend(local_paths);
                }
                if art_only
                    && let Some(facts) = &self.facts
                {
                    let pack = &facts.pack;
                    files.retain(|path, _| pack.is_art(path));
                    paths.retain(|path| !(fact_class(path) && !pack.is_art(path)));
                }
                self.inventory_paths = Some(Arc::new(PathList::from_set(paths)));
            }
            LayerSource::Archive(path) => {
                self.inventory_witnesses.file(path, &File::open(path)?)?;
                let stamp = generation::Stamp::existing(path)?;
                let mut archive = physfs_zip::Archive::open(path)?;
                let mounted = archive.mount()?;
                let index = archive.index(mounted)?;
                if generation::Stamp::existing(path)? != stamp {
                    return Err(invalid("archive changed during inventory"));
                }
                let mut entries_to_insert = Vec::new();
                for entry in &index.mounted.entries {
                    if entry.directory {
                        continue;
                    }
                    if entry.symlink && !self.listed_as_game() {
                        return Err(invalid(format!(
                            "archive contains a symbolic link: {}",
                            display(&entry.name)
                        )));
                    }
                    if self.coverage.covered_path(&entry.name) {
                        entries_to_insert.push((
                            Arc::from(entry.name.as_slice()),
                            Member {
                                size: entry.size,
                                archive_entry: Some(entry.clone()),
                                modified: 0,
                                own: None,
                            },
                        ));
                    }
                }
                if !entries_to_insert.is_empty() {
                    let files = std::sync::Arc::make_mut(&mut self.files);
                    for (name, member) in entries_to_insert {
                        files.insert(name, member);
                    }
                }
                std::sync::Arc::make_mut(&mut self.lookup).archive = Some(index);
                self.archive_stamp = Some(stamp);
            }
        }
        self.finish_inventory()
    }

    fn finish_inventory(&mut self) -> io::Result<()> {
        let mut pairs: Vec<(InventoryPath, InventoryPath)> = Vec::with_capacity(self.files.len());
        for path in self.files.keys() {
            let lower = if path.iter().any(u8::is_ascii_uppercase) {
                Arc::from(path.to_ascii_lowercase())
            } else {
                Arc::clone(path)
            };
            pairs.push((lower, Arc::clone(path)));
        }
        pairs.sort_by(|(a, _), (b, _)| a.cmp(b));
        if self.listed_as_game() {
            pairs.dedup_by(|(a, _), (b, _)| a == b);
        } else if let Some(pair) = pairs.windows(2).find(|w| w[0].0 == w[1].0) {
            return Err(invalid(format!(
                "layer contains case-ambiguous path: {}",
                display(&pair[1].1)
            )));
        }
        if let LayerSource::Folder(root) = &self.source {
            let verifies = self.verifies();
            let lookup = std::sync::Arc::make_mut(&mut self.lookup);
            lookup.folders = FolderMap::from_sorted_pairs(pairs);
            #[cfg(windows)]
            if verifies {
                lookup.short_names = collect_folder_short_names(root, &self.files)?;
            }
            #[cfg(not(windows))]
            let _ = (root, verifies);
        }
        Ok(())
    }

    fn hash(&mut self, cache: &mut HashCache, stats: &mut HashStats) -> io::Result<[u8; 32]> {
        cache.continuing()?;
        let mut hashes = BTreeMap::new();
        match &self.source {
            LayerSource::Folder(root) => {
                let mut path = text_path(root)?.to_owned();
                if !path.ends_with(std::path::MAIN_SEPARATOR) {
                    path.push(std::path::MAIN_SEPARATOR);
                }
                let folder = path.len();
                let mut settled = Vec::with_capacity(self.files.len());
                let (mut opened, mut places) = (Vec::new(), Vec::new());
                for (relative, member) in self.files.iter() {
                    path.truncate(folder);
                    for part in folder_text(relative)?.split('/') {
                        if path.len() > folder {
                            path.push(std::path::MAIN_SEPARATOR);
                        }
                        path.push_str(part);
                    }
                    match member.words().and_then(|words| cache.listed(&path, words)) {
                        Some(hash) => {
                            stats.files += 1;
                            stats.bytes += member.size;
                            stats.cache_hits += 1;
                            settled.push((relative.to_vec(), hash));
                        }
                        None => {
                            places.push(settled.len());
                            opened.push(PathBuf::from(&path));
                            settled.push((relative.to_vec(), [0; 32]));
                        }
                    }
                }
                for (place, probe) in places.into_iter().zip(cache.probe_all(&opened)) {
                    settled[place].1 = cache.settle(probe?, stats);
                }
                hashes = settled.into_iter().collect();
            }
            LayerSource::Archive(path) => {
                self.inventory_witnesses.file(path, &File::open(path)?)?;
                let stamp = generation::Stamp::existing(path)?;
                if self.archive_stamp.as_ref() != Some(&stamp) {
                    return Err(invalid("archive changed since inventory"));
                }
                let mut archive = physfs_zip::Archive::open(path)?;
                for (relative, member) in self.files.iter() {
                    cache.continuing()?;
                    let key = format!(
                        "{RECORD_DIGEST_SCHEME}\0{}\0{}",
                        text_path(path)?,
                        display(relative)
                    );
                    stats.files += 1;
                    stats.bytes += member.size;
                    let digest = if let Some((digest, settled)) = cache.known(&key, &stamp) {
                        stats.cache_hits += 1;
                        if !settled {
                            cache.insert(key, &stamp, digest);
                        }
                        digest
                    } else {
                        let entry = member.archive_entry.as_ref().unwrap();
                        let (digest, _, size) = record_digest(&mut archive, entry)
                            .map_err(|error| invalid(format!("{}: {error}", display(relative))))?;
                        stats.files_read += 1;
                        stats.bytes_read += size;
                        cache.insert(key, &stamp, digest);
                        digest
                    };
                    hashes.insert(relative.to_vec(), digest);
                }
                if generation::Stamp::existing(path)? != stamp {
                    return Err(invalid("archive changed while hashing"));
                }
            }
        }
        self.hashes = std::sync::Arc::new(hashes.clone());
        if let Some(descriptor) = &self.descriptor {
            let name = text_path(Path::new(
                descriptor
                    .file_name()
                    .ok_or_else(|| invalid("descriptor has no name"))?,
            ))?;
            let digest = cache.file(descriptor, stats)?;
            let parsed = self
                .descriptor_hash
                .filter(|parsed| parsed.bytes == digest)
                .ok_or_else(|| invalid("descriptor changed between parsing and hashing"))?;
            let (key, digest) = match parsed.portable {
                Some(portable) => (PORTABLE_DESCRIPTOR.to_vec(), portable),
                None => (normalize_path(name.as_bytes())?, digest),
            };
            if hashes.insert(key, digest).is_some() {
                return Err(invalid(
                    "descriptor path collides with a covered layer file",
                ));
            }
        }
        layer_hash(&hashes)
    }

    fn covered_folder_entry(&self, relative: &[u8]) -> Option<LayerPath> {
        let lower = relative.to_ascii_lowercase();
        if let Some(path) = self.lookup.folders.get(lower.as_slice()) {
            return Some(path.to_vec());
        }
        if self.verifies() {
            if let Some(path) = self
                .lookup
                .folder_aliases
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .get(&lower)
            {
                return Some(path.clone());
            }
            #[cfg(windows)]
            {
                let text = std::str::from_utf8(relative).ok()?;
                let mut parent_folded = String::new();
                let mut resolved_ascii = Vec::with_capacity(relative.len());
                for part in text.split('/') {
                    let trimmed = part.trim_end_matches(['.', ' ']);
                    let part_folded = trimmed.to_lowercase();
                    let canonical = self
                        .lookup
                        .short_names
                        .get(&(parent_folded.clone(), part_folded))
                        .map(String::as_str)
                        .unwrap_or(trimmed);
                    if !resolved_ascii.is_empty() {
                        resolved_ascii.push(b'/');
                        parent_folded.push('/');
                    }
                    resolved_ascii.extend_from_slice(&canonical.as_bytes().to_ascii_lowercase());
                    parent_folded.push_str(&canonical.to_lowercase());
                }
                if let Some(path) = self.lookup.folders.get(resolved_ascii.as_slice()) {
                    return Some(path.to_vec());
                }
                if !parent_folded.is_ascii() {
                    return self
                        .lookup
                        .folders
                        .values()
                        .find(|path| {
                            std::str::from_utf8(path)
                                .is_ok_and(|existing| existing.to_lowercase() == parent_folded)
                        })
                        .map(|path| path.to_vec());
                }
            }
        }
        None
    }

    fn folder_lookup(&self, relative: &[u8], absent: bool) -> io::Result<Option<(LayerPath, OpenedFile)>> {
        let LayerSource::Folder(root) = &self.source else {
            return Err(invalid(format!("layer {} is not a folder", self.id)));
        };
        if !folder_opens(relative) {
            return Ok(None);
        }
        let Ok(text) = std::str::from_utf8(relative) else {
            return Ok(None);
        };
        #[cfg(windows)]
        let open = || folder_file(root, self.place.as_deref(), text);
        #[cfg(not(windows))]
        let open = || folder_file(root, text);
        let opened = match (!absent).then(open) {
            None => None,
            Some(Err(error)) if error.kind() == io::ErrorKind::NotFound => None,
            Some(opened) => Some(opened?),
        };
        let Some((file, path)) = opened else {
            return match self.verifies().then(|| self.covered_folder_entry(relative)).flatten() {
                Some(path) => Err(changed(&path)),
                None => Ok(None),
            };
        };
        let real = match path.strip_prefix(root) {
            Ok(real) => normalize_path(text_path(real)?.as_bytes())?,
            Err(_)
                if self.listed_as_game()
                    && !(self.verifies() && self.coverage.covered_path(relative)) =>
            {
                relative.to_vec()
            }
            Err(_) => {
                return Err(invalid(format!(
                    "folder file resolves outside its layer: {}",
                    path.display()
                )));
            }
        };
        if self.verifies() && self.coverage.covered_path(&real) {
            if self
                .lookup
                .folders
                .get(real.to_ascii_lowercase().as_slice())
                .map(AsRef::as_ref)
                != Some(real.as_slice())
            {
                return Err(changed(&real));
            }
            let lower = relative.to_ascii_lowercase();
            if self
                .lookup
                .folders
                .get(lower.as_slice())
                .map(AsRef::as_ref)
                != Some(real.as_slice())
            {
                self.lookup
                    .folder_aliases
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .insert(lower, real.clone());
            }
        }
        if self.fact_path(&real) {
            return Err(fact_alias(relative, &real));
        }
        Ok(Some((real, OpenedFile { file, real: path })))
    }

    fn verify(&self, relative: &[u8], digest: &[u8; 32]) -> io::Result<()> {
        match self.hashes.get(relative) {
            Some(known) if known == digest => Ok(()),
            None if !self.verifies() || !self.coverage.covered_path(relative) => Ok(()),
            _ => match (&self.source, folder_text(relative)) {
                (LayerSource::Folder(root), Ok(file)) => self.met(changed(relative), root.join(file)),
                (LayerSource::Folder(path) | LayerSource::Archive(path), _) => self.met(changed(relative), path.clone()),
            },
        }
    }

    fn verify_listed(&self, root: &Path, relative: &[u8], file: &File) -> io::Result<()> {
        if !self.hashes.is_empty() {
            return Ok(());
        }
        let listed = match &self.released {
            Some(released) => released.paths.position(relative).and_then(|at| released.marks[at]),
            None => self.files.get(relative).and_then(Member::mark),
        };
        match listed {
            Some(listed) if listed != mark(generation::Stamp::file(file)?.words()) => {
                self.met(changed(relative), root.to_owned())
            }
            _ => Ok(()),
        }
    }

    fn met(&self, change: io::Error, doubted: PathBuf) -> io::Result<()> {
        self.change.get_or_init(|| change.to_string());
        generation::doubt(doubted);
        if self.verifies() { Err(change) } else { Ok(()) }
    }

    fn verified_archive(&self) -> io::Result<(physfs_zip::Archive, physfs_zip::Mounted)> {
        let LayerSource::Archive(path) = &self.source else {
            return Err(invalid(format!("layer {} is not an archive", self.id)));
        };
        let unchanged = match generation::Stamp::existing(path) {
            Ok(stamp) => self.archive_stamp.as_ref().map_or(!self.verifies(), |held| *held == stamp),
            Err(_) => !self.verifies(),
        };
        if !unchanged {
            self.met(invalid(format!("archive changed since verification: {}", path.display())), path.clone())?;
        }
        let mut archive = physfs_zip::Archive::open(path)?;
        let mounted = archive.mount()?;
        if !self.verifies() {
            return Ok((archive, mounted));
        }
        let mut covered = 0;
        for entry in &mounted.entries {
            if entry.directory || !self.coverage.covered_path(&entry.name) {
                continue;
            }
            covered += 1;
            if self
                .files
                .get(entry.name.as_slice())
                .and_then(|member| member.archive_entry.as_ref())
                != Some(entry)
            {
                return Err(changed(&entry.name));
            }
        }
        if covered != self.files.len() {
            let gone = self
                .files
                .keys()
                .find(|name| !mounted.entries.iter().any(|entry| entry.name.as_slice() == name.as_ref()))
                .cloned()
                .unwrap_or_default();
            return Err(changed(&gone));
        }
        Ok((archive, mounted))
    }

    fn archive_open_observed(
        &self,
        request: &[u8],
        observed: &ReadObservation,
    ) -> ObservedResult<Option<ReadSuccess<Vec<u8>>>> {
        let (mut archive, mounted) = self.verified_archive()?;
        let Some((entry, password)) = mounted.lookup(request) else {
            return Ok(None);
        };
        if entry.symlink {
            return Err(unfollowed_link(request).into());
        }
        if self.fact_path(&entry.name) {
            return Err(fact_alias(request, &entry.name).into());
        }
        self.read_archive_entry(&mut archive, entry, password, request, observed)
    }

    fn read_archive_entry(
        &self,
        archive: &mut physfs_zip::Archive,
        entry: &physfs_zip::Entry,
        password: Option<&[u8]>,
        request: &[u8],
        observed: &ReadObservation,
    ) -> ObservedResult<Option<ReadSuccess<Vec<u8>>>> {
        let context = |error: io::Error| invalid(format!("{}: {error}", display(request)));
        if self.hashes.contains_key(&entry.name) || self.verifies() && self.files.contains_key(entry.name.as_slice()) {
            let record = record_digest_observed(archive, entry, observed)
                .map_err(|failure| failure.context(context))?;
            let digest = match &record {
                ReadSuccess::Untraced((digest, _, _))
                | ReadSuccess::Traced {
                    value: (digest, _, _),
                    ..
                } => *digest,
            };
            let record = record.verified(self.verify(&entry.name, &digest))?;
            return match record {
                ReadSuccess::Untraced((_, RecordBytes::Plain(bytes), _)) => {
                    if password.is_some() {
                        Ok(None)
                    } else {
                        io_counts::layer_digest(self, &entry.name, digest, bytes.len() as u64);
                        Ok(Some(ReadSuccess::Untraced(bytes)))
                    }
                }
                ReadSuccess::Traced {
                    value: (_, RecordBytes::Plain(bytes), _),
                    payload,
                } => {
                    if password.is_some() {
                        Ok(None)
                    } else {
                        io_counts::layer_digest(self, &entry.name, digest, bytes.len() as u64);
                        Ok(Some(ReadSuccess::Traced {
                            value: bytes,
                            payload,
                        }))
                    }
                }
                ReadSuccess::Untraced((_, RecordBytes::Stored(stored), _))
                | ReadSuccess::Traced {
                    value: (_, RecordBytes::Stored(stored), _),
                    ..
                } => {
                    if password.is_none() {
                        return Ok(None);
                    }
                    let bytes =
                        physfs_zip::decode_stored(entry, &stored, password, observed.enabled)
                            .map_err(|failure| failure.context(context))?;
                    Ok(bytes.map(|bytes| {
                        io_counts::layer_bytes(self, &entry.name, &bytes);
                        observed.bytes((), &bytes).map(|()| bytes)
                    }))
                }
            };
        }
        let bytes = archive
            .read_observed(entry, password, observed.enabled)
            .map_err(|failure| failure.context(context))?;
        Ok(bytes.map(|bytes| {
            io_counts::layer_bytes(self, &entry.name, &bytes);
            observed.bytes((), &bytes).map(|()| bytes)
        }))
    }

    fn archive_scan_entry(
        &self,
        request: &[u8],
        observed: &ReadObservation,
    ) -> ObservedResult<Option<OpenedArchive>> {
        let (mut archive, mounted) = self.verified_archive()?;
        match mounted.lookup(request) {
            Some((entry, _)) if entry.symlink => Err(unfollowed_link(request).into()),
            Some((entry, _)) if self.fact_path(&entry.name) => {
                Err(fact_alias(request, &entry.name).into())
            }
            Some((entry, password)) => {
                let opening = archive.opening(entry)?;
                if self.verifies()
                    && self.files.contains_key(entry.name.as_slice())
                    && self
                        .lookup
                        .archive
                        .as_ref()
                        .map(|index| index.opening(&entry.name))
                        != Some(opening.as_ref())
                {
                    return Err(changed(&entry.name).into());
                }
                if opening.is_some_and(|opening| opening.opens(password)) {
                    return Ok(Some(OpenedArchive {
                        archive,
                        entry: entry.clone(),
                        password: password.map(<[u8]>::to_vec),
                    }));
                }
                if self.verifies() && self.files.contains_key(entry.name.as_slice()) {
                    match self.read_archive_entry(&mut archive, entry, password, request, observed)?
                    {
                        Some(bytes) => return bytes.verified(Err(changed(request))).map(|_| None),
                        None => return Ok(None),
                    }
                }
                Ok(None)
            }
            None => Ok(None),
        }
    }

    fn archive_exists(&self, request: &[u8]) -> io::Result<bool> {
        let (mut archive, mounted) = self.verified_archive()?;
        match mounted.lookup(request) {
            Some((entry, _)) if entry.symlink => Err(unfollowed_link(request)),
            Some((entry, _)) if self.fact_path(&entry.name) => {
                Err(fact_alias(request, &entry.name))
            }
            Some((entry, password)) => {
                let opening = archive.opening(entry)?;
                if self.verifies()
                    && self.files.contains_key(entry.name.as_slice())
                    && self
                        .lookup
                        .archive
                        .as_ref()
                        .map(|index| index.opening(&entry.name))
                        != Some(opening.as_ref())
                {
                    return Err(changed(&entry.name));
                }
                Ok(opening.is_some_and(|opening| opening.opens(password)))
            }
            None => Ok(false),
        }
    }

    fn record_name<'a>(&'a self, request: &'a [u8]) -> &'a [u8] {
        self.lookup
            .archive
            .as_ref()
            .and_then(|archive| archive.mounted.lookup(request))
            .map_or(request, |(entry, _)| entry.name.as_slice())
    }

    fn reaches_link(&self, request: &[u8]) -> bool {
        self.lookup
            .archive
            .as_ref()
            .and_then(|archive| archive.mounted.lookup(request))
            .is_some_and(|(entry, _)| entry.symlink)
    }

    fn verify_miss(&self, relative: &[u8], observed: &mut ReadObservation) -> ObservedResult<()> {
        if !self.verifies() {
            return Ok(());
        }
        match &self.source {
            LayerSource::Archive(_) => match self.archive_open_observed(relative, observed)? {
                Some(bytes) => bytes.verified(Err(changed(relative))).map(|_| ()),
                None => Ok(()),
            },
            LayerSource::Folder(_) => {
                if let Some((real, _)) = self.folder_lookup(relative, false)?
                    && self.coverage.covered_path(&real)
                {
                    return Err(changed(&real).into());
                }
                Ok(())
            }
        }
    }

    fn verify_miss_probe(&self, relative: &[u8]) -> io::Result<()> {
        if !self.verifies() {
            return Ok(());
        }
        match &self.source {
            LayerSource::Archive(_) => {
                if self.archive_exists(relative)? {
                    return Err(changed(relative));
                }
                Ok(())
            }
            LayerSource::Folder(_) => {
                if let Some((real, _)) = self.folder_lookup(relative, false)?
                    && self.coverage.covered_path(&real)
                {
                    return Err(changed(&real));
                }
                Ok(())
            }
        }
    }
}

fn fact_class(path: &[u8]) -> bool {
    CoveragePolicy::default().covered_path(path)
}

fn fact_class_lower(lower: &[u8]) -> bool {
    CoveragePolicy::default().covered_path_lower(lower)
}

fn lists_facts(prefix: &[u8], suffixes: &[String]) -> bool {
    let lower = prefix.to_ascii_lowercase();
    fact_class(&lower)
        || lower.is_empty()
        || ((lower == b"gfx"
            || below(&lower, b"gfx")
            || lower == b"gfx/"
            || lower.starts_with(b"gfx/"))
            && (suffixes.is_empty()
                || suffixes.iter().any(|suffix| {
                    [".gfx", ".asset", ".txt"]
                        .iter()
                        .any(|fact| fact.ends_with(suffix.as_str()) || suffix.ends_with(fact))
                })))
}

fn unproven(path: &[u8], coverage: CoveragePolicy) -> io::Error {
    invalid(format!(
        "{} is a game fact this recording's content identity (coverage policy {}) never hashed, so it is withheld",
        display(path),
        coverage.0
    ))
}

fn fact_alias(request: &[u8], fact: &[u8]) -> io::Error {
    invalid(format!(
        "{} names the recorded game fact {} by another spelling, which playback does not read from the installed game",
        display(request),
        display(fact)
    ))
}

fn changed(relative: &[u8]) -> io::Error {
    invalid(format!(
        "content file changed since verification: {}",
        display(relative)
    ))
}

fn unfollowed_link(relative: &[u8]) -> io::Error {
    invalid(format!(
        "{} is a symbolic link record, which the port does not follow to the member it names",
        display(relative)
    ))
}

fn folder_text(relative: &[u8]) -> io::Result<&str> {
    std::str::from_utf8(relative).map_err(|_| invalid("folder layer path is not UTF-8"))
}

pub fn open_request(layers: &ResolvedLayers, path: &[u8]) -> io::Result<Option<Bytes>> {
    match layers.read_path(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn not_found(relative: &[u8]) -> io::Error {
    io::Error::new(io::ErrorKind::NotFound, display(relative))
}

impl ResolvedLayers {
    pub fn tracing_reads(&self) -> bool {
        self.read_trace.is_some()
    }

    pub fn with_read_trace(
        &self,
        trace: std::sync::Arc<dyn Fn(ContentRead) + Send + Sync>,
    ) -> Self {
        Self {
            read_trace: Some(ReadTrace::new(
                trace,
                String::new(),
                self.read_trace
                    .as_ref()
                    .and_then(|trace| trace.product.clone()),
            )),
            derived: Default::default(),

            ..self.clone()
        }
    }

    pub fn with_own_store(&self) -> Self {
        let own = |layers: &Arc<Self>| Arc::new(layers.with_own_store());
        Self {
            derived: Default::default(),
            recorded_projection: Default::default(),
            presentation: self.presentation.as_ref().map(own),
            presentation_defines: self.presentation_defines.as_ref().map(own),
            ..self.clone()
        }
    }

    pub fn with_read_purpose(&self, purpose: impl Into<String>) -> Self {
        let Some(trace) = &self.read_trace else {
            return self.clone();
        };
        let mut layers = self.with_read_trace(trace.callback.clone());
        layers.read_trace.as_mut().expect("traced clone").purpose = purpose.into();
        layers
    }

    fn observation(&self) -> ReadObservation {
        ReadObservation {
            enabled: self.tracing_reads(),
            ..Default::default()
        }
    }

    fn finish_read<T>(
        &self,
        path: &[u8],
        observed: ReadObservation,
        result: ObservedResult<ReadSuccess<T>>,
    ) -> io::Result<T> {
        match result {
            Ok(ReadSuccess::Untraced(value)) => Ok(value),
            Ok(ReadSuccess::Traced { value, payload }) => {
                self.trace_read(
                    path,
                    observed.layer,
                    ReadOutcome::Bytes {
                        length: payload.length,
                        digest: payload.digest,
                    },
                );
                Ok(value)
            }
            Err(failure) => {
                if self.tracing_reads() {
                    self.trace_read(path, observed.layer, failure.outcome());
                }
                Err(failure.error)
            }
        }
    }

    fn trace_read(&self, path: &[u8], layer: Option<usize>, outcome: ReadOutcome) {
        if let Some(trace) = &self.read_trace {
            (trace.callback)(ContentRead {
                path: path.to_vec(),
                purpose: trace.purpose.clone(),
                layer,
                outcome,
            });
        }
    }


    pub fn is_loading(&self) -> bool {
        self.generation.is_loading()
    }

    pub fn unproven_layer(&self, index: usize) -> Option<&str> {
        self.layers.get(index)?.unproven.as_deref()
    }

    pub fn unproven_paths(&self) -> Vec<(LayerPath, usize)> {
        let mut paths = Vec::new();
        for (index, layer) in self.layers.iter().enumerate() {
            if layer.unproven.is_some() {
                paths.extend(layer.listed_keys().filter(|path| layer.unproven_fact(path).is_some()).map(|path| (path.to_vec(), index)));
            }
        }
        paths
    }

    pub fn read_unproven(&self, index: usize, relative: &[u8]) -> io::Result<Vec<u8>> {
        let layer = self
            .layers
            .get(index)
            .filter(|layer| layer.unproven.is_some())
            .ok_or_else(|| invalid("not a layer the game did not prove"))?;
        Self::read_in(layer, relative)
    }

    pub fn read_copy(&self, index: usize, relative: &[u8]) -> io::Result<Vec<u8>> {
        Self::read_in(self.layers.get(index).ok_or_else(|| invalid("no such layer"))?, relative)
    }

    fn read_in(layer: &ResolvedLayer, relative: &[u8]) -> io::Result<Vec<u8>> {
        match (&layer.facts, &layer.source) {
            (Some(facts), _) if !facts.pack.is_install_backed() => {
                let (_, file) = facts.layer().find(relative)?.ok_or_else(|| not_found(relative))?;
                facts.pack.read_payload(file).map(|(bytes, _)| bytes)
            }
            (_, LayerSource::Folder(root)) => {
                let mut file = opened_file(root, folder_text(relative)?)?;
                let mut bytes = Vec::new();
                layer
                    .verify_listed(root, relative, &file)
                    .and_then(|()| file.read_to_end(&mut bytes))
                    .and_then(|_| layer.verify(relative, &Sha256::digest(&bytes).into()))?;
                Ok(bytes)
            }
            _ => facts::read_layer_file(layer, relative),
        }
    }

    pub fn as_loaded(&self, loaded: &replay_identity::Loaded) -> io::Result<Self> {
        let mut followed = self.clone();
        followed.follow(loaded)?;
        followed.finish()?;
        Ok(followed)
    }

    fn follow(&mut self, loaded: &replay_identity::Loaded) -> io::Result<Vec<String>> {
        let mut notes = Vec::new();
        let named = |layer: &ResolvedLayer| format!("{} {}", if layer.role == LayerRole::Dlc { "DLC" } else { "mod" }, layer.display_name().unwrap_or(&layer.id));
        let band = |layer: &ResolvedLayer| match layer.role {
            LayerRole::Dlc => Some(true),
            LayerRole::Mod => Some(false),
            _ => None,
        };
        self.layers.retain(|layer| {
            let absent = band(layer).is_some_and(|dlc| loaded.absent(dlc, &layer.id));
            if absent {
                notes.push(format!("{} was not loaded by the game, so its files are left out, as the game left them out", named(layer)));
            }
            !absent
        });
        for dlc in [true, false] {
            let order = if dlc { &loaded.order.dlc } else { &loaded.order.mods };
            if order.is_empty() {
                continue;
            }
            let slots: Vec<usize> = (0..self.layers.len()).filter(|at| band(&self.layers[*at]) == Some(dlc)).collect();
            let mut ranked = Vec::with_capacity(slots.len());
            for &at in &slots {
                let id = &self.layers[at].id;
                let rank = order.iter().position(|held| if dlc { held == id } else { same_mod_id(held, id) }).ok_or_else(|| {
                    invalid(format!("the game's mount order does not name {} {id}", if dlc { "DLC" } else { "mod" }))
                })?;
                ranked.push((rank, at));
            }
            ranked.sort_unstable();
            let mut taken: Vec<Option<ResolvedLayer>> = std::mem::take(&mut self.layers).into_iter().map(Some).collect();
            let moved: Vec<ResolvedLayer> = ranked.iter().map(|(_, at)| taken[*at].take().expect("each layer is ranked once")).collect();
            for (slot, layer) in slots.iter().zip(moved) {
                taken[*slot] = Some(layer);
            }
            self.layers = taken.into_iter().map(|layer| layer.expect("each slot is filled")).collect();
            if ranked.iter().zip(&slots).any(|((_, from), to)| from != to) {
                notes.push(format!("{} follow the order the game mounted them in", if dlc { "DLC" } else { "Mods" }));
            }
        }
        for layer in &mut self.layers {
            let unproven = band(layer).is_some_and(|dlc| loaded.unproven(dlc, &layer.id));
            if unproven && layer.facts.as_ref().is_none_or(|facts| facts.layer().withheld().is_none()) {
                let why = if band(layer).is_some_and(|dlc| loaded.shadowed(dlc, &layer.id)) { UNPROVEN_AFTER_PACKING } else { UNPROVEN_LAYER };
                layer.unproven = Some(Arc::from(why));
                notes.push(format!("Game facts that {} carries are withheld: {why}", named(layer)));
            }
        }
        Ok(notes)
    }

    pub fn release_caches(&self) {
        self.derived
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .values
            .clear();
        self.generation.release_all();
        for layer in &self.layers {
            if let Some(facts) = &layer.facts {
                facts.pack.clear_kept();
            }
        }
        if let Some(presentation) = &self.presentation {
            presentation.release_caches();
        }
        if let Some(defines) = &self.presentation_defines {
            defines.release_caches();
        }
        if let Some(Ok(recorded)) = self.recorded_projection.get() {
            recorded.release_caches();
        }
    }

    pub fn derived<T: Default + Send + Sync + 'static>(&self) -> std::sync::Arc<T> {
        let mut derived = self
            .derived
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if derived.context != Some(self.context)
            || derived.roster.len() != self.layers.len()
            || !derived.roster.iter().eq(self.layers.iter().map(|layer| &layer.id))
        {
            derived.context = Some(self.context);
            derived.roster = self.layers.iter().map(|layer| layer.id.clone()).collect();
            derived.values.clear();
        }
        std::sync::Arc::clone(
            derived
                .values
                .entry(std::any::TypeId::of::<T>())
                .or_insert_with(|| std::sync::Arc::new(T::default())),
        )
        .downcast::<T>()
        .expect("cache type owns its entry")
    }

    pub fn product<T: Send + Sync + 'static>(
        &self,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        self.product_at(
            graph::Key {
                context: self.product_context(),
                parser,
                schema,
                parameters: parameters.to_vec(),
            },
            None,
            build,
        )
    }

    pub fn compatible_product<T: Send + Sync + 'static>(
        &self, parser: &'static str, schema: u32, parameters: &[u8],
        matches: impl Fn(&T) -> bool, build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        let _select = self.generation.product_selection.lock().unwrap_or_else(|error| error.into_inner());
        let key = graph::Key { context: self.product_context(), parser, schema, parameters: parameters.to_vec() };
        let held = self.generation.matching_product(&key, matches);
        let selected = held.as_ref().map_or(key, |(key, _)| key.clone());
        self.product_at(selected, None, build)
    }

    pub fn file_product<T: Send + Sync + 'static>(
        &self,
        path: &[u8],
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        build: impl FnOnce(&Bytes) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        let normalized = sanitize(path).ok_or_else(|| not_found(path))?;
        let path = normalized.as_slice();
        let resolved = match self.resolved_file(path, true) {
            Ok(resolved) => resolved,
            Err(error) => {
                self.note_uncovered_attempt(path, None);
                self.trace_read(path, None, ReadFailure::from(io::Error::new(error.kind(), error.to_string())).outcome());
                return Err(error);
            }
        };
        let Some(file) = resolved.as_ref().as_ref() else {
            self.note_uncovered_attempt(path, None);
            let error = not_found(path);
            self.trace_read(path, None, ReadFailure::from(io::Error::new(error.kind(), error.to_string())).outcome());
            return Err(error);
        };
        let _release = ReleaseHandles(file);
        let mut key_parameters = (file.path.len() as u64).to_le_bytes().to_vec();
        key_parameters.extend_from_slice(&file.path);
        key_parameters.push(u8::from(file.fact.is_some()));
        if let Some(fact) = file.fact {
            key_parameters.extend_from_slice(&fact.to_le_bytes());
        }
        key_parameters.extend_from_slice(parameters);
        self.product_at(
            graph::Key {
                context: self.layer_context(file.layer),
                parser,
                schema,
                parameters: key_parameters,
            },
            Some(file.layer),
            |reader| build(&reader.shared_read_in(path, true, Some(file))?),
        )
    }

    fn product_at<T: Send + Sync + 'static>(
        &self,
        key: graph::Key,
        file_layer: Option<usize>,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        let (product, built) = self.product_entry(key, file_layer, build)?;
        self.credit_product(&product, built, file_layer);
        product.value()
    }

    fn credit_product(&self, product: &graph::Product, built: bool, file_layer: Option<usize>) {
        if !built {
            for read in &product.reads {
                self.trace_read(&read.path, file_layer.or(read.layer), read.outcome.clone());
            }
        }
        if built {
            product.diagnostics.credit();
        } else {
            product.diagnostics.credit_to(self);
        }
    }

    fn product_entry<T: Send + Sync + 'static>(
        &self,
        key: graph::Key,
        file_layer: Option<usize>,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<(Arc<graph::Product>, bool)> {
        self.product_entry_with_retry(key, file_layer, true, build)
    }

    fn product_entry_with_retry<T: Send + Sync + 'static>(
        &self,
        key: graph::Key,
        file_layer: Option<usize>,
        retry_errors: bool,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<(Arc<graph::Product>, bool)> {
        let parent = self
            .read_trace
            .as_ref()
            .and_then(|trace| trace.product.as_ref());
        let (product, built) = self.generation.product_with_retry(key, parent, retry_errors, |node| {
            let reads = Arc::new(std::sync::Mutex::new(Vec::new()));
            let kept = Arc::clone(&reads);
            let original = self.read_trace.clone();
            let mut reader = self.clone();
            reader.read_trace = Some(ReadTrace::new(
                Arc::new(move |read: ContentRead| {
                    let mut witness = read.clone();
                    if file_layer.is_some() {
                        witness.layer = None;
                    }
                    kept.lock()
                        .unwrap_or_else(|error| error.into_inner())
                        .push(witness);
                    if let Some(trace) = &original {
                        (trace.callback)(read);
                    }
                }),
                self.read_trace
                    .as_ref()
                    .map_or_else(String::new, |trace| trace.purpose.clone()),
                Some(Arc::clone(node)),
            ));
            let (value, diagnostics) = diagnostics::capture(|| build(&reader));
            let reads =
                std::mem::take(&mut *reads.lock().unwrap_or_else(|error| error.into_inner()));
            (value, reads, diagnostics)
        })?;
        Ok((product, built))
    }


    pub fn retained_product<T: Send + Sync + 'static>(
        &self,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        self.retained_product_with_errors(parser, schema, parameters, false, build)
    }

    pub fn retained_product_with_errors<T: Send + Sync + 'static>(
        &self,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        cache_errors: bool,
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        let cache = self.derived::<RetainedProducts>();
        let cell = Arc::clone(
            cache.values.lock().unwrap_or_else(|error| error.into_inner())
                .entry((parser, schema, parameters.to_vec())).or_default(),
        );
        let mut kept = cell.lock().unwrap_or_else(|error| error.into_inner());
        let (product, built, from_holder, first_credit) = match kept.as_ref() {
            Some(product) => {
                let product = Arc::clone(product);
                let first_credit = self
                    .read_trace
                    .as_ref()
                    .is_some_and(|trace| trace.credit_once(&product));
                (product, false, true, first_credit)
            }
            None => {
                let (product, built) = self.product_entry_with_retry(
                    graph::Key {
                        context: self.context,
                        parser,
                        schema,
                        parameters: parameters.to_vec(),
                    },
                    None,
                    !cache_errors,
                    build,
                )?;
                if cache_errors || product.successful() {
                    *kept = Some(Arc::clone(&product));
                }
                let first_credit = self
                    .read_trace
                    .as_ref()
                    .is_some_and(|trace| trace.credit_once(&product));
                (product, built, false, first_credit)
            }
        };
        drop(kept);
        if let Some(parent) = self.read_trace.as_ref().and_then(|trace| trace.product.as_ref()) {
            self.generation.depends(parent, &product)?;
        }
        if from_holder && !first_credit {
            product.diagnostics.credit_to(self);
        } else {
            self.credit_product(&product, built, None);
        }
        product.value()
    }

    pub fn retained_recorded_product<T: Send + Sync + 'static>(
        &self,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        let reader = self.recorded_or_self()?;
        reader.retained_product(parser, schema, parameters, build)
    }

    pub fn recorded_or_self(&self) -> io::Result<ResolvedLayers> {
        Ok(self.project_recorded()?.unwrap_or_else(|| self.clone()))
    }

    pub fn recorded_product<T: Send + Sync + 'static>(
        &self,
        parser: &'static str,
        schema: u32,
        parameters: &[u8],
        build: impl FnOnce(&Self) -> io::Result<T>,
    ) -> io::Result<Arc<T>> {
        let reader = if self.shows_visual_mods() {
            self.project_recorded()?.ok_or_else(|| {
                invalid("the recorded content stack cannot be projected below the visual mods")
            })?
        } else {
            self.clone()
        };
        reader.product(parser, schema, parameters, build)
    }

    pub fn reads_visual_defines(&self) -> bool {
        self.defines_visible
    }


    pub fn content_counts(&self) -> graph::Counts {
        self.generation.snapshot()
    }

    pub fn generation_is_current(&self) -> bool {
        !self
            .generation
            .stale
            .load(std::sync::atomic::Ordering::Acquire)
    }

    fn changes(&self) -> Vec<Arc<std::sync::OnceLock<String>>> {
        let shown = [&self.presentation, &self.presentation_defines].into_iter().flatten().flat_map(|layers| layers.changes());
        self.layers.iter().map(|layer| Arc::clone(&layer.change)).chain(shown).collect()
    }

    pub fn standing(&self) -> crate::disk_cache::Standing {
        crate::disk_cache::Standing {
            changes: self.changes(),
            stale: Arc::clone(&self.generation.stale),
            load: self.generation.open_load().map(|load| Arc::clone(&load.staged)),
            in_use: self.saved().and_then(|saved| saved.in_use()),
        }
    }

    pub fn validate_generation(&self) -> io::Result<()> {
        self.validate_generation_in(true)
    }

    pub fn admit_generation(&self) -> io::Result<()> {
        self.validate_generation_in(false)
    }


    pub fn is_unsound(&self) -> bool {
        self.generation.is_unsound() || self.changes().iter().any(|change| change.get().is_some())
    }

    pub fn watch_folders(&self) -> FoldersSeen {
        self.generation.arm_watches();
        FoldersSeen(self.generation.changes.seen())
    }

    pub fn folders_may_have_changed_since(&self, seen: &FoldersSeen) -> bool {
        self.generation.changes.may_have_changed_since(seen.0)
    }

    pub fn is_generation_scoped(&self) -> bool {
        self.generation.is_scoped()
    }

    fn validate_generation_in(&self, force: bool) -> io::Result<()> {
        let load = self.generation.open_load();
        if load.as_ref().is_some_and(|load| load.takes_files_as_they_stand()) {
            return Ok(());
        }
        if let Some(change) = self.changes().iter().find_map(|change| change.get()) {
            return Err(invalid(change.as_str()));
        }
        if !self.generation_is_current() {
            return Err(invalid("content generation needs to be refreshed"));
        }
        self.generation.validate(force)?;
        load.map_or(Ok(()), |load| load.settle()).inspect_err(|_| self.generation.stale.store(true, Ordering::Release))
    }

    pub fn enter_generation(&self) -> Generation {
        Generation::attach(Arc::clone(&self.generation))
    }

    pub fn enter_load(&mut self) -> LoadGuard {
        self.enter(listed::Load::settled())
    }

    pub fn enter_load_as_it_stands(&mut self) -> LoadGuard {
        self.save_nowhere();
        self.enter(listed::Load::as_it_stands())
    }

    pub fn end_load(&self) -> io::Result<()> {
        self.admit_generation()?;
        if let Some(load) = self.generation.load.as_ref().filter(|load| !load.takes_files_as_they_stand()) {
            crate::stop::check()?;
            load.staged.keep();
        }
        Ok(())
    }

    fn enter(&mut self, load: listed::Load) -> LoadGuard {
        let load = Arc::new(load);
        self.bind(&load);
        LoadGuard { load, _generation: self.enter_generation() }
    }

    fn bind(&mut self, load: &Arc<listed::Load>) {
        self.generation = Arc::new(self.generation.shared(Some(Arc::clone(load))));
        self.recorded_projection = Default::default();
        self.each_shown(|shown| shown.bind(load));
    }

    fn save_nowhere(&mut self) {
        self.cache_dir = Arc::new(std::sync::Mutex::new(SavingPlace::Off));
        self.each_shown(Self::save_nowhere);
    }

    fn each_shown(&mut self, change: impl Fn(&mut Self)) {
        for shown in [&mut self.presentation, &mut self.presentation_defines].into_iter().flatten() {
            change(Arc::make_mut(shown));
        }
    }

    fn save_in(&self, place: SavingPlace) {
        for layers in [&self.presentation, &self.presentation_defines].into_iter().flatten() {
            layers.save_in(place.clone());
        }
        *self.cache_dir.lock().unwrap_or_else(|error| error.into_inner()) = place;
    }

    fn saving_place(&self) -> SavingPlace {
        self.cache_dir.lock().unwrap_or_else(|error| error.into_inner()).clone()
    }

    pub fn saved(&self) -> Option<crate::saved::SavedIn> {
        match self.saving_place() {
            SavingPlace::In(_, saved) if self.context != [0; 32] => Some(saved),
            _ => None,
        }
    }

    pub fn saved_in(&self, cache_dir: &Path) -> Option<crate::saved::SavedIn> {
        match self.saving_place() {
            SavingPlace::Off => None,
            SavingPlace::In(dir, saved) if dir == cache_dir => Some(saved),
            _ => self.place_in(cache_dir),
        }
    }

    fn place_in(&self, cache_dir: &Path) -> Option<crate::saved::SavedIn> {
        let own = || self.layers.iter().filter(|layer| layer.overlay.is_none());
        let recorded = own().find_map(|layer| layer.facts.as_ref()).map(|facts| {
            let mut stack = blake3::Hasher::new();
            stack.update(&facts.pack.fingerprint());
            for layer in own() {
                stack.update(&[layer.role.byte()]);
                let unproven = layer.unproven.as_deref().filter(|why| [UNPROVEN_LAYER, UNPROVEN_AFTER_PACKING].contains(why));
                for text in [&*layer.id, unproven.unwrap_or_default()] {
                    stack.update(&(text.len() as u64).to_le_bytes());
                    stack.update(text.as_bytes());
                }
            }
            *stack.finalize().as_bytes()
        });
        let installed = own().any(|layer| layer.art_unmounted.is_none()).then(|| {
            let mut files = blake3::Hasher::new();
            for layer in own() {
                files.update(&[layer.role.byte()]);
                files.update(&layer.content_digest);
            }
            let game = own().find(|layer| layer.role == LayerRole::Vanilla && layer.art_unmounted.is_none()).and_then(|layer| match &layer.source {
                LayerSource::Folder(root) => Some(*blake3::hash(root.as_os_str().as_encoded_bytes()).as_bytes()),
                LayerSource::Archive(_) => None,
            });
            crate::saved::InstalledFiles { digest: *files.finalize().as_bytes(), game }
        });
        crate::saved::SavedIn::of(cache_dir, recorded, installed.as_ref())
    }

    pub fn loading(&self) -> Loading {
        let packs: Vec<Arc<facts::Pack>> = self
            .layers
            .iter()
            .filter_map(|layer| layer.facts.as_ref().map(|facts| Arc::clone(&facts.pack)))
            .collect();
        for pack in &packs {
            pack.acquire_loading();
        }
        Loading::with_packs(Arc::clone(&self.generation), packs)
    }

    pub fn release_parsers(&self, parsers: &[&str]) {
        self.generation.release_parsers(parsers);
    }

    fn find_in_folder(
        &self,
        layer: &ResolvedLayer,
        root: &Path,
        relative: &[u8],
        asked: Option<listed::Asked<'_>>,
    ) -> io::Result<Option<(LayerPath, OpenedFile)>> {
        let (graph, inventory) = (&self.generation, &layer.inventory_witnesses);
        let lacks = asked.map(|asked| asked.lacking(graph, root, inventory)).transpose()?.flatten();
        if lacks.is_none() && let Ok(relative) = std::str::from_utf8(relative) {
            let parent = root.join(Path::new(relative).parent().unwrap_or_else(|| Path::new("")));
            graph.witnesses.adopt(&parent, inventory, || generation::Stamp::path(&parent))?;
        }
        layer.folder_lookup(relative, lacks == Some(true))
    }

    fn product_context(&self) -> [u8; 32] {
        self.context
    }

    pub fn recorded_language(&self) -> Option<&str> {
        self.layers
            .iter()
            .find_map(|layer| layer.facts.as_ref())
            .filter(|facts| {
                facts
                    .pack
                    .layers
                    .iter()
                    .any(|layer| layer.withheld().is_none())
            })
            .map(|facts| facts.pack.language_name())
    }

    pub fn covered(&self, path: &str) -> bool {
        self.covered_path(path.as_bytes())
    }

    pub fn covered_path(&self, path: &[u8]) -> bool {
        self.coverage.covered_path(path)
    }

    pub fn base_only(&self) -> io::Result<Self> {
        let layer = self
            .layers
            .first()
            .ok_or_else(|| invalid("Content source audit: no recorded base game layer"))?;
        let mut base = Self {
            generation: Arc::clone(&self.generation),
            coverage: self.coverage,
            layers: vec![layer.clone()],
            ..Self::default()
        };
        base.finish()?;
        Ok(base)
    }

    fn finish(&mut self) -> io::Result<()> {
        for layer in &self.layers {
            self.generation.inventory(&layer.inventory_witnesses);
            if layer.art_unmounted.is_none() {
                match &layer.source {
                    LayerSource::Folder(root) => self.generation.watch_root(root, true),
                    LayerSource::Archive(path) => {
                        if let Some(parent) = path.parent() {
                            self.generation.watch_root(parent, true);
                        }
                    }
                }
            }
            if let Some(path) = &layer.descriptor {
                if let Some(parent) = path.parent() {
                    self.generation.watch_root(parent, true);
                }
            }
        }
        fn field(hash: &mut blake3::Hasher, value: &[u8]) {
            hash.update(&(value.len() as u64).to_le_bytes());
            hash.update(value);
        }
        let mut context = blake3::Hasher::new();
        context.update(b"content-generation-stack/v3");
        context.update(&self.coverage.0.to_le_bytes());
        context.update(&[u8::from(self.defines_visible)]);
        if self.aircraft_catalogue_scope {
            context.update(b"installed-aircraft-catalogue");
        }
        if self.layers.iter().any(|layer| layer.overlay.is_some()) {
            context.update(b"visual-mods-show-presentation-files/v2");
        }
        if self.layers.iter().any(|layer| !layer.replace_paths.is_empty()) {
            context.update(b"replace-path-hides-direct-children/v1");
            if let Some(facts) = self.layers.iter().find_map(|layer| layer.facts.as_ref()) {
                context.update(&facts.pack.fingerprint());
            }
        }
        let digests = crate::parallel::map(&self.layers, |layer| {
            let mut hash = blake3::Hasher::new();
            hash.update(b"resolved-layer-content/v3");
            field(&mut hash, layer.id.as_bytes());
            field(&mut hash, format!("{:?}", layer.source).as_bytes());
            hash.update(&[u8::from(layer.verifies())]);
            if let Some(facts) = &layer.facts {
                let recorded = facts.layer();
                hash.update(&recorded.hash);
                hash.update(&[u8::from(recorded.archive), u8::from(recorded.withheld().is_some())]);
                if let Some(reason) = recorded.withheld() {
                    field(&mut hash, reason.as_bytes());
                }

                if let Some(dlc_name) = &recorded.dlc_name {
                    field(&mut hash, dlc_name.as_bytes());
                }
            }
            if let Some(reason) = &layer.unproven {
                hash.update(b"unproven");
                field(&mut hash, reason.as_bytes());
            }
            if let Some(reason) = &layer.art_unmounted {
                hash.update(&[1]);
                field(&mut hash, reason.as_bytes());
            } else {
                hash.update(&[0]);
            }
            if let Some(stamp) = &layer.archive_stamp {
                for word in stamp.words() {
                    hash.update(&word.to_le_bytes());
                }
            }
            for (path, digest) in layer.hashes.iter() {
                field(&mut hash, path);
                hash.update(digest);
            }
            for (path, member) in layer.files.iter() {
                field(&mut hash, path);
                hash.update(&member.size.to_le_bytes());
                if layer.hashes.is_empty() {
                    hash.update(&member.modified.to_le_bytes());
                    if let Some([_, _, _, changed]) = member.own {
                        hash.update(&changed.to_le_bytes());
                    }
                }
            }
            *hash.finalize().as_bytes()
        });
        for (layer, digest) in self.layers.iter_mut().zip(digests) {
            layer.content_digest = digest;
            context.update(&[layer.role.byte()]);
            context.update(&layer.content_digest);
            for path in &layer.replace_paths {
                field(&mut context, path);
            }
        }
        let context = *context.finalize().as_bytes();
        if self.context != context {
            self.derived = Default::default();
            self.recorded_projection = Default::default();
        }
        self.context = context;
        let defines_visible = self.defines_visible;
        let aircraft_catalogue_scope = self.aircraft_catalogue_scope;
        let sees = |lower: &[u8]| {
            (aircraft_catalogue_scope && aircraft_catalogue_path(lower))
                || overlay_sees(defines_visible, lower)
        };
        let all = |_: &[u8]| true;
        let est: usize = self
            .layers
            .iter()
            .map(|l| l.inventory_paths.as_ref().map_or(l.files.len(), |p| p.ends.len()))
            .max()
            .unwrap_or(0);
        let mut effective = HashMap::with_capacity(est);
        for (index, layer) in self.layers.iter().enumerate() {
            if layer.coverage != self.coverage {
                return Err(invalid("content layers use different coverage policies"));
            }
            apply_overlay(
                &mut effective,
                index,
                layer.exact_names(),
                layer.listed_keys(),
                &layer.replace_paths,
                if layer.overlay.is_some() {
                    Some(&sees as Sees<'_>)
                } else if layer.facts.is_some() {
                    Some(&all as Sees<'_>)
                } else {
                    None
                },
            )?;
        }
        effective.retain(|path, file| self.layers[file.layer].unproven_fact(path).is_none());
        self.effective = Arc::new(EffectiveList::from_map(effective));
        Ok(())
    }

    #[cfg(any(feature = "test-support", feature = "layer-fixtures"))]
    pub fn from_folders(folders: &[(&Path, &[&str])]) -> io::Result<Self> {
        let (mut cache, mut stats) = (HashCache::default(), HashStats::default());
        let mut layers = Self { coverage: CoveragePolicy::default(), ..Self::default() };
        for (index, (root, replace_paths)) in folders.iter().enumerate() {
            let source = if root.is_file()
                && root
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
            {
                LayerSource::Archive(root.to_path_buf())
            } else {
                LayerSource::Folder(root.to_path_buf())
            };
            let mut layer = ResolvedLayer {
                replace_paths: replace_paths
                    .iter()
                    .map(|path| replace_path(path.as_bytes()))
                    .collect::<io::Result<_>>()?,
                ..ResolvedLayer::new(LayerRole::Mod, format!("test{index}"), source, layers.coverage)
            };
            layer.inventory()?;
            layer.hash(&mut cache, &mut stats)?;
            layers.layers.push(layer);
        }
        layers.finish()?;
    for layer in &mut layers.layers {
        layer.release_files();
    }
        Ok(layers)
    }

    pub fn paths(&self) -> io::Result<impl Iterator<Item = &[u8]>> {
        self.refuse_listing(b"", &[])?;
        Ok(self.effective.paths())
    }

    pub fn effective_paths(&self) -> io::Result<impl Iterator<Item = (&[u8], usize)>> {
        self.refuse_listing(b"", &[])?;
        Ok(self.effective.values())
    }

    pub fn art_paths(&self) -> impl Iterator<Item = &[u8]> {
        let pack = self
            .layers
            .iter()
            .find_map(|layer| layer.facts.as_ref())
            .map(|facts| Arc::clone(&facts.pack));
        self.effective
            .paths()
            .filter(move |path| {
                pack.as_ref()
                    .is_none_or(|pack| !fact_class(path) || pack.is_art(path))
            })
    }

    fn refuse_listing(&self, prefix: &[u8], suffixes: &[String]) -> io::Result<()> {
        match self
            .layers
            .iter()
            .find_map(|layer| layer.fact_listing_refusal(prefix, suffixes))
        {
            Some(refusal) => Err(refusal),
            None => Ok(()),
        }
    }

    pub fn dlc_names(&self) -> io::Result<BTreeSet<String>> {
        let mut names = BTreeSet::new();
        for layer in &self.layers {
            names.extend(layer.dlc_name()?);
        }
        Ok(names)
    }

    pub fn listed_layer_paths(&self, prefix: &[u8]) -> io::Result<BTreeSet<LayerPath>> {
        self.product("covered file listing", 1, prefix, |reader| {
            reader.watch_listing(prefix);
            reader.listed_layer_paths_uncached(prefix, b"")
        })
        .map(|paths| paths.as_ref().clone())
    }

    pub fn listed_layer_paths_with_suffix(
        &self,
        prefix: &[u8],
        suffix: &[u8],
    ) -> io::Result<BTreeSet<LayerPath>> {
        let mut params = Vec::with_capacity(prefix.len() + suffix.len() + 1);
        params.extend_from_slice(prefix);
        params.push(0);
        params.extend_from_slice(suffix);
        self.product("covered file listing suffix", 1, &params, |reader| {
            reader.watch_listing(prefix);
            reader.listed_layer_paths_uncached(prefix, suffix)
        })
        .map(|paths| paths.as_ref().clone())
    }

    fn listed_layer_paths_uncached(
        &self,
        prefix: &[u8],
        suffix: &[u8],
    ) -> io::Result<BTreeSet<LayerPath>> {
        self.refuse_listing(prefix, &[])?;
        let prefix = prefix.to_ascii_lowercase();
        let mut listed = BTreeSet::new();
        let mut hidden: Vec<(LayerPath, bool)> = Vec::new();
        let mut masked: BTreeSet<LayerPath> = BTreeSet::new();
        for layer in self.layers.iter().rev() {
            for path in layer.listed_keys_with_prefix(&prefix) {
                if !suffix.is_empty()
                    && (path.len() < suffix.len()
                        || !path[path.len() - suffix.len()..].eq_ignore_ascii_case(suffix))
                {
                    continue;
                }
                let lower = path.to_ascii_lowercase();
                if layer.unproven_fact(path).is_some() {
                    masked.insert(lower);
                    continue;
                }
                if !masked.contains(&lower)
                    && !self.hides(layer, &lower)
                    && !hidden.iter().any(|(root, overlay)| {
                        replaced_by(&lower, root) && (!overlay || self.overlay_sees(&lower))
                    })
                {
                    listed.insert(path.to_vec());
                }
            }
            hidden.extend(
                layer
                    .replace_paths
                    .iter()
                    .map(|path| (path.to_ascii_lowercase(), layer.overlay.is_some())),
            );
        }
        Ok(listed)
    }

    pub fn descriptor_paths(
        &self,
        prefix: impl AsRef<[u8]>,
        extensions: &[&str],
    ) -> io::Result<Vec<ScriptPath>> {
        let extensions: Vec<String> = extensions.iter().map(|e| e.to_ascii_lowercase()).collect();
        if extensions
            .iter()
            .any(|e| !e.starts_with('.') || e.len() < 2 || e.contains('/'))
        {
            return Err(invalid("descriptor extension must be a dot and a suffix"));
        }
        self.listed_with_suffixes(prefix.as_ref(), &extensions)
    }

    fn listed_with_suffixes(
        &self,
        prefix: &[u8],
        extensions: &[String],
    ) -> io::Result<Vec<ScriptPath>> {
        let mut parameters = Vec::new();
        for part in
            std::iter::once(prefix).chain(extensions.iter().map(|extension| extension.as_bytes()))
        {
            parameters.extend_from_slice(&(part.len() as u64).to_le_bytes());
            parameters.extend_from_slice(part);
        }
        self.product("descriptor file listing", 1, &parameters, |reader| {
            reader.listed_with_suffixes_uncached(prefix, extensions)
        })
        .map(|paths| paths.as_ref().clone())
    }

    fn watch_listing(&self, prefix: &[u8]) {
        for layer in &self.layers {
            if let LayerSource::Folder(root) = &layer.source {
                self.generation
                    .witnesses
                    .inherit_listing(root, prefix, &layer.inventory_witnesses);
            }
        }
    }

    fn listed_with_suffixes_uncached(
        &self,
        prefix: &[u8],
        extensions: &[String],
    ) -> io::Result<Vec<ScriptPath>> {
        let prefix = normalize_path(prefix)?.to_ascii_lowercase();
        self.watch_listing(&prefix);
        let _collection = generation::Collect::enter(Arc::clone(&self.generation.witnesses));
        let mut listings = Vec::with_capacity(self.layers.len());
        for layer in &self.layers {
            listings.push(listed_files(layer, &prefix, extensions)?);
        }
        let folded: Vec<BTreeMap<LayerPath, &LayerPath>> = self
            .layers
            .iter()
            .zip(&listings)
            .map(|(layer, listing)| {
                let mut folded = BTreeMap::new();
                if !layer.exact_names() {
                    for path in listing {
                        folded.entry(path.to_ascii_lowercase()).or_insert(path);
                    }
                }
                folded
            })
            .collect();
        let answer = |name: &LayerPath| -> Option<usize> {
            let lower = name.to_ascii_lowercase();
            for (index, layer) in self.layers.iter().enumerate().rev() {
                if self.hides(layer, &lower) {
                    continue;
                }
                let hit = if layer.exact_names() {
                    listings[index].get(name)
                } else {
                    folded[index].get(&lower).copied()
                };
                if hit.is_some() {
                    return Some(index);
                }
                if layer
                    .replace_paths
                    .iter()
                    .any(|path| replaced_by(&lower, &path.to_ascii_lowercase()))
                {
                    return None;
                }
            }
            None
        };
        let mut seen = BTreeSet::new();
        let mut hidden: Vec<(LayerPath, bool)> = Vec::new();
        let mut files: Vec<(usize, LayerPath)> = Vec::new();
        for (index, layer) in self.layers.iter().enumerate().rev() {
            for path in &listings[index] {
                let lower = path.to_ascii_lowercase();
                if self.hides(layer, &lower)
                    || hidden.iter().any(|(root, overlay)| {
                        replaced_by(&lower, root) && (!overlay || self.overlay_sees(&lower))
                    })
                    || !seen.insert(path.clone())
                {
                    continue;
                }
                let answering = answer(path).ok_or_else(|| {
                    invalid(format!("listed file {} answers no lookup", display(path)))
                })?;
                files.push((answering, path.clone()));
            }
            hidden.extend(
                layer
                    .replace_paths
                    .iter()
                    .map(|path| (path.to_ascii_lowercase(), layer.overlay.is_some())),
            );
        }
        files.retain(|(answering, path)| self.layers[*answering].unproven_fact(path).is_none());
        files.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        Ok(files
            .into_iter()
            .map(|(_, path)| ScriptPath::new(path))
            .collect())
    }

    pub fn directory_files(
        &self,
        directory: impl AsRef<[u8]>,
        suffix: &str,
    ) -> io::Result<Vec<ScriptPath>> {
        let directory = normalize_path(directory.as_ref())?;
        let listed = self.listed_with_suffixes(&directory, &[suffix.to_ascii_lowercase()])?;
        Ok(directory_order(&directory, suffix, listed))
    }

    pub fn retained_recorded_roster_product<T: Send + Sync + 'static>(
        &self,
        name: &'static str,
        schema: u32,
        read: impl FnOnce(&ResolvedLayers) -> io::Result<T>,
        complete: impl FnOnce(&T) -> bool,
    ) -> io::Result<Arc<T>> {
        let cache = self.derived::<RetainedProducts>();
        let cell = Arc::clone(
            cache
                .values
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .entry((name, schema, Vec::new()))
                .or_default(),
        );
        let mut kept = cell.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(product) = kept.as_ref() {
            let product = Arc::clone(product);
            let first_credit = self
                .read_trace
                .as_ref()
                .is_some_and(|trace| trace.credit_once(&product));
            drop(kept);
            if let Some(parent) = self
                .read_trace
                .as_ref()
                .and_then(|trace| trace.product.as_ref())
            {
                self.generation.depends(parent, &product)?;
            }
            if first_credit {
                let reader = self.recorded_or_self()?;
                reader.credit_product(&product, false, None);
            } else {
                product.diagnostics.credit_to(self);
            }
            return product.value();
        }
        let reader = self.recorded_or_self()?;
        let mut roster = Vec::new();
        for layer in &reader.layers {
            roster.extend_from_slice(&(layer.id.len() as u64).to_le_bytes());
            roster.extend_from_slice(layer.id.as_bytes());
        }
        let key = graph::Key {
            context: reader.context,
            parser: name,
            schema,
            parameters: roster,
        };
        let parent = reader
            .read_trace
            .as_ref()
            .and_then(|trace| trace.product.as_ref());
        let (product, built) = reader.generation.product_shared_if(
            key,
            parent,
            |node| {
                let reads = Arc::new(std::sync::Mutex::new(Vec::new()));
                let kept_reads = Arc::clone(&reads);
                let original = reader.read_trace.clone();
                let mut sub = reader.clone();
                sub.derived = Default::default();
                sub.read_trace = Some(ReadTrace::new(
                    Arc::new(move |read: ContentRead| {
                        kept_reads
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .push(read.clone());
                        if let Some(trace) = &original {
                            (trace.callback)(read);
                        }
                    }),
                    reader
                        .read_trace
                        .as_ref()
                        .map_or_else(String::new, |trace| trace.purpose.clone()),
                    Some(Arc::clone(node)),
                ));
                let (value, diagnostics) =
                    diagnostics::capture(|| read(&sub));
                let reads = std::mem::take(
                    &mut *reads.lock().unwrap_or_else(|error| error.into_inner()),
                );
                (value, reads, diagnostics)
            },
            |names, reads| {
                complete(names)
                    && !reads
                        .iter()
                        .any(|read| matches!(read.outcome, ReadOutcome::Error { .. }))
            },
        )?;
        if product.successful() {
            *kept = Some(Arc::clone(&product));
        }
        if let Some(trace) = &self.read_trace {
            trace.credit_once(&product);
        }
        drop(kept);
        reader.credit_product(&product, built, None);
        product.value()
    }

    pub fn retained_value<T: Send + Sync + 'static>(&self, name: &'static str, schema: u32, parameters: &[u8]) -> Option<io::Result<Arc<T>>> {
        Some(self.derived::<RetainedProducts>()
            .values
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(&(name, schema, parameters.to_vec()))?
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .as_ref()?
            .value::<T>())
    }

    pub fn stamped(&self, relative: &str) -> io::Result<bool> {
        let Some(path) = sanitize(relative.as_bytes()) else {
            return Ok(false);
        };
        let Some(hit) = self.lookup_path(&path)? else {
            return Ok(false);
        };
        if hit.fact.is_some() {
            return Ok(true);
        }
        let layer = &self.layers[hit.layer];
        Ok(layer.overlay.is_none()
            && self.covered_path(layer.record_name(&hit.path))
            && match layer.source {
                LayerSource::Folder(_) => {
                    layer
                        .lookup
                        .folders
                        .get(hit.path.to_ascii_lowercase().as_slice())
                        .map(AsRef::as_ref)
                        == Some(hit.path.as_slice())
                }
                LayerSource::Archive(_) => true,
            })
    }

    pub fn has_file(&self, relative: &str) -> io::Result<bool> {
        let mut observed = self.observation();
        let result = self.has_file_untraced(relative, &mut observed);
        if self.tracing_reads() {
            let outcome = match &result {
                Ok(value) => ReadOutcome::Probe(*value),
                Err(error) => error.outcome(),
            };
            self.trace_read(relative.as_bytes(), observed.layer, outcome);
        }
        result.map_err(|failure| failure.error)
    }

    fn has_file_untraced(
        &self,
        relative: &str,
        observed: &mut ReadObservation,
    ) -> ObservedResult<bool> {
        let Some(relative) = sanitize(relative.as_bytes()) else {
            return Ok(false);
        };
        let (hit, inventory_hit) = if !self.covered_path(&relative) {
            if self.recorded_fact(&relative) {
                return Err(unproven(&relative, self.coverage).into());
            }
            (self.scan_uncovered_probe(&relative)?, false)
        } else {
            let hit = self.lookup_path(&relative)?;
            self.verify_passed_probe(&relative, hit.as_ref().map(|hit| hit.layer))?;
            (hit, true)
        };
        observed.layer = hit.as_ref().map(|hit| hit.layer);
        if let Some(hit) = &hit
            && hit.fact.is_none()
        {
            let layer = &self.layers[hit.layer];
            if layer.reaches_link(&hit.path) {
                return Err(unfollowed_link(&relative).into());
            }
            if inventory_hit
                && matches!(layer.source, LayerSource::Archive(_))
                && layer.verifies()
                && !layer.archive_exists(&hit.path)?
            {
                return Err(changed(&hit.path).into());
            }
        }
        Ok(hit.is_some())
    }

    pub fn layer_index(&self, relative: impl AsRef<[u8]>) -> Option<usize> {
        self.supplied(relative.as_ref(), |file| file.layer)
    }

    fn supplied<T>(&self, relative: &[u8], tell: impl FnOnce(&ResolvedFile) -> T) -> Option<T> {
        let relative = sanitize(relative)?;
        let hit = self
            .resolved_file(&relative, !self.covered_path(&relative))
            .ok()?;
        let hit = hit.as_ref().as_ref()?;
        hit.release_handles();
        Some(tell(hit))
    }

    pub fn context_digest(&self) -> [u8; 32] {
        self.context
    }

    pub fn set_cache_dir(&self, dir: &Path) {
        self.save_in(if dir.as_os_str().is_empty() {
            SavingPlace::NotSet
        } else {
            self.place_in(dir).map_or(SavingPlace::Off, |saved| SavingPlace::In(dir.to_owned(), saved))
        });
    }

    pub fn cache_dir(&self) -> Option<PathBuf> {
        match self.saving_place() {
            SavingPlace::In(dir, _) => Some(dir),
            _ => None,
        }
    }

    pub fn art_stack_key(&self) -> [u8; 32] {
        fn field(hash: &mut Sha256, value: &[u8]) {
            hash.update((value.len() as u64).to_le_bytes());
            hash.update(value);
        }
        let mut hash = Sha256::new();
        hash.update(b"art-stack-key/v1");
        hash.update(self.context);
        hash.update([match artwork_mode() {
            ArtworkMode::Ordinary => 0,
            ArtworkMode::Strict => 1,
        }]);
        for layer in &self.layers {
            hash.update([layer.role.byte()]);
            field(&mut hash, layer.id.as_bytes());
            if let Some(name) = layer.display_name() {
                field(&mut hash, name.as_bytes());
            } else {
                field(&mut hash, b"");
            }
            if let Some(reason) = &layer.art_unmounted {
                hash.update([1]);
                field(&mut hash, reason.as_bytes());
            } else {
                hash.update([0]);
            }
            if let Ok(Some(dlc)) = layer.dlc_name() {
                field(&mut hash, dlc.as_bytes());
            } else {
                field(&mut hash, b"");
            }
            hash.update((layer.replace_paths.len() as u64).to_le_bytes());
            for path in &layer.replace_paths {
                field(&mut hash, path);
            }
        }
        if let Some(presentation) = &self.presentation {
            hash.update([1]);
            hash.update(presentation.art_stack_key());
        } else {
            hash.update([0]);
        }
        hash.finalize().into()
    }

    pub(crate) fn unmounted_art_above(&self, answered_layer: Option<usize>, relative: &[u8]) -> Option<usize> {
        let lower = relative.to_ascii_lowercase();
        let start = answered_layer.map_or(0, |index| index + 1);
        for (offset, layer) in self.layers[start..].iter().enumerate().rev() {
            if self.hides(layer, &lower) {
                continue;
            }
            if layer.art_unmounted.is_some() {
                return Some(start + offset);
            }
            if layer
                .replace_paths
                .iter()
                .any(|path| replaced_by(&lower, &path.to_ascii_lowercase()))
            {
                return None;
            }
        }
        None
    }

    pub fn unproven_answer(&self, path: &[u8]) -> Option<(usize, String)> {
        let reach = self.unproven_reach();
        let (layer, why) = reach.answer(path)?;
        let lower = path.to_ascii_lowercase();
        let shadowed = self.layers[layer + 1..].iter().any(|above| {
            !self.hides(above, &lower)
                && (above.listed_keys().any(|listed| if above.exact_names() { listed == path } else { listed.eq_ignore_ascii_case(path) })
                    || above.replace_paths.iter().any(|root| replaced_by(&lower, &root.to_ascii_lowercase())))
        });
        (!shadowed).then(|| (layer, why.to_owned()))
    }

    fn unproven_art(&self, path: &[u8]) -> Option<(usize, String)> {
        self.unproven_answer(path).map(|(layer, why)| (layer, format!("its art is withheld: {why}")))
    }

    pub fn art_file_source(&self, relative: &[u8]) -> io::Result<ArtFileSource> {
        let Some(path) = sanitize(relative) else {
            return Ok(ArtFileSource::Missing);
        };
        if let Some((layer, reason)) = self.unproven_art(&path) {
            return Ok(ArtFileSource::Unmounted { layer, reason });
        }
        let hit = self.resolved_file(&path, !self.covered_path(&path))?;
        let answered = hit.as_ref().as_ref().map(|file| {
            file.release_handles();
            (file.layer, file.path.clone())
        });
        if let Some(unmounted) = self.unmounted_art_above(answered.as_ref().map(|(layer, _)| *layer), &path) {
            let reason = self.layers[unmounted]
                .art_unmounted
                .clone()
                .unwrap_or_else(|| "not mounted".to_owned());
            return Ok(ArtFileSource::Unmounted {
                layer: unmounted,
                reason,
            });
        }
        Ok(match answered {
            Some((layer, path)) => ArtFileSource::Mounted { layer, path },
            None => ArtFileSource::Missing,
        })
    }

    pub fn read_art_file(&self, relative: &[u8]) -> io::Result<ArtFileRead> {
        let Some(path) = sanitize(relative) else {
            return Ok(ArtFileRead::Missing);
        };
        if let Some((layer, reason)) = self.unproven_art(&path) {
            return Ok(ArtFileRead::Unmounted { layer, reason });
        }
        let hit = self.resolved_file(&path, !self.covered_path(&path))?;
        let _release = hit.as_ref().as_ref().map(ReleaseHandles);
        let answered = hit.as_ref().as_ref().map(|file| file.layer);
        if let Some(unmounted) = self.unmounted_art_above(answered, &path) {
            let reason = self.layers[unmounted]
                .art_unmounted
                .clone()
                .unwrap_or_else(|| "not mounted".to_owned());
            return Ok(ArtFileRead::Unmounted {
                layer: unmounted,
                reason,
            });
        }
        let Some(file) = hit.as_ref().as_ref() else {
            return Ok(ArtFileRead::Missing);
        };
        let bytes = self.shared_read_in(&file.path, true, Some(file))?;
        Ok(ArtFileRead::Mounted {
            layer: file.layer,
            path: file.path.clone(),
            bytes,
        })
    }

    pub fn read(&self, relative: &str) -> io::Result<Bytes> {
        self.read_path(relative.as_bytes())
    }

    pub fn read_prefix(&self, relative: &str, limit: usize) -> io::Result<(Bytes, u64)> {
        let bytes = self.read_path(relative.as_bytes())?;
        Ok((bytes.prefix(limit), bytes.len() as u64))
    }

    pub fn read_path(&self, relative: &[u8]) -> io::Result<Bytes> {
        self.shared_read(relative, false)
    }

    pub fn has_path(&self, relative: &[u8]) -> io::Result<bool> {
        let Some(path) = sanitize(relative) else {
            return Ok(false);
        };
        let resolved = self.resolved_file(&path, false)?;
        let Some(file) = resolved.as_ref() else {
            return Ok(false);
        };
        let _release = ReleaseHandles(file);
        Ok(true)
    }

    pub fn read_pieces(&self, relative: &str, piece: &mut dyn FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
        let path = sanitize(relative.as_bytes()).ok_or_else(|| not_found(relative.as_bytes()))?;
        if self.covered_path(&path)
            && let Some(hit) = self.lookup_path(&path)?
            && let (Some(fact), Some(facts)) = (hit.fact, self.layers[hit.layer].facts.as_ref())
        {
            return facts.pack.read_pieces(fact, piece);
        }
        piece(&self.read(relative)?)
    }

    pub fn read_paths<P: AsRef<[u8]> + Sync>(&self, paths: &[P]) -> Vec<io::Result<Bytes>> {
        crate::parallel::map(paths, |path| {
            crate::stop::check()?;
            self.read_path(path.as_ref())
        })
    }

    pub fn scan_paths<P, T, F>(&self, paths: &[P], f: F) -> io::Result<Vec<T>>
    where
        P: AsRef<[u8]> + Sync,
        T: Send,
        F: Fn(&[u8]) -> T + Sync,
    {
        self.scan_paths_inner(paths, false, |_, bytes| f(bytes))
    }

    pub fn scan_paths_uncovered_indexed<P, T, F>(&self, paths: &[P], f: F) -> io::Result<Vec<T>>
    where
        P: AsRef<[u8]> + Sync,
        T: Send,
        F: Fn(usize, &[u8]) -> T + Sync,
    {
        self.scan_paths_inner(paths, true, f)
    }

    fn scan_paths_inner<P, T, F>(&self, paths: &[P], uncovered: bool, f: F) -> io::Result<Vec<T>>
    where
        P: AsRef<[u8]> + Sync,
        T: Send,
        F: Fn(usize, &[u8]) -> T + Sync,
    {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        if !self.layers.iter().any(|layer| layer.facts.is_some()) {
            let indexed: Vec<(usize, &P)> = paths.iter().enumerate().collect();
            let results: Vec<io::Result<T>> = crate::parallel::map(&indexed, |&(out_idx, path)| {
                let bytes = if uncovered {
                    self.read_uncovered_path(path.as_ref())?
                } else {
                    self.read_path(path.as_ref())?
                };
                Ok(f(out_idx, &bytes))
            });
            return results.into_iter().collect();
        }
        struct ChunkItem {
            out_idx: usize,
            layer: usize,
            fact: u32,
            from: usize,
            to: usize,
            length: u64,
            digest: [u8; 32],
            real: Vec<u8>,
        }
        struct MultiChunkItem {
            out_idx: usize,
            layer: usize,
            fact: u32,
            first_chunk: usize,
            last_chunk: usize,
            offset: u64,
            length: u64,
            digest: [u8; 32],
            real: Vec<u8>,
        }
        enum ResolvedItem {
            Single(usize, ChunkItem),
            Multi(MultiChunkItem),
            Fallback(usize),
        }
        let trace_on = self.read_trace.is_some();
        let resolve_one = |out_idx: usize, raw_bytes: &[u8]| -> io::Result<ResolvedItem> {
            let Some(sanitized) = sanitize(raw_bytes) else {
                return Err(not_found(raw_bytes));
            };
            let lower = sanitized.to_ascii_lowercase();
            if self.coverage.covered_path_lower(&lower)
                && let Some(hit) = self.lookup_path_lower(&sanitized, &lower)?
                && let (Some(fact), Some(facts)) = (hit.fact, self.layers[hit.layer].facts.as_ref())
                && self.layers[hit.layer].overlay.is_none()
                && let Some((first_chunk, last_chunk, off, length, digest)) = facts.pack.chunk_span(fact)
            {
                let real = if trace_on {
                    self.layers[hit.layer].record_name(&hit.path).to_vec()
                } else {
                    Vec::new()
                };
                if first_chunk == last_chunk {
                    let from = off as usize;
                    let to = from + length as usize;
                    Ok(ResolvedItem::Single(
                        first_chunk,
                        ChunkItem {
                            out_idx,
                            layer: hit.layer,
                            fact,
                            from,
                            to,
                            length,
                            digest,
                            real,
                        },
                    ))
                } else {
                    Ok(ResolvedItem::Multi(MultiChunkItem {
                        out_idx,
                        layer: hit.layer,
                        fact,
                        first_chunk,
                        last_chunk,
                        offset: off,
                        length,
                        digest,
                        real,
                    }))
                }
            } else {
                Ok(ResolvedItem::Fallback(out_idx))
            }
        };
        let resolved: Vec<io::Result<ResolvedItem>> = if paths.len() >= 32 {
            let chunk_size = paths.len().div_ceil(8).max(16);
            let ranges: Vec<(usize, usize)> = (0..paths.len())
                .step_by(chunk_size)
                .map(|start| (start, (start + chunk_size).min(paths.len())))
                .collect();
            crate::parallel::map(&ranges, |&(start, end)| {
                (start..end)
                    .map(|out_idx| resolve_one(out_idx, paths[out_idx].as_ref()))
                    .collect::<Vec<_>>()
            })
            .into_iter()
            .flatten()
            .collect()
        } else {
            paths
                .iter()
                .enumerate()
                .map(|(out_idx, raw_path)| resolve_one(out_idx, raw_path.as_ref()))
                .collect()
        };
        let mut by_chunk: std::collections::BTreeMap<(usize, usize), Vec<ChunkItem>> =
            std::collections::BTreeMap::new();
        let mut multi_items: Vec<MultiChunkItem> = Vec::new();
        let mut multi_chunks: std::collections::HashSet<(usize, usize)> =
            std::collections::HashSet::new();
        let mut fallback: Vec<usize> = Vec::new();
        for item in resolved {
            match item? {
                ResolvedItem::Single(chunk_idx, ci) => {
                    by_chunk.entry((ci.layer, chunk_idx)).or_default().push(ci);
                }
                ResolvedItem::Multi(mi) => {
                    for c in mi.first_chunk..=mi.last_chunk {
                        by_chunk.entry((mi.layer, c)).or_default();
                        multi_chunks.insert((mi.layer, c));
                    }
                    multi_items.push(mi);
                }
                ResolvedItem::Fallback(out_idx) => {
                    fallback.push(out_idx);
                }
            }
        }
        let mut groups: Vec<((usize, usize), Vec<ChunkItem>)> = by_chunk.into_iter().collect();
        let n_chunks = groups.len();
        let mut slots: Vec<Option<T>> = (0..paths.len()).map(|_| None).collect();
        let mut kept_multi: std::collections::HashMap<(usize, usize), Arc<Vec<u8>>> =
            std::collections::HashMap::with_capacity(multi_chunks.len());
        if n_chunks >= 8 {
            groups.sort_unstable_by(|a, b| b.1.len().cmp(&a.1.len()));
            let next_group = std::sync::atomic::AtomicUsize::new(0);
            let n_workers = n_chunks.min(12);
            let worker_ids: Vec<usize> = (0..n_workers).collect();
            let worker_results: Vec<io::Result<(Vec<(usize, T)>, Vec<((usize, usize), Arc<Vec<u8>>)>)>> =
                crate::parallel::map(&worker_ids, |_| {
                    let mut comp_buf = Vec::new();
                    let mut raw_buf = Vec::new();
                    let mut out = Vec::new();
                    let mut kept_local = Vec::new();
                    loop {
                        crate::stop::check()?;
                        let idx = next_group.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(((layer_idx, chunk_idx), items)) = groups.get(idx) else {
                            break;
                        };
                        let facts = self.layers[*layer_idx]
                            .facts
                            .as_ref()
                            .expect("carried fact layer");
                        let need_keep = multi_chunks.contains(&(*layer_idx, *chunk_idx));
                        facts.pack.with_chunk_uncached(
                            *chunk_idx,
                            &mut comp_buf,
                            &mut raw_buf,
                            |raw| {
                                out.reserve(items.len());
                                for item in items {
                                    let slice = &raw[item.from..item.to];
                                    facts.pack.verify_slice(item.fact, slice, item.digest)?;
                                    if trace_on {
                                        self.trace_read(
                                            &item.real,
                                            Some(item.layer),
                                            ReadOutcome::Bytes {
                                                length: item.length,
                                                digest: item.digest,
                                            },
                                        );
                                    }
                                    out.push((item.out_idx, f(item.out_idx, slice)));
                                }
                                if need_keep {
                                    kept_local.push(((*layer_idx, *chunk_idx), Arc::new(raw.to_vec())));
                                }
                                Ok(())
                            },
                        )?;
                    }
                    Ok((out, kept_local))
                });
            for part in worker_results {
                let (vals, kept_local) = part?;
                for (out_idx, val) in vals {
                    slots[out_idx] = Some(val);
                }
                for (k, raw) in kept_local {
                    kept_multi.insert(k, raw);
                }
            }
        } else {
            let share_chunks = n_chunks <= 2;
            let raw_chunks: Vec<io::Result<Arc<Vec<u8>>>> =
                crate::parallel::map(&groups, |((layer_idx, chunk_idx), _)| {
                    crate::stop::check()?;
                    let facts = self.layers[*layer_idx]
                        .facts
                        .as_ref()
                        .expect("carried fact layer");
                    if share_chunks {
                        facts.pack.decompress_chunk_shared(*chunk_idx)
                    } else {
                        facts.pack.decompress_chunk_uncached(*chunk_idx)
                    }
                });
            let raw_chunks: Vec<Arc<Vec<u8>>> = raw_chunks.into_iter().collect::<io::Result<Vec<_>>>()?;
            for (group_idx, &(key, _)) in groups.iter().enumerate() {
                if multi_chunks.contains(&key) {
                    kept_multi.insert(key, Arc::clone(&raw_chunks[group_idx]));
                }
            }
            let mut flat: Vec<(usize, &ChunkItem)> = Vec::with_capacity(paths.len());
            for (group_idx, (_, items)) in groups.iter().enumerate() {
                for item in items {
                    flat.push((group_idx, item));
                }
            }
            let item_results: Vec<io::Result<(usize, T)>> =
                crate::parallel::map(&flat, |&(group_idx, item)| {
                    let facts = self.layers[item.layer]
                        .facts
                        .as_ref()
                        .expect("carried fact layer");
                    let raw = &raw_chunks[group_idx];
                    let slice = &raw[item.from..item.to];
                    facts.pack.verify_slice(item.fact, slice, item.digest)?;
                    if trace_on {
                        self.trace_read(
                            &item.real,
                            Some(item.layer),
                            ReadOutcome::Bytes {
                                length: item.length,
                                digest: item.digest,
                            },
                        );
                    }
                    Ok((item.out_idx, f(item.out_idx, slice)))
                });
            for item in item_results {
                let (out_idx, val) = item?;
                slots[out_idx] = Some(val);
            }
        }
        if !multi_items.is_empty() {
            let multi_results: Vec<io::Result<(usize, T)>> =
                crate::parallel::map(&multi_items, |item| {
                    let facts = self.layers[item.layer]
                        .facts
                        .as_ref()
                        .expect("carried fact layer");
                    let end = item.offset + item.length;
                    let mut buf = Vec::with_capacity(item.length as usize);
                    for c in item.first_chunk..=item.last_chunk {
                        let (start, raw_len) = facts
                            .pack
                            .chunk_start_raw(c)
                            .ok_or_else(|| invalid("fact pack chunk index is out of range"))?;
                        let raw = &kept_multi[&(item.layer, c)];
                        let from = (item.offset + buf.len() as u64 - start) as usize;
                        let to = (end.min(start + u64::from(raw_len)) - start) as usize;
                        buf.extend_from_slice(&raw[from..to]);
                    }
                    facts.pack.verify_slice(item.fact, &buf, item.digest)?;
                    if trace_on {
                        self.trace_read(
                            &item.real,
                            Some(item.layer),
                            ReadOutcome::Bytes {
                                length: item.length,
                                digest: item.digest,
                            },
                        );
                    }
                    Ok((item.out_idx, f(item.out_idx, &buf)))
                });
            for item in multi_results {
                let (out_idx, val) = item?;
                slots[out_idx] = Some(val);
            }
        }
        drop(kept_multi);
        let fallback_results: Vec<io::Result<(usize, T)>> =
            crate::parallel::map(&fallback, |&out_idx| {
                let bytes = if uncovered {
                    self.read_uncovered_path(paths[out_idx].as_ref())?
                } else {
                    self.read_path(paths[out_idx].as_ref())?
                };
                Ok((out_idx, f(out_idx, &bytes)))
            });
        for item in fallback_results {
            let (out_idx, val) = item?;
            slots[out_idx] = Some(val);
        }
        Ok(slots.into_iter().map(|v| v.expect("every path scanned")).collect())
    }

    fn resolved_file(
        &self,
        relative: &[u8],
        uncovered: bool,
    ) -> io::Result<Arc<Option<ResolvedFile>>> {
        let path = sanitize(relative).ok_or_else(|| not_found(relative))?;
        let scan_uncovered = uncovered && !self.covered_path(&path);
        let mut parameters = vec![u8::from(scan_uncovered)];
        parameters.extend_from_slice(&path);
        self.product("effective file resolution", 1, &parameters, |reader| {
            let mut observed = reader.observation();
            let hit = if scan_uncovered {
                if reader.recorded_fact(&path) {
                    return Err(unproven(&path, reader.coverage));
                }
                reader
                    .scan_uncovered(&path, &mut observed)
                    .map_err(|failure| failure.error)?
            } else {
                let hit = reader.lookup_path(&path)?;
                reader
                    .verify_passed(&path, hit.as_ref().map(|hit| hit.layer), &mut observed)
                    .map_err(|failure| failure.error)?;
                hit
            };
            Ok(hit.map(ResolvedFile::from))
        })
    }

    fn shared_read(&self, relative: &[u8], explicit_uncovered: bool) -> io::Result<Bytes> {
        self.shared_read_in(relative, explicit_uncovered, None)
    }

    fn shared_read_in(
        &self,
        relative: &[u8],
        explicit_uncovered: bool,
        file: Option<&ResolvedFile>,
    ) -> io::Result<Bytes> {
        crate::stop::check()?;
        let path = sanitize(relative).ok_or_else(|| not_found(relative))?;
        let mut observed = self.observation();
        let result = (|| -> ObservedResult<ReadSuccess<Bytes>> {
            let resolved;
            let file = match file {
                Some(file) => file,
                None => {
                    resolved = self.resolved_file(&path, explicit_uncovered)?;
                    let Some(file) = resolved.as_ref() else {
                        return Err(not_found(&path).into());
                    };
                    file
                }
            };
            let _release = ReleaseHandles(file);
            observed.at(file.layer);
            let layer = &self.layers[file.layer];
            let real = layer.record_name(&file.path);
            let uncovered = !self.covered_path(real) && layer.overlay.is_none();
            if uncovered
                && !explicit_uncovered
                && self
                    .uncovered_reads
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .is_none()
            {
                return Err(invalid(format!(
                    "content file is outside recorded coverage policy {} and this reader does not report uncovered reads: {}",
                    self.coverage.0, display(real),
                )).into());
            }
            let key = graph::Key {
                context: self.layer_context(file.layer),
                parser: "resolved bytes",
                schema: 1,
                parameters: file.path.clone(),
            };
            let parent = self
                .read_trace
                .as_ref()
                .and_then(|trace| trace.product.as_ref());
            let (product, _) = self.generation.product(key, parent, |node| {
                let ((result, reads), diagnostics) = diagnostics::capture(|| {
                    let raw = self.load_resolved(
                        file,
                        node,
                        &mut ReadObservation {
                            enabled: true,
                            layer: Some(file.layer),
                        },
                    );
                    let (result, outcome) = match raw {
                        Ok(ReadSuccess::Traced { value, payload }) => {
                            let outcome = ReadOutcome::Bytes {
                                length: payload.length,
                                digest: payload.digest,
                            };
                            (Ok(value), outcome)
                        }
                        Ok(ReadSuccess::Untraced(value)) => {
                            let bytes = value;
                            let outcome = ReadOutcome::Bytes {
                                length: bytes.len() as u64,
                                digest: bytes.digest(),
                            };
                            (Ok(bytes), outcome)
                        }
                        Err(failure) => {
                            let outcome = failure.outcome();
                            (Err(failure.error), outcome)
                        }
                    };
                    (
                        result,
                        vec![ContentRead {
                            path: real.to_vec(),
                            purpose: String::new(),
                            layer: None,
                            outcome,
                        }],
                    )
                });
                (result, reads, diagnostics)
            })?;
            file.release_handles();
            product.diagnostics.credit();
            let bytes = product.value::<Bytes>().map_err(|error| ReadFailure {
                error,
                payload: product.reads.first().and_then(|read| match &read.outcome {
                    ReadOutcome::Error { payload, .. } => payload.clone(),
                    _ => None,
                }),
            })?;
            self.note_overlay(file.layer, real);
            if uncovered
                || (explicit_uncovered && !self.covered_path(&path) && layer.overlay.is_none())
            {
                diagnostics::Diagnostics::uncovered(self.coverage.0, &path);
                if let Some(paths) = self
                    .uncovered_reads
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .as_mut()
                {
                    paths.insert(path.clone());
                }
            }
            Ok(ReadSuccess::Traced {
                value: bytes.as_ref().clone().with_origin(
                    product.request(),
                    Arc::clone(&self.generation) as Arc<dyn std::any::Any + Send + Sync>,
                ),
                payload: ReadPayload {
                    length: bytes.len() as u64,
                    digest: bytes.digest(),
                },
            })
        })();
        if explicit_uncovered {
            self.note_uncovered_attempt(&path, observed.layer);
        }
        self.finish_read(&path, observed, result)
    }

    fn note_uncovered_attempt(&self, path: &[u8], layer: Option<usize>) {
        if !self.covered_path(path) && layer.is_none_or(|index| self.layers[index].overlay.is_none()) {
            diagnostics::Diagnostics::uncovered(self.coverage.0, path);
            if let Some(paths) = self.uncovered_reads.lock().unwrap_or_else(|error| error.into_inner()).as_mut() {
                paths.insert(path.to_vec());
            }
        }
    }

    fn load_resolved(
        &self,
        file: &ResolvedFile,
        node: &Arc<graph::Node>,
        observed: &mut ReadObservation,
    ) -> ObservedResult<ReadSuccess<Bytes>> {
        let layer = &self.layers[file.layer];
        if let Some(fact) = file.fact {
            let (bytes, payload) = layer
                .facts
                .as_ref()
                .expect("a fact hit is a played-back layer's")
                .pack
                .read_payload(fact)?;
            io_counts::layer_digest(layer, &file.path, payload.digest, payload.length);
            return Ok(observed.hashed(
                Bytes::verified(bytes, payload.digest),
                payload.length,
                payload.digest,
            ));
        }
        match &layer.source {
            LayerSource::Folder(root) => {
                let opened = file
                    .folder
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take();
                let opened = match opened {
                    Some(opened) => opened,
                    None => layer.folder_lookup(&file.path, false)?.ok_or_else(|| changed(&file.path))?.1,
                };
                let named = root.join(folder_text(&file.path)?);
                let in_layer = named == opened.real;
                layer.verify_listed(root, &file.path, &opened.file)?;
                if !in_layer {
                    self.generation.witnesses.record_file(&named, &opened.file)?;
                }
                let bytes = generation::source(&self.generation, opened, in_layer, node)?;
                let result = observed.hashed(bytes.clone(), bytes.len() as u64, bytes.digest());
                result.verified(layer.verify(&file.path, &bytes.digest()))
            }
            LayerSource::Archive(path) => {
                let opened = file
                    .archive
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .take();
                let bytes = match opened {
                    Some(mut opened) => {
                        self.generation
                            .witnesses
                            .record_file(path, opened.archive.file())?;
                        layer.read_archive_entry(
                            &mut opened.archive,
                            &opened.entry,
                            opened.password.as_deref(),
                            &file.path,
                            observed,
                        )?
                    }
                    None => {
                        let (mut archive, mounted) = layer.verified_archive()?;
                        self.generation
                            .witnesses
                            .record_file(path, archive.file())?;
                        match mounted.lookup(&file.path) {
                            Some((entry, _)) if entry.symlink => {
                                return Err(unfollowed_link(&file.path).into());
                            }
                            Some((entry, _)) if layer.fact_path(&entry.name) => {
                                return Err(fact_alias(&file.path, &entry.name).into());
                            }
                            Some((entry, password)) => layer.read_archive_entry(
                                &mut archive,
                                entry,
                                password,
                                &file.path,
                                observed,
                            )?,
                            None => None,
                        }
                    }
                };
                bytes
                    .map(|bytes| bytes.map(Bytes::from))
                    .ok_or_else(|| changed(&file.path).into())
            }
        }
    }

    fn layer_context(&self, index: usize) -> [u8; 32] {
        self.layers[index].content_digest
    }

    #[must_use]
    pub fn report_uncovered_reads(&self) -> UncoveredReads {
        self.uncovered_reads
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get_or_insert_with(BTreeSet::new);
        self.read_warnings()
    }

    pub fn read_warnings(&self) -> UncoveredReads {
        UncoveredReads {
            policy: self.coverage.0,
            paths: self.uncovered_reads.clone(),
            overlays: self.overlay_reads.clone(),
        }
    }

    fn note_overlay(&self, layer: usize, path: &[u8]) {
        if let Some(overlay) = &self.layers[layer].overlay {
            diagnostics::Diagnostics::overlay(&overlay.name, path);
            self.overlay_reads
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .reads
                .entry(overlay.name.clone())
                .or_default()
                .insert(path.to_vec());
        }
    }

    pub fn note_refused(&self, key: String) {
        diagnostics::Diagnostics::refused(key.clone());
        self.overlay_reads
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .refused
            .insert(key);
    }

    pub fn refused(&self) -> BTreeSet<String> {
        self.overlay_reads
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .refused
            .clone()
    }

    pub fn note_overlay_refusal(&self, refusal: String) {
        credit_overlay_refusals(&BTreeSet::from([refusal.clone()]));
        self.overlay_reads
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .refusals
            .insert(refusal);
    }

    pub fn artwork<T>(
        &self,
        name: &str,
        mut load: impl FnMut(&ResolvedLayers) -> io::Result<T>,
    ) -> io::Result<T> {
        let presentation = self.presentation();
        if !presentation.shows_visual_mods() {
            return load(self);
        }
        load(presentation).or_else(|error| {
            if is_strict() {
                return Err(error);
            }
            let recorded = if std::ptr::eq(presentation, self) {
                self.without_overlays()
                    .ok_or_else(|| invalid("visual mods without recorded layers"))?
            } else {
                self.recorded_only()
            };
            let loaded = load(&recorded)?;
            self.note_overlay_refusal(format!("{name} ({error})"));
            Ok(loaded)
        })
    }

    pub fn graphics_define<D, T, E: std::fmt::Display>(
        &self,
        name: &str,
        graphics: &D,
        recorded: &D,
        read: impl Fn(&D) -> Result<T, E>,
    ) -> Result<T, E> {
        if std::ptr::eq(graphics, recorded) || is_strict() {
            return read(graphics);
        }
        read(graphics).or_else(|error| {
            let value = read(recorded)?;
            self.note_overlay_refusal(format!("graphics defines for the {name} ({error})"));
            Ok(value)
        })
    }

    pub fn artwork_item<T, E: std::fmt::Display>(
        &self,
        key: &str,
        below: bool,
        mut load: impl FnMut(bool) -> Result<T, E>,
    ) -> Result<T, E> {
        let error = match load(false) {
            Ok(item) => return Ok(item),
            Err(error) => error,
        };
        if is_strict() {
            return Err(error);
        }
        if below && let Ok(item) = load(true) {
            self.note_overlay_refusal(format!("{key} ({error})"));
            return Ok(item);
        }
        self.note_refused(key.to_owned());
        Err(error)
    }

    pub fn supplied_by_visual_mod(&self, relative: impl AsRef<[u8]>) -> bool {
        self.shows_visual_mods()
            && self
                .layer_index(relative)
                .is_some_and(|layer| self.is_overlay_layer(layer))
    }

    pub fn is_overlay_layer(&self, layer: usize) -> bool {
        self.layers
            .get(layer)
            .is_some_and(|layer| layer.overlay.is_some())
    }

    pub fn shows_visual_mods(&self) -> bool {
        self.layers.iter().any(|layer| layer.overlay.is_some())
    }

    pub fn visual_mod_names(&self) -> Vec<String> {
        self.layers
            .iter()
            .filter_map(|layer| layer.visual_mod_name().map(str::to_owned))
            .collect()
    }

    pub fn with_own_overlay_diagnostics(&self) -> ResolvedLayers {
        let enabled = self.uncovered_reads.lock().unwrap_or_else(|error| error.into_inner()).is_some();
        self.with_reporting(
            OverlayReads::default(),
            Arc::new(std::sync::Mutex::new(enabled.then(BTreeSet::new))),
        )
    }

    fn with_reporting(
        &self,
        overlays: OverlayReads,
        paths: Arc<std::sync::Mutex<Option<BTreeSet<LayerPath>>>>,
    ) -> Self {
        Self {
            overlay_reads: Arc::clone(&overlays),
            uncovered_reads: Arc::clone(&paths),
            presentation: self.presentation.as_ref().map(|layers| {
                Arc::new(layers.with_reporting(Arc::clone(&overlays), Arc::clone(&paths)))
            }),
            presentation_defines: self.presentation_defines.as_ref().map(|layers| {
                Arc::new(layers.with_reporting(Arc::clone(&overlays), Arc::clone(&paths)))
            }),
            ..self.clone()
        }
    }

    pub fn recorded_only(&self) -> ResolvedLayers {
        ResolvedLayers {
            presentation: None,
            presentation_defines: None,
            ..self.clone()
        }
    }

    pub fn all_carried(&self) -> bool {
        !self.layers.is_empty()
            && self
                .layers
                .iter()
                .all(|layer| layer.facts.as_ref().is_some_and(|facts| !facts.pack.is_install_backed()))
    }

    pub fn carried_fingerprint(&self) -> Option<[u8; 32]> {
        if self.layers.is_empty()
            || self.layers.iter().any(|layer| {
                layer.facts.as_ref().is_none_or(|facts| facts.pack.is_install_backed())
                    || layer.overlay.is_some()
            })
        {
            return None;
        }
        let mut hasher = blake3::Hasher::new();
        for layer in &self.layers {
            let facts = layer.facts.as_ref()?;
            hasher.update(&(layer.id.len() as u64).to_le_bytes());
            hasher.update(layer.id.as_bytes());
            hasher.update(&facts.pack.fingerprint());
            match &layer.unproven {
                Some(reason) => {
                    hasher.update(&[1]);
                    hasher.update(&(reason.len() as u64).to_le_bytes());
                    hasher.update(reason.as_bytes());
                }
                None => {
                    hasher.update(&[0]);
                }
            }
        }
        Some(*hasher.finalize().as_bytes())
    }

    pub fn recorded_cache_digest(&self) -> [u8; 32] {
        if let Some(fp) = self.carried_fingerprint() {
            return fp;
        }
        if !self.shows_visual_mods() {
            let mut hasher = blake3::Hasher::new();
            let mut count = 0usize;
            let mut all_carried = true;
            for layer in self.layers.iter().filter(|layer| layer.overlay.is_none()) {
                count += 1;
                let Some(facts) = layer
                    .facts
                    .as_ref()
                    .filter(|facts| !facts.pack.is_install_backed())
                else {
                    all_carried = false;
                    break;
                };
                hasher.update(&(layer.id.len() as u64).to_le_bytes());
                hasher.update(layer.id.as_bytes());
                hasher.update(&facts.pack.fingerprint());
            }
            if count > 0 && all_carried {
                return *hasher.finalize().as_bytes();
            }
        }
        self.context
    }

    pub fn presentation(&self) -> &ResolvedLayers {
        self.presentation.as_deref().unwrap_or(self)
    }

    pub fn presentation_defines(&self) -> Option<&ResolvedLayers> {
        self.presentation_defines.as_deref()
    }

    pub fn without_overlays(&self) -> Option<ResolvedLayers> {
        self.project_recorded().ok().flatten()
    }

    fn project_recorded(&self) -> io::Result<Option<ResolvedLayers>> {
        if self.layers.iter().all(|layer| layer.overlay.is_none()) {
            return Ok(None);
        }
        let projection = self.recorded_projection.get_or_init(|| {
            let mut recorded = ResolvedLayers {
                generation: Arc::clone(&self.generation),
                coverage: self.coverage,
                layers: self
                    .layers
                    .iter()
                    .filter(|layer| layer.overlay.is_none())
                    .cloned()
                    .collect(),
                above_mods: self.above_mods,
                overlay_reads: self.overlay_reads.clone(),
                uncovered_reads: self.uncovered_reads.clone(),
                ..ResolvedLayers::default()
            };
            recorded
                .finish()
                .map(|()| Arc::new(recorded))
                .map_err(Arc::new)
        });
        let mut recorded = projection
            .as_ref()
            .map_err(|error| io::Error::new(error.kind(), Arc::clone(error)))?
            .as_ref()
            .clone();
        let kept = self
            .layers
            .iter()
            .enumerate()
            .filter_map(|(index, layer)| layer.overlay.is_none().then_some(index))
            .collect();
        recorded.overlay_reads = Arc::clone(&self.overlay_reads);
        recorded.uncovered_reads = Arc::clone(&self.uncovered_reads);
        recorded.read_trace = self.read_trace.as_ref().map(|trace| trace.for_layers(kept));
        Ok(Some(recorded))
    }

    fn overlay_sees(&self, lower: &[u8]) -> bool {
        (self.defines_visible && below(lower, DEFINES_ROOT.as_bytes()))
            || (self.aircraft_catalogue_scope && aircraft_catalogue_path(lower))
            || overlay_sees(self.defines_visible, lower)
    }

    fn recorded_fact(&self, path: &[u8]) -> bool {
        self.layers
            .iter()
            .find_map(|layer| layer.facts.as_ref())
            .is_some_and(|facts| fact_class(path) && !facts.pack.is_art(path))
    }

    fn another_map(&self, mod_layer: &ResolvedLayer) -> io::Result<bool> {
        const LAYOUT: &str = "map/provinces.bmp";
        let Some(theirs) = mod_layer.installed_file(LAYOUT)? else {
            return Ok(false);
        };
        let ours = self.read(LAYOUT)?;
        Ok(theirs[..] != ours[..])
    }

    fn hides(&self, layer: &ResolvedLayer, lower: &[u8]) -> bool {
        layer.overlay.is_some() && !self.overlay_sees(lower)
    }

    fn with_overlays(
        &self,
        overlays: Vec<ResolvedLayer>,
        aircraft_catalogue_scope: bool,
    ) -> (Option<ResolvedLayers>, Vec<(ResolvedLayer, io::Error)>) {
        if let Ok(presentation) = self.mounted(overlays.clone(), aircraft_catalogue_scope) {
            return (Some(presentation), Vec::new());
        }
        let (mut kept, mut refused) = (Vec::new(), Vec::new());
        for overlay in overlays {
            let mut trial = kept.clone();
            trial.push(overlay.clone());
            match self.mounted(trial, aircraft_catalogue_scope) {
                Ok(_) => kept.push(overlay),
                Err(error) => refused.push((overlay, error)),
            }
        }
        let presentation = (!kept.is_empty())
            .then(|| self.mounted(kept, aircraft_catalogue_scope).ok())
            .flatten();
        (presentation, refused)
    }

    fn with_defines(&self) -> io::Result<ResolvedLayers> {
        let mut stack = ResolvedLayers {
            generation: Arc::clone(&self.generation),
            coverage: self.coverage,
            layers: self.layers.clone(),
            above_mods: self.above_mods,
            defines_visible: true,
            overlay_reads: self.overlay_reads.clone(),
            uncovered_reads: self.uncovered_reads.clone(),
            ..ResolvedLayers::default()
        };
        stack.finish()?;
        Ok(stack)
    }

    fn mounted(
        &self,
        overlays: Vec<ResolvedLayer>,
        aircraft_catalogue_scope: bool,
    ) -> io::Result<ResolvedLayers> {
        let mut layers = self.layers.clone();
        let at = layers.len().saturating_sub(self.above_mods);
        layers.splice(at..at, overlays);
        let mut presentation = ResolvedLayers {
            generation: Arc::clone(&self.generation),
            coverage: self.coverage,
            layers,
            above_mods: self.above_mods,
            presentation: None,
            presentation_defines: None,
            defines_visible: false,
            aircraft_catalogue_scope,
            overlay_reads: self.overlay_reads.clone(),
            uncovered_reads: self.uncovered_reads.clone(),
            ..ResolvedLayers::default()
        };
        presentation.finish()?;
        Ok(presentation)
    }

    pub fn note_shader_warning(&self, warning: String) {
        diagnostics::Diagnostics::shader(warning);
    }

    fn lookup_path(&self, relative: &[u8]) -> io::Result<Option<RecordedHit>> {
        let lower = relative.to_ascii_lowercase();
        self.lookup_path_lower(relative, &lower)
    }

    fn lookup_path_lower(&self, relative: &[u8], lower: &[u8]) -> io::Result<Option<RecordedHit>> {
        let load = self.generation.open_load();
        let asked = load.as_deref().and_then(|load| load.asked(relative));
        for (index, layer) in self.layers.iter().enumerate().rev() {
            if self.hides(layer, lower) {
                continue;
            }
            if layer.fact_path_lower(lower) {
                if let Some((path, file)) = layer.fact_lookup_lower(relative, lower)? {
                    return Ok(Some(RecordedHit {
                        layer: index,
                        path,
                        folder: None,
                        archive: None,
                        fact: Some(file),
                    }));
                }
                if layer
                    .replace_paths
                    .iter()
                    .any(|path| replaced_by_lower(lower, path))
                {
                    if let Some(reason) = layer.unproven_fact(relative) {
                        return Err(layer.unproven_refusal(relative, reason));
                    }
                    break;
                }
                continue;
            }
            if let Some(facts) = &layer.facts
                && facts.pack.is_install_backed()
                && fact_class_lower(lower)
                && !facts.pack.is_art_lower(lower)
            {
                if let Some(reason) = facts.layer().withheld() {
                    return Err(invalid(format!(
                        "game facts of {} at {} are withheld: {reason}",
                        layer.id,
                        display(relative)
                    )));
                }
                if let Some(reason) = &layer.art_unmounted {
                    return Err(invalid(format!(
                        "game files of {} at {} are not installed: {reason}",
                        layer.id,
                        display(relative)
                    )));
                }
                if !layer.coverage.covered_path_lower(lower) {
                    return Err(unproven(relative, layer.coverage));
                }
            }
            let hit = match &layer.source {
                LayerSource::Folder(root) => self
                    .find_in_folder(layer, root, relative, asked)?
                    .map(|(path, handle)| RecordedHit {
                        layer: index,
                        path,
                        folder: Some(handle),
                        archive: None,
                        fact: None,
                    }),
                LayerSource::Archive(_) => layer
                    .lookup
                    .archive
                    .as_ref()
                    .is_some_and(|archive| archive.opens(relative))
                    .then(|| RecordedHit {
                        layer: index,
                        path: relative.to_vec(),
                        folder: None,
                        archive: None,
                        fact: None,
                    }),
            };
            if let Some(hit) = hit {
                if let Some(reason) = layer.unproven_fact(relative) {
                    return Err(layer.unproven_refusal(relative, reason));
                }
                return Ok(Some(hit));
            }
            if layer
                .replace_paths
                .iter()
                .any(|path| replaced_by_lower(lower, path))
            {
                if let Some(reason) = layer.unproven_fact(relative) {
                    return Err(layer.unproven_refusal(relative, reason));
                }
                break;
            }
        }
        Ok(None)
    }

    pub fn read_uncovered(&self, relative: &str) -> io::Result<Bytes> {
        self.read_uncovered_path(relative.as_bytes())
    }

    pub fn read_uncovered_path(&self, relative: &[u8]) -> io::Result<Bytes> {
        self.shared_read(relative, true)
    }

    pub fn locate_uncovered_path(&self, relative: &[u8]) -> io::Result<Option<usize>> {
        let Some(path) = sanitize(relative) else {
            if self.tracing_reads() {
                self.trace_read(relative, None, ReadOutcome::Probe(false));
            }
            return Ok(None);
        };
        let result = self.resolved_file(&path, true).map(|hit| {
            hit.as_ref().as_ref().map(|file| {
                file.release_handles();
                file.layer
            })
        });
        let layer = result.as_ref().ok().copied().flatten();
        self.note_uncovered_attempt(&path, layer);
        if self.tracing_reads() {
            let outcome = match &result {
                Ok(found) => ReadOutcome::Probe(found.is_some()),
                Err(error) => ReadFailure::from(io::Error::new(
                    error.kind(),
                    error.to_string(),
                ))
                .outcome(),
            };
            self.trace_read(&path, layer, outcome);
        }
        result
    }

    fn scan_uncovered(
        &self,
        relative: &[u8],
        observed: &mut ReadObservation,
    ) -> ObservedResult<Option<RecordedHit>> {
        let lower = relative.to_ascii_lowercase();
        let load = self.generation.open_load();
        let asked = load.as_deref().and_then(|load| load.asked(relative));
        for (index, layer) in self.layers.iter().enumerate().rev() {
            if self.hides(layer, &lower) {
                continue;
            }
            observed.at(index);
            match &layer.source {
                LayerSource::Folder(root) => {
                    if let Some((path, file)) = self.find_in_folder(layer, root, relative, asked)? {
                        return Ok(Some(RecordedHit {
                            layer: index,
                            path,
                            folder: Some(file),
                            archive: None,
                            fact: None,
                        }));
                    }
                }
                LayerSource::Archive(_) => {
                    if let Some(opened) = layer.archive_scan_entry(relative, observed)? {
                        return Ok(Some(RecordedHit {
                            layer: index,
                            path: relative.to_vec(),
                            folder: None,
                            archive: Some(opened),
                            fact: None,
                        }));
                    }
                }
            }
            if layer
                .replace_paths
                .iter()
                .any(|path| replaced_by(&lower, &path.to_ascii_lowercase()))
            {
                break;
            }
        }
        Ok(None)
    }

    pub fn uncovered_from_base(&self, relative: &str) -> io::Result<bool> {
        let hit = self.resolved_file(relative.as_bytes(), true)?;
        if let Some(file) = hit.as_ref() {
            file.release_handles();
        }
        Ok(hit.as_ref().as_ref().is_some_and(|file| file.layer == 0))
    }

    fn scan_uncovered_probe(&self, relative: &[u8]) -> io::Result<Option<RecordedHit>> {
        let lower = relative.to_ascii_lowercase();
        let load = self.generation.open_load();
        let asked = load.as_deref().and_then(|load| load.asked(relative));
        for (index, layer) in self.layers.iter().enumerate().rev() {
            if self.hides(layer, &lower) {
                continue;
            }
            match &layer.source {
                LayerSource::Folder(root) => {
                    if let Some((path, _)) = self.find_in_folder(layer, root, relative, asked)? {
                        return Ok(Some(RecordedHit {
                            layer: index,
                            path,
                            folder: None,
                            archive: None,
                            fact: None,
                        }));
                    }
                }
                LayerSource::Archive(_) if layer.archive_exists(relative)? => {
                    return Ok(Some(RecordedHit {
                        layer: index,
                        path: relative.to_vec(),
                        folder: None,
                        archive: None,
                        fact: None,
                    }));
                }
                LayerSource::Archive(_) => {}
            }
            if layer
                .replace_paths
                .iter()
                .any(|path| replaced_by(&lower, &path.to_ascii_lowercase()))
            {
                break;
            }
        }
        Ok(None)
    }

    fn verify_passed_probe(&self, relative: &[u8], answered: Option<usize>) -> io::Result<()> {
        let lower = relative.to_ascii_lowercase();
        for (index, layer) in self.layers.iter().enumerate().rev() {
            if Some(index) == answered {
                break;
            }
            if self.hides(layer, &lower) {
                continue;
            }
            if matches!(layer.source, LayerSource::Archive(_)) {
                layer.verify_miss_probe(relative)?;
            }
            if layer
                .replace_paths
                .iter()
                .any(|path| replaced_by(&lower, &path.to_ascii_lowercase()))
            {
                break;
            }
        }
        Ok(())
    }

    fn verify_passed(
        &self,
        relative: &[u8],
        answered: Option<usize>,
        observed: &mut ReadObservation,
    ) -> ObservedResult<()> {
        let lower = relative.to_ascii_lowercase();
        for (index, layer) in self.layers.iter().enumerate().rev() {
            if Some(index) == answered {
                break;
            }
            if self.hides(layer, &lower) {
                continue;
            }
            if matches!(layer.source, LayerSource::Archive(_)) {
                observed.at(index);
                layer.verify_miss(relative, observed)?;
            }
            if layer
                .replace_paths
                .iter()
                .any(|path| replaced_by(&lower, &path.to_ascii_lowercase()))
            {
                break;
            }
        }
        Ok(())
    }
}

#[cfg(windows)]
#[derive(Debug, PartialEq, Eq)]
struct Place {
    volume: u64,
    name: Vec<u16>,
}

#[cfg(windows)]
impl Place {
    const SEPARATOR: u16 = b'\\' as u16;

    fn of(file: &File) -> Option<Self> {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{FILE_ID_INFO, FileIdInfo, GetFileInformationByHandleEx, VOLUME_NAME_NONE};

        let mut identity = FILE_ID_INFO::default();
        // SAFETY: the handle is borrowed from an open file, and the call fills one live local structure of the size it is told.
        let known = unsafe {
            GetFileInformationByHandleEx(file.as_raw_handle(), FileIdInfo, (&raw mut identity).cast(), size_of::<FILE_ID_INFO>() as u32)
        };
        (known != 0).then_some(())?;
        Some(Self { volume: identity.VolumeSerialNumber, name: final_name(file, VOLUME_NAME_NONE).ok()? })
    }

    fn of_folder(root: &Path) -> Option<Self> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES};

        let folder = fs::OpenOptions::new().access_mode(FILE_READ_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(root).ok()?;
        let mut place = Self::of(&folder)?;
        if place.name.last() == Some(&Self::SEPARATOR) {
            place.name.pop();
        }
        Some(place)
    }

    fn below(&self, file: &File) -> Option<std::ffi::OsString> {
        let found = Self::of(file)?;
        let below = found.name.strip_prefix(&self.name[..])?.strip_prefix(&[Self::SEPARATOR])?;
        (found.volume == self.volume).then(|| std::os::windows::ffi::OsStringExt::from_wide(below))
    }
}

#[cfg(windows)]
fn final_name(file: &File, volume: u32) -> io::Result<Vec<u16>> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;

    let mut name = vec![0; 260];
    loop {
        // SAFETY: the handle is borrowed from an open file, and the buffer is live, writable and as long as said.
        let length = unsafe { GetFinalPathNameByHandleW(file.as_raw_handle(), name.as_mut_ptr(), name.len() as u32, volume) } as usize;
        if length == 0 {
            return Err(io::Error::last_os_error());
        }
        if length < name.len() {
            name.truncate(length);
            return Ok(name);
        }
        name.resize(length + 1, 0);
    }
}

#[cfg(windows)]
fn folder_file(root: &Path, place: Option<&Place>, relative: &str) -> io::Result<(File, PathBuf)> {
    use std::os::windows::ffi::OsStringExt;

    let file = opened_file(root, relative)?;
    let real = match place.and_then(|place| place.below(&file)) {
        Some(below) => root.join(below),
        None => {
            let name = final_name(&file, windows_sys::Win32::Storage::FileSystem::VOLUME_NAME_DOS)?;
            PathBuf::from(std::ffi::OsString::from_wide(&name))
        }
    };
    Ok((file, real))
}

#[cfg(windows)]
fn opened_file(root: &Path, relative: &str) -> io::Result<File> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::{
        Foundation::{GENERIC_READ, INVALID_HANDLE_VALUE},
        Storage::FileSystem::{
            CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, OPEN_EXISTING,
        },
    };

    let path = root.join(relative);
    let text = text_path(&path)?;
    let ordinary = match text.strip_prefix(r"\\?\UNC\") {
        Some(unc) => format!(r"\\{unc}"),
        None => text.strip_prefix(r"\\?\").unwrap_or(text).to_owned(),
    };
    let name: Vec<_> = ordinary.encode_utf16().chain([0]).collect();
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let error = io::Error::last_os_error();
        return Err(
            if error.kind() != io::ErrorKind::NotFound && path.is_dir() {
                not_found(relative.as_bytes())
            } else {
                error
            },
        );
    }
    Ok(unsafe { File::from_raw_handle(handle) })
}

#[cfg(not(windows))]
fn opened_file(root: &Path, relative: &str) -> io::Result<File> {
    folder_file(root, relative).map(|(file, _)| file)
}

#[cfg(not(windows))]
fn folder_file(root: &Path, relative: &str) -> io::Result<(File, PathBuf)> {
    let path = root.join(relative);
    let exact = match File::open(&path) {
        Ok(file) if file.metadata()?.is_file() => Some(file),
        Ok(_) => None,
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => None,
        Err(error) => return Err(error),
    };
    let (file, path) = match exact {
        Some(file) => (file, path),
        None => {
            let path = folded_path(root, relative)?.ok_or_else(|| not_found(relative.as_bytes()))?;
            let file = File::open(&path).map_err(|error| io::Error::other(format!("{} cannot be read: {error}", path.display())))?;
            (file, path)
        }
    };
    if !file.metadata()?.is_file() {
        return Err(not_found(relative.as_bytes()));
    }
    Ok((file, fs::canonicalize(path)?))
}

fn folded_path(root: &Path, relative: &str) -> io::Result<Option<PathBuf>> {
    Ok(folded_candidates(root, relative, false)?.into_iter().next())
}

fn folded_paths(root: &Path, relative: &str) -> io::Result<Vec<PathBuf>> {
    folded_candidates(root, relative, true)
}

fn folded_candidates(root: &Path, relative: &str, folder: bool) -> io::Result<Vec<PathBuf>> {
    let mut paths = vec![root.to_path_buf()];
    let mut parts = relative.split('/').peekable();
    while let Some(part) = parts.next() {
        let wanted_folder = folder || parts.peek().is_some();
        let mut next = Vec::new();
        for path in &paths {
            let names = match folder::names(path) {
                Ok(names) => names,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            let (mut found, mut unfolded) = (Vec::new(), None);
            for name in names {
                let text = name.to_string_lossy();
                let candidate = path.join(&name);
                if !text.eq_ignore_ascii_case(part) {
                    if text.to_lowercase() == part.to_lowercase() {
                        unfolded.get_or_insert(candidate);
                    }
                    continue;
                }
                let kind = fs::metadata(&candidate)
                    .map_err(|error| io::Error::other(format!("{} cannot be read: {error}", candidate.display())))?;
                if if wanted_folder { kind.is_dir() } else { kind.is_file() } {
                    found.push(name);
                }
            }
            if let (true, Some(candidate)) = (found.is_empty(), unfolded) {
                return Err(invalid(format!(
                    "{} matches {part} only by a case change outside ASCII, which is not folded",
                    candidate.display()
                )));
            }
            found.sort_unstable_by_key(|name| (name.as_os_str() != std::ffi::OsStr::new(part), name.clone()));
            next.extend(found.into_iter().map(|name| path.join(name)));
        }
        paths = next;
    }
    Ok(paths)
}

fn listed_files(
    layer: &ResolvedLayer,
    prefix: &[u8],
    extensions: &[String],
) -> io::Result<BTreeSet<LayerPath>> {
    let mut paths = BTreeSet::new();
    let mut folded = BTreeSet::new();
    let overlay = layer.listed_as_game();
    let matches_filter = |relative: &[u8]| -> bool {
        let below_ok = relative.len() >= prefix.len()
            && relative[..prefix.len()].eq_ignore_ascii_case(prefix)
            && (relative.len() == prefix.len() || relative[prefix.len()] == b'/');
        if !below_ok {
            return false;
        }
        extensions.iter().any(|e| {
            let eb = e.as_bytes();
            relative.len() >= eb.len() && relative[relative.len() - eb.len()..].eq_ignore_ascii_case(eb)
        })
    };
    let mut admit = |relative: LayerPath| -> io::Result<()> {
        if matches_filter(&relative) {
            let lower = relative.to_ascii_lowercase();
            if !folded.insert(lower) && !overlay {
                return Err(invalid(format!(
                    "layer holds case-ambiguous paths: {}",
                    display(&relative)
                )));
            }
            paths.insert(relative);
        }
        Ok(())
    };
    if let Some(refusal) = layer.fact_listing_refusal(prefix, extensions) {
        return Err(refusal);
    }
    if let Some(facts) = &layer.facts
        && let Ok(carried) = facts.layer().paths()
    {
        for path in carried {
            if matches_filter(path) {
                admit(path.to_vec())?;
            }
        }
    }
    match &layer.source {
        LayerSource::Folder(root) => {
            let covered_inventory = COVERAGE_ROOTS
                .iter()
                .copied()
                .chain(std::iter::once(DESCRIPTOR_ROOT))
                .any(|known| below(prefix, known.as_bytes()));
            if covered_inventory
                && let Some(inventory_paths) = &layer.inventory_paths
            {
                let _ = folder_text(prefix)?;
                for relative in inventory_paths.iter() {
                    if matches_filter(relative) && !layer.fact_path(relative) {
                        admit(relative.to_vec())?;
                    }
                }
            } else {
                let directories: Vec<PathBuf> =
                    folded_paths(root, folder_text(prefix)?)?.into_iter().filter(|directory| directory.is_dir()).collect();
                if directories.is_empty() {
                    return Ok(paths);
                }
                for directory in &directories {
                    walk_folder(
                        root,
                        directory,
                        overlay,
                        &folder::Entry::listed,
                        &mut |relative, _| {
                            if layer.fact_path(&relative) {
                                return Ok(());
                            }
                            admit(relative)
                        },
                    )?;
                }
            }
        }
        LayerSource::Archive(_) => {
            let entries = match layer.verified_archive() {
                Ok((_, mounted)) => mounted.entries,
                Err(_) if layer.facts.is_some() => Vec::new(),
                Err(error) => return Err(error),
            };
            for entry in entries {
                if !entry.directory && !layer.fact_path(&entry.name) {
                    admit(entry.name)?;
                }
            }
        }
    }
    Ok(paths)
}

type Sees<'a> = &'a dyn Fn(&[u8]) -> bool;

fn apply_overlay<'a>(
    effective: &mut HashMap<LayerPath, EffectiveFile>,
    index: usize,
    archive: bool,
    paths: impl Iterator<Item = &'a [u8]>,
    replace_paths: &[LayerPath],
    sees: Option<Sees<'_>>,
) -> io::Result<()> {
    let overlay = sees.is_some();
    let shows = |lower: &[u8]| sees.is_none_or(|sees| sees(lower));
    for replaced in replace_paths {
        let replaced = replaced.to_ascii_lowercase();
        effective.retain(|path, _| !(replaced_by(path, &replaced) && shows(path)));
    }
    for path in paths {
        let lower = path.to_ascii_lowercase();
        if !shows(&lower) {
            continue;
        }
        match effective.entry(lower) {
            std::collections::hash_map::Entry::Occupied(mut slot) => {
                let old = slot.get();
                if !overlay && old.path != path && (old.archive || archive) {
                    return Err(invalid(format!(
                        "folder and archive layers have case-dependent path precedence: {}",
                        display(path)
                    )));
                }
                slot.insert(EffectiveFile {
                    layer: index,
                    path: path.to_vec(),
                    archive,
                });
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                slot.insert(EffectiveFile {
                    layer: index,
                    path: path.to_vec(),
                    archive,
                });
            }
        }
    }
    Ok(())
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
struct Stamp {
    size: u64,
    modified_seconds: u64,
    modified_nanos: u32,
}

impl Stamp {
    fn read(path: &Path) -> io::Result<Self> {
        Self::of(&fs::metadata(path)?)
    }

    fn of(metadata: &fs::Metadata) -> io::Result<Self> {
        let modified = metadata
            .modified()?
            .duration_since(UNIX_EPOCH)
            .map_err(|_| invalid("content timestamp predates Unix epoch"))?;
        Ok(Self {
            size: metadata.len(),
            modified_seconds: modified.as_secs(),
            modified_nanos: modified.subsec_nanos(),
        })
    }
}

#[derive(Clone, PartialEq)]
struct Vouch {
    words: [u64; 5],
    one_name: bool,
}

impl Vouch {
    fn of(stamp: &generation::Stamp) -> Self {
        Self { words: stamp.words(), one_name: stamp.has_one_name() }
    }

    fn holds(&self, words: [u64; 5], listed: bool) -> bool {
        self.words == words && (self.one_name || !listed)
    }
}

#[derive(Clone)]
struct CachedHash {
    vouch: Vouch,
    hash: [u8; 32],
}

const HASH_CACHE: &str = "content-hashes-v4.bin";
const HASH_CACHE_VERSION: u32 = 4;
const HASH_CACHE_LOCK: &str = "content-hashes.lock";
const EARLIER_HASH_CACHES: [&str; 3] = ["content-hashes-v1.json", "content-hashes-v2.bin", "content-hashes-v3.bin"];

static UNPUBLISHED: std::sync::Mutex<BTreeMap<PathBuf, BTreeMap<String, CachedHash>>> = std::sync::Mutex::new(BTreeMap::new());

fn hash_cache_key() -> crate::disk_cache::Digest {
    let mut key = crate::disk_cache::KeyHasher::new();
    key.update_str("content hashes");
    key.finish()
}

#[derive(Default)]
struct HeldHashes {
    bytes: Vec<u8>,
    slots: Box<[u32]>,
}

impl HeldHashes {
    const HEAD: usize = 8;
    const TAIL: usize = 1 + 40 + 32;

    fn read(path: &Path) -> Option<Self> {
        crate::disk_cache::read_verified(path, HASH_CACHE_VERSION, hash_cache_key())
            .and_then(Self::over)
    }

    fn head() -> Vec<u8> {
        vec![0; Self::HEAD]
    }

    fn put(records: &mut Vec<u8>, key: &str, entry: &CachedHash) {
        records.extend_from_slice(&(key.len() as u32).to_le_bytes());
        records.extend_from_slice(key.as_bytes());
        records.push(u8::from(entry.vouch.one_name));
        for word in entry.vouch.words {
            records.extend_from_slice(&word.to_le_bytes());
        }
        records.extend_from_slice(&entry.hash);
        let count = u64::from_le_bytes(records[..Self::HEAD].try_into().expect("a head")) + 1;
        records[..Self::HEAD].copy_from_slice(&count.to_le_bytes());
    }

    fn over(bytes: Vec<u8>) -> Option<Self> {
        let count = usize::try_from(u64::from_le_bytes(bytes.get(..Self::HEAD)?.try_into().ok()?)).ok()?;
        if count > bytes.len() / Self::TAIL {
            return None;
        }
        let mut held = Self { bytes, slots: vec![0; (count * 2 + 1).next_power_of_two()].into_boxed_slice() };
        let mut at = Self::HEAD;
        for _ in 0..count {
            let (key, _, end) = held.record(at)?;
            std::str::from_utf8(key).ok()?;
            let slot = held.slot(key);
            if held.slots[slot] != 0 {
                return None;
            }
            held.slots[slot] = u32::try_from(at).ok()?;
            at = end;
        }
        (at == held.bytes.len()).then_some(held)
    }

    fn record(&self, at: usize) -> Option<(&[u8], CachedHash, usize)> {
        let length = u32::from_le_bytes(self.bytes.get(at..at.checked_add(4)?)?.try_into().ok()?);
        let key_end = at.checked_add(4)?.checked_add(length as usize)?;
        let end = key_end.checked_add(Self::TAIL)?;
        let (key, tail) = (self.bytes.get(at + 4..key_end)?, self.bytes.get(key_end..end)?);
        let word = |at: usize| u64::from_le_bytes(tail[1 + at * 8..9 + at * 8].try_into().expect("a word"));
        let one_name = match tail[0] {
            0 => false,
            1 => true,
            _ => return None,
        };
        let vouch = Vouch { words: std::array::from_fn(word), one_name };
        Some((key, CachedHash { vouch, hash: tail[41..].try_into().ok()? }, end))
    }

    fn slot(&self, key: &[u8]) -> usize {
        let mask = self.slots.len() - 1;
        let mut at = path_hash(key) as usize & mask;
        while self.slots[at] != 0 && self.record(self.slots[at] as usize).is_none_or(|(held, ..)| held != key) {
            at = (at + 1) & mask;
        }
        at
    }

    fn get(&self, key: &str) -> Option<CachedHash> {
        if self.slots.is_empty() {
            return None;
        }
        match self.slots[self.slot(key.as_bytes())] {
            0 => None,
            at => self.record(at as usize).map(|(_, entry, _)| entry),
        }
    }

    fn records(&self) -> impl Iterator<Item = (&str, CachedHash)> {
        let mut at = Self::HEAD;
        std::iter::from_fn(move || {
            let (key, entry, end) = self.record(at)?;
            at = end;
            Some((std::str::from_utf8(key).ok()?, entry))
        })
    }
}

#[derive(Default)]
struct HashCache<'a> {
    held: HeldHashes,
    waiting: BTreeMap<String, CachedHash>,
    doubted: BTreeSet<PathBuf>,
    entries: BTreeMap<String, CachedHash>,
    dirty: bool,
    cancelled: &'a [&'a AtomicBool],
}

struct Uninstalled {
    drives: BTreeSet<PathBuf>,
    folders: HashMap<PathBuf, bool>,
}

impl Uninstalled {
    fn beside(present: [&Path; 2]) -> Self {
        let drives = present.into_iter().filter_map(|folder| fs::canonicalize(folder).ok()?.ancestors().last().map(Path::to_owned)).collect();
        Self { drives, folders: HashMap::new() }
    }

    fn holds(&mut self, key: &str) -> bool {
        let Some(folder) = Path::new(key.split('\0').nth(1).unwrap_or(key)).parent() else { return false };
        if !folder.ancestors().last().is_some_and(|drive| self.drives.contains(drive)) {
            return false;
        }
        if let Some(gone) = self.folders.get(folder) {
            return *gone;
        }
        let gone = folder.try_exists().is_ok_and(|there| !there);
        self.folders.insert(folder.to_owned(), gone);
        gone
    }
}

impl HashCache<'_> {
    fn load(path: Option<&Path>) -> Self {
        let held = path.and_then(HeldHashes::read);
        let waiting = path.and_then(|path| UNPUBLISHED.lock().unwrap_or_else(|error| error.into_inner()).remove(path)).unwrap_or_default();
        Self {
            dirty: held.is_none() || !waiting.is_empty(),
            held: held.unwrap_or_default(),
            waiting,
            doubted: generation::doubted(),
            ..Self::default()
        }
    }

    fn encode(&self, published: &HeldHashes, mut uninstalled: Uninstalled) -> Vec<u8> {
        let mut records = HeldHashes::head();
        for (key, entry) in &self.entries {
            HeldHashes::put(&mut records, key, entry);
        }
        for (key, entry) in published.records() {
            if !self.entries.contains_key(key) && !uninstalled.holds(key) {
                HeldHashes::put(&mut records, key, &entry);
            }
        }
        for (key, entry) in &self.waiting {
            if !self.entries.contains_key(key) && published.get(key).is_none() && !uninstalled.holds(key) {
                HeldHashes::put(&mut records, key, entry);
            }
        }
        for (key, entry) in self.held.records() {
            if !self.entries.contains_key(key) && !self.waiting.contains_key(key) && published.get(key).is_none() && !uninstalled.holds(key) {
                HeldHashes::put(&mut records, key, &entry);
            }
        }
        records
    }

    fn listed(&self, key: &str, words: [u64; 5]) -> Option<[u8; 32]> {
        self.entry(key).filter(|entry| entry.vouch.holds(words, true)).map(|entry| entry.hash)
    }

    fn known(&self, key: &str, stamp: &generation::Stamp) -> Option<([u8; 32], bool)> {
        let holds = |entry: &CachedHash| entry.vouch.holds(stamp.words(), false);
        if let Some(entry) = self.entry(key).filter(holds) {
            return Some((entry.hash, entry.vouch == Vouch::of(stamp)));
        }
        self.waiting.get(key).filter(|entry| !self.doubts(key) && holds(entry)).map(|entry| (entry.hash, false))
    }

    fn doubts(&self, key: &str) -> bool {
        !self.doubted.is_empty() && self.doubted.contains(Path::new(key.split('\0').nth(1).unwrap_or(key)))
    }

    fn entry(&self, key: &str) -> Option<CachedHash> {
        if self.doubts(key) {
            return None;
        }
        self.entries.get(key).cloned().or_else(|| self.held.get(key))
    }

    fn insert(&mut self, key: String, stamp: &generation::Stamp, hash: [u8; 32]) {
        self.entries.insert(key, CachedHash { vouch: Vouch::of(stamp), hash });
        self.dirty = true;
    }

    fn file(&mut self, path: &Path, stats: &mut HashStats) -> io::Result<[u8; 32]> {
        let probe = self.probe(path)?;
        Ok(self.settle(probe, stats))
    }

    fn probe(&self, path: &Path) -> io::Result<Probe> {
        self.continuing()?;
        let key = text_path(path)?.to_owned();
        let stamp = generation::Stamp::existing(path)?;
        if let Some((hash, settled)) = self.known(&key, &stamp) {
            return Ok(Probe { key, stamp, hash, settled, read: false });
        }
        let (hash, stamp) = generation::digest_file(path)?;
        Ok(Probe { key, stamp, hash, settled: false, read: true })
    }

    fn probe_all(&self, paths: &[PathBuf]) -> Vec<io::Result<Probe>> {
        let priority = job_priority::JobPriority::current();
        crate::parallel::map_entering(
            paths,
            || priority.clone().enter(job_priority::Level::Normal),
            |path| self.probe(path),
        )
    }

    fn continuing(&self) -> io::Result<()> {
        if self
            .cancelled
            .iter()
            .any(|cancelled| cancelled.load(Ordering::Acquire))
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "content verification was stopped",
            ));
        }
        Ok(())
    }

    fn settle(&mut self, probe: Probe, stats: &mut HashStats) -> [u8; 32] {
        stats.files += 1;
        stats.bytes += probe.stamp.length();
        if probe.read {
            stats.files_read += 1;
            stats.bytes_read += probe.stamp.length();
        } else {
            stats.cache_hits += 1;
        }
        if !probe.settled {
            self.insert(probe.key, &probe.stamp, probe.hash);
        }
        probe.hash
    }
}

struct Probe {
    key: String,
    stamp: generation::Stamp,
    hash: [u8; 32],
    settled: bool,
    read: bool,
}

fn digest_reader(input: &mut impl Read) -> io::Result<([u8; 32], u64)> {
    let mut hash = Sha256::new();
    let mut size = 0;
    let mut buffer = [0; 128 * 1024];
    loop {
        let count = input.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
        size += count as u64;
    }
    Ok((hash.finalize().into(), size))
}

#[derive(Deserialize)]
struct LauncherState {
    enabled_mods: Vec<String>,
    disabled_dlcs: Vec<String>,
}

fn find_descriptors(path: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in folder::entries(path)?.iter() {
        if entry.is_link() {
            return Err(invalid("DLC directory contains a symbolic link"));
        }
        if entry.is_directory() {
            find_descriptors(entry.path(), out)?;
        } else if entry.is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "dlc")
        {
            out.push(entry.path().to_owned());
        }
    }
    Ok(())
}

fn sort_descriptors(descriptors: &mut [PathBuf]) -> io::Result<()> {
    for path in descriptors.iter() {
        text_path(path)?;
    }
    descriptors.sort_by(|left, right| {
        left.to_str()
            .unwrap()
            .as_bytes()
            .cmp(right.to_str().unwrap().as_bytes())
    });
    Ok(())
}

fn mod_id(document: &Document, descriptor: &Path) -> io::Result<String> {
    Ok(scalar(document, b"remote_file_id")?
        .filter(|id| !id.is_empty())
        .unwrap_or(
            descriptor
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| invalid("mod descriptor has no Unicode file name"))?
                .to_owned(),
        ))
}

pub(super) struct Ordered<T> {
    pub(super) descriptor: String,
    pub(super) document: Option<Document>,
    pub(super) value: T,
    pub(super) withheld: Option<String>,
}

impl<T> Ordered<T> {
    fn withhold(&mut self, reason: String) {
        self.withheld.get_or_insert(reason);
    }
}

pub(super) fn native_mod_order<T>(mut selected: Vec<Ordered<T>>, shared_names: &mut Vec<(String, Vec<String>)>) -> Vec<Ordered<T>> {
    const MOD_WEIGHT: i64 = 10_000;
    let mut names = Vec::with_capacity(selected.len());
    let mut dependencies = Vec::with_capacity(selected.len());
    for entry in &mut selected {
        let mut listed = Vec::new();
        let mut refusals = Vec::new();
        let name = match &entry.document {
            Some(document) => {
                let mut refusal = None;
                for value in document.get_all(b"dependencies") {
                    let Some(items) = value.items() else {
                        refusal.get_or_insert("dependencies is not a list");
                        continue;
                    };
                    for item in items {
                        match (&item.key, item.value.scalar_str()) {
                            (None, Some(dependency)) => listed.push(dependency.to_owned()),
                            _ => {
                                refusal.get_or_insert("dependencies lists something other than a name");
                            }
                        }
                    }
                }
                if let Some(refusal) = refusal {
                    refusals.push(format!("Mod {}: {refusal}", entry.descriptor));
                }
                match required(document, b"name") {
                    Ok(name) => Some(name),
                    Err(error) => {
                        refusals.push(named_error("Mod", &entry.descriptor, error).to_string());
                        None
                    }
                }
            }
            None => None,
        };
        for refusal in refusals {
            entry.withhold(refusal);
        }
        names.push(name);
        dependencies.push(listed);
    }
    let mut by_name = BTreeMap::<&str, Vec<usize>>::new();
    for (index, name) in names.iter().enumerate() {
        if let Some(name) = name {
            by_name.entry(name).or_default().push(index);
        }
    }
    for (name, indices) in &by_name {
        if indices.len() > 1 {
            let descriptors: Vec<String> = indices.iter().map(|&index| selected[index].descriptor.clone()).collect();
            shared_names.push((
                format!("enabled mods {} share the display name {name:?}; the engine mounts only one", descriptors.join(", ")),
                descriptors,
            ));
        }
    }
    let count = i64::try_from(selected.len()).unwrap_or(i64::MAX);
    let depends_on = |dependent: usize| {
        dependencies[dependent]
            .iter()
            .flat_map(|dependency| by_name.get(dependency.as_str()).into_iter().flatten().copied())
    };
    let mut cut = vec![false; selected.len()];
    for start in 0..selected.len() {
        let mut seen = vec![false; selected.len()];
        let mut stack: Vec<usize> = depends_on(start).collect();
        while let Some(at) = stack.pop() {
            if at == start {
                cut[start] = true;
                break;
            }
            if !std::mem::replace(&mut seen[at], true) {
                stack.extend(depends_on(at));
            }
        }
    }
    let mut weights = vec![MOD_WEIGHT; selected.len()];
    let mut changed = true;
    while changed {
        changed = false;
        for dependent in (0..selected.len()).filter(|&dependent| !cut[dependent]) {
            let weight = weights[dependent];
            for index in depends_on(dependent) {
                if weight <= weights[index] && weights[index] > (MOD_WEIGHT - count).max(0) {
                    weights[index] -= 1;
                    changed = true;
                }
            }
        }
    }
    for (index, cut) in cut.iter().enumerate() {
        if *cut {
            let descriptor = selected[index].descriptor.clone();
            selected[index].withhold(format!("Mod {descriptor}: dependency cycle or chain the engine cannot order"));
        }
    }
    drop(by_name);
    let mut weighted = weights.into_iter().zip(selected).collect::<Vec<_>>();
    weighted.sort_by(|(left, left_mod), (right, right_mod)| {
        left.cmp(right)
            .then_with(|| left_mod.descriptor.as_bytes().cmp(right_mod.descriptor.as_bytes()))
    });
    weighted.into_iter().map(|(_, entry)| entry).collect()
}

fn descriptor_mounts(document: Option<&Document>, user_dir: &Path, workshop: Option<&Path>) -> String {
    let Some(document) = document else {
        return String::new();
    };
    let remote = scalar(document, b"remote_file_id").ok().flatten().filter(|id| !id.is_empty());
    let mut found = Vec::new();
    if let Ok(Some(folder)) = scalar(document, b"path")
        && let Ok(path) = source_path(user_dir, folder.trim_end_matches(['/', '\\']), true, workshop, remote.as_deref(), Location::Folder)
    {
        found.push(path);
    }
    if let Ok(Some(archive)) = scalar(document, b"archive")
        && let Ok(path) = source_path(user_dir, &archive, true, workshop, remote.as_deref(), Location::Archive)
    {
        found.push(path);
    }
    found.iter().filter_map(|path| path.to_str()).collect::<Vec<_>>().join("\n")
}

fn portable_reason(reason: &str, roots: &[(&Path, &str)]) -> String {
    let mut portable = reason.replace(r"\\?\", "");
    for (root, name) in roots {
        let text = root.display().to_string();
        let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
        for spelling in [text.to_owned(), text.replace('\\', "/")] {
            if !spelling.is_empty() {
                portable = portable.replace(&spelling, name);
            }
        }
    }
    let bytes = portable.as_bytes();
    let machine_path = portable.contains(r"\\")
        || portable.contains("//")
        || bytes.windows(3).any(|window| window[0].is_ascii_alphabetic() && window[1] == b':' && matches!(window[2], b'/' | b'\\'));
    if machine_path {
        "its descriptor or files cannot be read as the game reads them; the recorder's log names the cause".to_owned()
    } else {
        portable
    }
}

fn withheld_layer(
    role: LayerRole,
    id: String,
    display_name: String,
    replace_paths: Vec<LayerPath>,
    reason: &str,
    coverage: CoveragePolicy,
    missing: PathBuf,
) -> ResolvedLayer {
    let mut layer = ResolvedLayer {
        replace_paths,
        display_name: Some(display_name),
        art_unmounted: Some(reason.to_owned()),
        ..ResolvedLayer::new(role, id, LayerSource::Folder(missing), coverage)
    };
    withhold(&mut layer, reason);
    layer
}

fn withhold(layer: &mut ResolvedLayer, reason: &str) {
    let recorded = layer.facts.as_ref().map(Facts::layer);
    let pack = facts::Pack::withheld_layer(
        facts::PackLayer {
            role: layer.role,
            id: layer.id.clone(),
            archive: recorded.map_or(matches!(layer.source, LayerSource::Archive(_)), |recorded| recorded.archive),
            hash: recorded.map_or(replay_identity::WITHHELD_LAYER_HASH, |recorded| recorded.hash),
            replace_paths: layer.replace_paths.clone(),
            dlc_name: recorded.and_then(|recorded| recorded.dlc_name.clone()),
            facts: facts::LayerFacts::Withheld(String::new()),
        },
        reason,
    );
    layer.facts = Some(Facts { pack: Arc::new(pack), layer: 0 });
}

fn named_error(kind: &str, id: &str, error: io::Error) -> io::Error {
    io::Error::new(error.kind(), format!("{kind} {id}: {error}"))
}

fn select_recorded_paths<'a>(
    kind: &str,
    ids: impl Iterator<Item = &'a str>,
    candidates: Vec<(String, PathBuf)>,
    key: fn(&str) -> &str,
) -> io::Result<Vec<PathBuf>> {
    let mut available: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for (id, path) in candidates {
        available.entry(key(&id).to_owned()).or_default().push(path);
    }
    ids.map(|id| match available.remove(key(id)).as_deref() {
        Some([path]) => Ok(path.clone()),
        Some(_) => Err(invalid(format!(
            "{kind} {id}: multiple installed descriptors match the recorded id"
        ))),
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("{kind} {id}: recorded layer is missing"),
        )),
    })
    .collect()
}

fn recorded_dlc_paths(game_dir: &Path, recorded: &[Dlc]) -> io::Result<Vec<PathBuf>> {
    let directory = game_dir.join("dlc");
    let mut descriptors = Vec::new();
    if !recorded.is_empty() && directory.try_exists()? {
        find_descriptors(&directory, &mut descriptors)?;
    }
    let candidates: Vec<(String, PathBuf)> = descriptors
        .into_iter()
        .filter_map(|path| {
            let id = path.parent()?.file_name()?.to_str()?.to_owned();
            Some((id, path))
        })
        .collect();
    select_recorded_paths(
        "DLC",
        recorded.iter().map(|dlc| dlc.id.as_str()),
        candidates,
        exact_id,
    )
}

fn listed_mod_descriptor(name: &str) -> bool {
    name.ends_with(".mod")
}

fn names_workshop_item(document: &Document, id: &str) -> bool {
    [b"path".as_slice(), b"archive"].into_iter().any(|key| {
        scalar(document, key).ok().flatten().is_some_and(|value| {
            let parts = windows_parts(&value);
            parts.windows(4).any(|window| {
                window[0].eq_ignore_ascii_case("workshop")
                    && window[1].eq_ignore_ascii_case("content")
                    && same_mod_id(window[3], id)
            })
        })
    })
}

fn recorded_mod_paths(user_dir: &Path, recorded: &[Mod]) -> io::Result<Vec<Result<String, String>>> {
    if recorded.is_empty() {
        return Ok(Vec::new());
    }
    let directory = user_dir.join("mod");
    let mut candidates: BTreeMap<String, Vec<(PathBuf, bool)>> = BTreeMap::new();
    let mut files: BTreeMap<String, PathBuf> = BTreeMap::new();
    if directory.try_exists()? {
        for entry in folder::entries(&directory)?.iter() {
            let path = entry.path().to_owned();
            if !entry.is_file()
                || !listed_mod_descriptor(&entry.file_name().to_string_lossy())
            {
                continue;
            }
            let document = read_document(&path);
            let id = match document.as_ref().map_err(|_| ()).and_then(|document| mod_id(document, &path).map_err(|_| ())) {
                Ok(id) => id,
                Err(()) => text_path(Path::new(entry.file_name()))?.to_owned(),
            };
            let workshop = document.is_ok_and(|document| names_workshop_item(&document, &id));
            files.insert(entry.file_name().to_string_lossy().into_owned(), path.clone());
            candidates.entry(mod_id_key(&id).to_owned()).or_default().push((path, workshop));
        }
    }
    recorded
        .iter()
        .map(|layer| {
            if layer.hash == replay_identity::WITHHELD_LAYER_HASH {
                return Ok(Err("the recording withheld its game facts".to_owned()));
            }
            let found: Vec<(PathBuf, bool)> = candidates
                .remove(mod_id_key(&layer.id))
                .unwrap_or_default()
                .into_iter()
                .filter(|(path, _)| {
                    let file = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                    !recorded.iter().any(|other| other.id != layer.id && other.id == file)
                })
                .collect();
            let path = match found.as_slice() {
                [(path, _)] => path.clone(),
                [] if files.contains_key(&layer.id) => files[&layer.id].clone(),
                [] => {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("Mod {}: recorded layer is missing", layer.id),
                    ));
                }
                several => match several
                    .iter()
                    .filter(|(path, _)| {
                        let file = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                        !recorded.iter().any(|other| other.id != layer.id && other.id == file)
                    })
                    .collect::<Vec<_>>()
                    .as_slice()
                {
                    [(path, _)] => path.clone(),
                    unclaimed => match unclaimed.iter().filter(|(_, workshop)| *workshop).collect::<Vec<_>>().as_slice() {
                        [(path, _)] => path.clone(),
                        _ => {
                            return Ok(Err(format!(
                                "Mod {}: multiple installed descriptors match the recorded id",
                                layer.id
                            )));
                        }
                    },
                },
            };
            normalize_relative(text_path(
                path.strip_prefix(user_dir)
                    .map_err(|_| invalid("mod descriptor escaped user folder"))?,
            )?)
            .map(Ok)
        })
        .collect()
}

fn check_hash(
    changed: &mut Vec<ChangedLayer>,
    kind: &'static str,
    id: &str,
    actual: [u8; 32],
    expected: [u8; 32],
) {
    if actual != expected {
        changed.push(ChangedLayer {
            kind,
            id: id.to_owned(),
            recorded: expected,
            installed: actual,
        });
    }
}

fn builtin_layer(
    role: LayerRole,
    id: String,
    source: LayerSource,
    descriptor: Option<PathBuf>,
    coverage: CoveragePolicy,
) -> io::Result<ResolvedLayer> {
    let descriptor_hash = descriptor
        .as_ref()
        .map(|path| {
            generation::metadata(path).map(|bytes| DescriptorHash {
                bytes: bytes.digest(),
                portable: None,
            })
        })
        .transpose()?;
    Ok(ResolvedLayer {
        descriptor,
        descriptor_hash,
        ..ResolvedLayer::new(role, id, source, coverage)
    })
}

fn append_builtin(
    mut layer: ResolvedLayer,
    prefix: &str,
    vanilla_files: &mut BTreeMap<LayerPath, [u8; 32]>,
    layers: &mut ResolvedLayers,
    cache: &mut HashCache,
    stats: &mut HashStats,
) -> io::Result<()> {
    layer.inventory()?;
    layer.hash(cache, stats)?;
    for (path, digest) in layer.hashes.iter() {
        vanilla_files.insert([prefix.as_bytes(), b"/", path].concat(), *digest);
    }
    if let Some(descriptor) = &layer.descriptor {
        let name = descriptor
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| invalid("built-in descriptor has no Unicode name"))?;
        vanilla_files.insert(
            format!("{prefix}/{name}").into_bytes(),
            layer.descriptor_hash.unwrap().bytes,
        );
    }
    layers.layers.push(layer);
    Ok(())
}

pub fn gather(options: &GatherOptions) -> io::Result<GatheredContent> {
    gather_selected(options, None, &[])
}

pub fn gather_cancellable(
    options: &GatherOptions,
    cancelled: Arc<AtomicBool>,
) -> io::Result<GatheredContent> {
    gather_selected(options, None, &[&*cancelled])
}

pub fn resolve(identity: &Identity, options: &ResolveOptions) -> io::Result<ResolvedContent> {
    resolve_cancellable(identity, options, &[])
}

pub(crate) fn resolve_cancellable(
    identity: &Identity,
    options: &ResolveOptions,
    cancelled: &[&AtomicBool],
) -> io::Result<ResolvedContent> {
    identity.validate()?;
    CoveragePolicy::recorded(identity.coverage_policy)?;
    let content = gather_selected(
        &GatherOptions {
            game_dir: options.game_dir.clone(),
            user_dir: options.user_dir.clone(),
            cache_dir: options.cache_dir.clone(),
            dlc_order: Some(
                identity
                    .dlc
                    .iter()
                    .filter(|dlc| !identity.verification.loaded().is_some_and(|loaded| loaded.absent(true, &dlc.id)))
                    .map(|dlc| dlc.id.clone())
                    .collect(),
            ),
        },
        Some(identity),
        cancelled,
    )?;
    let mut layers = content.layers;
    let mut notes = content.notes;
    let mut loaded = identity.verification.loaded().cloned().unwrap_or_default();
    for (index, layer) in layers.layers.iter().enumerate() {
        if content.withheld.contains_key(&index) {
            loaded.unproven.dlc.retain(|id| *id != layer.id);
            loaded.unproven.mods.retain(|id| !same_mod_id(id, &layer.id));
        }
    }
    notes.extend(layers.follow(&loaded)?);
    layers.finish()?;
    Ok(ResolvedContent {
        layers,
        stats: content.stats,
        changed: content.changed,
        notes,
    })
}

pub fn playback(
    identity: &Identity,
    facts: Result<Arc<facts::Pack>, String>,
    options: &ResolveOptions,
) -> io::Result<ResolvedContent> {
    let options = effective_playback_options(&facts, options);
    let _generation = Generation::inherit();
    identity.validate()?;
    let coverage = CoveragePolicy::recorded(identity.coverage_policy)?;
    let graph = generation::current().expect("playback generation in scope");
    if !options.game_dir.as_os_str().is_empty() {
        graph.watch_root(&options.game_dir, true);
    }
    if !options.user_dir.as_os_str().is_empty() {
        graph.watch_root(&options.user_dir, false);
    }
    let _sharing = folder::Sharing::begin(&graph.listings);
    let game_dir = graph.witnesses.root(&options.game_dir);
    let user_dir = graph.witnesses.root(&options.user_dir);
    if let Some(root) = game_dir.as_deref().and_then(visual::workshop_root) {
        graph.watch_root(&root, false);
    }
    let missing = options.cache_dir.join("art-not-installed");
    let pack = facts
        .and_then(|pack| match pack.binding_differs(identity) {
            Some(why) => Err(why),
            None => Ok(pack),
        })
        .unwrap_or_else(|reason| {
            Arc::new(facts::Pack::withheld(
                identity,
                &reason,
                game_dir.as_deref().map(builtin_roots).unwrap_or_default(),
            ))
        });
    let art_only = !pack.is_install_backed();
    let mut notes = Vec::new();
    if let Some(GameExecutable::Native(_)) = game_dir.as_deref().and_then(GameExecutable::find) {
        notes.push(NATIVE_EXECUTABLE_UNPROVEN.to_owned());
    }
    let mut unshown = Vec::new();
    let mut layers = ResolvedLayers {
        coverage,
        ..ResolvedLayers::default()
    };
    let needs_mods = pack.layers.iter().any(|layer| layer.role == LayerRole::Mod);
    let descriptors = Descriptors::installed(game_dir.as_deref(), user_dir.as_deref(), needs_mods)
        .claiming(identity.mods.iter().map(|recorded| recorded.id.as_str()));
    let loaded = identity.verification.loaded().cloned().unwrap_or_default();
    let absent = |recorded: &facts::PackLayer| match recorded.role {
        LayerRole::Dlc => loaded.absent(true, &recorded.id),
        LayerRole::Mod => loaded.absent(false, &recorded.id),
        _ => false,
    };
    let indexed: Vec<usize> = (0..pack.layers.len()).filter(|&index| !absent(&pack.layers[index])).collect();
    let built = crate::parallel::map(&indexed, |&index| {
        let recorded = &pack.layers[index];
        let installed = match &game_dir {
            Some(game_dir) => {
                installed_source(recorded, &descriptors, game_dir, coverage)
            }
            None => Err("the game folder is not set".to_owned()),
        };
        let mut layer = ResolvedLayer {
            facts: Some(Facts {
                pack: Arc::clone(&pack),
                layer: index,
            }),
            replace_paths: recorded.replace_paths.clone(),
            display_name: Some(layer_display_name(recorded, identity)),
            ..ResolvedLayer::new(recorded.role, recorded.id.clone(), LayerSource::Folder(missing.clone()), coverage)
        };
        let mut local_unshown = None;
        match installed {
            Ok((source, descriptor)) => {
                layer.source = source;
                layer.descriptor = descriptor;
                if let Err(error) = layer.take_inventory(art_only) {
                    let why = error.to_string();
                    local_unshown = Some(format!("{} ({why})", layer_name(recorded, identity)));
                    layer.source = LayerSource::Folder(missing.clone());
                    layer.descriptor = None;
                    layer.files = Default::default();
                    layer.lookup = Default::default();
                    layer.archive_stamp = None;
                    layer.art_unmounted = Some(why.clone());
                    if !art_only {
                        layer.unproven = Some(why.into());
                    }
                } else if art_only && matches!(layer.source, LayerSource::Archive(_)) {
                    Arc::make_mut(&mut layer.files).retain(|path, _| pack.is_art(path));
                    Arc::make_mut(&mut layer.lookup)
                        .folders
                        .retain(|path| pack.is_art(path));
                    if let Some(paths) = &mut layer.inventory_paths {
                        Arc::make_mut(paths).retain(|path| pack.is_art(path));
                    }
                }
            }
            Err(why) => {
                local_unshown = Some(format!("{} ({why})", layer_name(recorded, identity)));
                layer.art_unmounted = Some(why.clone());
                if !art_only {
                    layer.unproven = Some(why.into());
                }
            }
        }
        (index, layer, local_unshown)
    });
    for (index, layer, local_unshown) in built {
        let recorded = &pack.layers[index];
        if let Some(why) = local_unshown {
            unshown.push(why);
        }
        if let Some(reason) = recorded.withheld() {
            notes.push(format!(
                "Game facts of {} are withheld: {reason}",
                layer_name(recorded, identity)
            ));
        }
        if recorded.role == LayerRole::AboveMods {
            layers.above_mods += 1;
        }
        layers.layers.push(layer);
    }
    for recorded in &pack.layers {
        if absent(recorded) {
            notes.push(format!("{} was not loaded by the game, so its files are left out, as the game left them out", layer_name(recorded, identity)));
        }
    }
    let mut stats = HashStats::default();
    let mut changed = Vec::new();
    if pack.is_install_backed() {
        let cache_path = (!options.cache_dir.as_os_str().is_empty()).then(|| {
            let _ = fs::create_dir_all(&options.cache_dir);
            options.cache_dir.join(HASH_CACHE)
        });
        let mut cache = HashCache::load(cache_path.as_deref());
        if let Some(GameExecutable::Windows(executable)) = game_dir.as_deref().and_then(GameExecutable::find)
            && let Ok(actual) = cache.file(&executable, &mut stats)
        {
            check_hash(&mut changed, "Game", WINDOWS_EXECUTABLE, actual, identity.exe_hash);
        } else {
            layers.base_uncompared = true;
        }
        let mut vanilla_files: BTreeMap<LayerPath, [u8; 32]> = BTreeMap::new();
        let mut vanilla_complete = false;
        let mut vanilla_broken = false;
        for layer in &mut layers.layers {
            if layer.art_unmounted.is_some() {
                if matches!(layer.role, LayerRole::Vanilla | LayerRole::Builtin | LayerRole::AboveMods) {
                    vanilla_broken = true;
                }
                continue;
            }
            if let Some(descriptor) = &layer.descriptor
                && layer.descriptor_hash.is_none()
                && let Ok(bytes) = generation::metadata(descriptor)
            {
                let portable = if layer.role == LayerRole::Mod {
                    parser::parse(&bytes).ok().and_then(|document| {
                        let installed_replaces = document
                            .get_all(b"replace_path")
                            .map(|value| {
                                value
                                    .scalar()
                                    .ok_or_else(|| invalid("replace_path is not a scalar"))
                                    .and_then(replace_path)
                            })
                            .collect::<io::Result<Vec<_>>>()
                            .ok()?;
                        portable_descriptor(&document, &installed_replaces).ok()
                    })
                } else {
                    None
                };
                layer.descriptor_hash = Some(DescriptorHash {
                    bytes: bytes.digest(),
                    portable,
                });
            }
            match layer.hash(&mut cache, &mut stats) {
                Ok(actual) => match layer.role {
                    LayerRole::Vanilla => {
                        vanilla_complete = true;
                        for (path, digest) in layer.hashes.iter() {
                            vanilla_files.insert(path.clone(), *digest);
                        }
                    }
                    LayerRole::Builtin | LayerRole::AboveMods => {
                        let prefix = layer.id.as_bytes();
                        for (path, digest) in layer.hashes.iter() {
                            vanilla_files.insert([prefix, b"/", path].concat(), *digest);
                        }
                        if let Some(descriptor) = &layer.descriptor
                            && let Some(name) = descriptor.file_name().and_then(|name| name.to_str())
                            && let Some(desc_hash) = layer.descriptor_hash
                        {
                            vanilla_files.insert(
                                format!("{}/{name}", layer.id).into_bytes(),
                                desc_hash.bytes,
                            );
                        }
                    }
                    LayerRole::Dlc => {
                        if let Some(expected) = identity.dlc.iter().find(|dlc| dlc.id == layer.id) {
                            check_hash(&mut changed, "DLC", &layer.id, actual, expected.hash);
                        }
                    }
                    LayerRole::Mod => {
                        if let Some(expected) = identity.mods.iter().find(|m| same_mod_id(&m.id, &layer.id)) {
                            check_hash(&mut changed, "Mod", &layer.id, actual, expected.hash);
                        }
                    }
                    LayerRole::UserDirectory | LayerRole::Visual => {}
                },
                Err(error) => {
                    if matches!(layer.role, LayerRole::Vanilla | LayerRole::Builtin | LayerRole::AboveMods) {
                        vanilla_broken = true;
                    }
                    let why = format!("content verification failed: {error}");
                    let name = layer.display_name().unwrap_or(&layer.id);
                    notes.push(format!("Content verification of {name} failed: {error}"));
                    if layer.unproven.is_none() {
                        layer.unproven = Some(why.into());
                    }
                }
            }
        }
        match layer_hash(&vanilla_files) {
            Ok(actual) if vanilla_complete && !vanilla_broken => {
                check_hash(&mut changed, "Game", "vanilla", actual, identity.vanilla_hash);
            }
            _ => layers.base_uncompared = true,
        }
        if cache.dirty
            && let Some(path) = cache_path
            && let Err(error) = publish_hash_cache(&path, cache, [&options.game_dir, &options.user_dir])
        {
            stats.cache_unsaved = Some(error.to_string());
        }
    }
    notes.extend(layers.follow(&loaded)?);
    layers.finish()?;
    if !options.cache_dir.as_os_str().is_empty() {
        layers.set_cache_dir(&options.cache_dir);
    }
    for layer in &mut layers.layers {
        layer.release_files();
    }
    if pack.is_install_backed() {
        notes.push(
            "Game and mod files (definitions, localisation, the map and artwork) come from the game installed now, matched against the recording's recorded mod stack."
                .to_owned(),
        );
        if !unshown.is_empty() {
            notes.push(format!(
                "Game and mod files of {} are not installed, so definitions, names, the map and artwork from them cannot be read.",
                unshown.join("; ")
            ));
        }
    } else {
        notes.push(
            "Artwork, fonts and sounds come from the game installed now, not from the recording; names, numbers and the map are the recording's own, except text a chosen visual mod replaces on the map."
                .to_owned(),
        );
        if !unshown.is_empty() {
            notes.push(format!(
                "Artwork of {} is not installed, so placeholders are shown.",
                unshown.join("; ")
            ));
        }
    }
    if let Err(reason) = pack.tables() {
        notes.push(format!(
            "The game's executable tables are withheld: {reason}"
        ));
    }
    Ok(ResolvedContent {
        layers,
        stats,
        changed,
        notes,
    })
}

enum SharedPlaybackEntry {
    Building(Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>),
    Ready(std::sync::Weak<ResolvedContent>),
}

static SHARED_PLAYBACK: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashMap<[u8; 32], ([u8; 32], SharedPlaybackEntry)>>,
> = std::sync::OnceLock::new();

pub fn release_playback_caches() {
    let Some(cache) = SHARED_PLAYBACK.get() else {
        return;
    };
    let live: Vec<Arc<ResolvedContent>> = {
        let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
        map.retain(|_, (_, entry)| match entry {
            SharedPlaybackEntry::Building(_) => true,
            SharedPlaybackEntry::Ready(weak) => weak.strong_count() > 0,
        });
        map.values()
            .filter_map(|(_, entry)| match entry {
                SharedPlaybackEntry::Ready(weak) => weak.upgrade(),
                SharedPlaybackEntry::Building(_) => None,
            })
            .collect()
    };
    for content in live {
        content.layers.release_caches();
    }
}

pub fn playback_shared(
    identity: &Identity,
    facts: Result<Arc<facts::Pack>, String>,
    options: &ResolveOptions,
) -> io::Result<Arc<ResolvedContent>> {
    let options = effective_playback_options(&facts, options);
    use std::collections::HashMap;
    use std::sync::{Condvar, Mutex};
    struct Guard<'a> {
        cache: &'a Mutex<HashMap<[u8; 32], ([u8; 32], SharedPlaybackEntry)>>,
        key: [u8; 32],
        wait: Arc<(Mutex<bool>, Condvar)>,
        armed: bool,
    }
    impl Drop for Guard<'_> {
        fn drop(&mut self) {
            if self.armed {
                let mut map = self.cache.lock().unwrap_or_else(|error| error.into_inner());
                if matches!(map.get(&self.key), Some((_, SharedPlaybackEntry::Building(held))) if Arc::ptr_eq(held, &self.wait)) {
                    map.remove(&self.key);
                }
            }
            let (done, signal) = &*self.wait;
            *done.lock().unwrap_or_else(|error| error.into_inner()) = true;
            signal.notify_all();
        }
    }
    let (base_key, key) = {
        let mut hasher = Sha256::new();
        let identity_text = format!("{identity:?}");
        hasher.update((identity_text.len() as u64).to_le_bytes());
        hasher.update(identity_text.as_bytes());
        match &facts {
            Ok(pack) => {
                hasher.update([1]);
                hasher.update(pack.fingerprint());
            }
            Err(reason) => {
                hasher.update([0]);
                hasher.update((reason.len() as u64).to_le_bytes());
                hasher.update(reason.as_bytes());
            }
        }
        for path in [&options.game_dir, &options.user_dir] {
            let bytes = path.as_os_str().as_encoded_bytes();
            hasher.update((bytes.len() as u64).to_le_bytes());
            hasher.update(bytes);
        }
        let base: [u8; 32] = hasher.clone().finalize().into();
        let cache_bytes = options.cache_dir.as_os_str().as_encoded_bytes();
        hasher.update((cache_bytes.len() as u64).to_le_bytes());
        hasher.update(cache_bytes);
        let full: [u8; 32] = hasher.finalize().into();
        (base, full)
    };
    let cache = SHARED_PLAYBACK.get_or_init(Mutex::default);
    let wait = loop {
        enum Lookup {
            Exact(Arc<ResolvedContent>),
            Sibling(Arc<ResolvedContent>),
            Wait(Arc<(Mutex<bool>, Condvar)>),
        }
        let existing = {
            let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
            map.retain(|_, (_, entry)| match entry {
                SharedPlaybackEntry::Building(_) => true,
                SharedPlaybackEntry::Ready(weak) => weak.strong_count() > 0,
            });
            match map.get(&key) {
                Some((_, SharedPlaybackEntry::Ready(weak))) => match weak.upgrade() {
                    Some(shared) => Lookup::Exact(shared),
                    None => {
                        let wait = Arc::new((Mutex::new(false), Condvar::new()));
                        map.insert(key, (base_key, SharedPlaybackEntry::Building(Arc::clone(&wait))));
                        break wait;
                    }
                },
                Some((_, SharedPlaybackEntry::Building(wait))) => Lookup::Wait(Arc::clone(wait)),
                None => {
                    let sibling = map.values().find_map(|(entry_base, entry)| {
                        if *entry_base != base_key {
                            return None;
                        }
                        match entry {
                            SharedPlaybackEntry::Ready(weak) => weak.upgrade(),
                            SharedPlaybackEntry::Building(_) => None,
                        }
                    });
                    if let Some(sibling) = sibling {
                        Lookup::Sibling(sibling)
                    } else {
                        let wait = Arc::new((Mutex::new(false), Condvar::new()));
                        map.insert(key, (base_key, SharedPlaybackEntry::Building(Arc::clone(&wait))));
                        break wait;
                    }
                }
            }
        };
        match existing {
            Lookup::Exact(shared) => {
                if shared.layers.layers.iter().all(|l| l.art_unmounted.is_none())
                    && !shared.layers.is_unsound()
                    && shared.layers.admit_generation().is_ok()
                {
                    return Ok(shared);
                }
                let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
                if matches!(map.get(&key), Some((_, SharedPlaybackEntry::Ready(weak))) if weak.upgrade().is_some_and(|held| Arc::ptr_eq(&held, &shared))) {
                    map.remove(&key);
                }
            }
            Lookup::Sibling(sibling) => {
                if sibling.layers.layers.iter().all(|l| l.art_unmounted.is_none())
                    && !sibling.layers.is_unsound()
                    && sibling.layers.admit_generation().is_ok()
                {
                    let mut forked_layers = sibling.layers.clone();
                    forked_layers.recorded_projection = Default::default();
                    forked_layers.uncovered_reads = Default::default();
                    forked_layers.derived = Default::default();
                    forked_layers.cache_dir = Default::default();
                    forked_layers.set_cache_dir(&options.cache_dir);
                    let forked = Arc::new(ResolvedContent {
                        layers: forked_layers,
                        stats: sibling.stats.clone(),
                        changed: sibling.changed.clone(),
                        notes: sibling.notes.clone(),
                    });
                    let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
                    map.insert(key, (base_key, SharedPlaybackEntry::Ready(Arc::downgrade(&forked))));
                    return Ok(forked);
                }
                let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
                if map.contains_key(&key) {
                    continue;
                }
                let wait = Arc::new((Mutex::new(false), Condvar::new()));
                map.insert(key, (base_key, SharedPlaybackEntry::Building(Arc::clone(&wait))));
                break wait;
            }
            Lookup::Wait(wait) => {
                let (done, signal) = &*wait;
                let mut finished = done.lock().unwrap_or_else(|error| error.into_inner());
                while !*finished {
                    finished = signal.wait(finished).unwrap_or_else(|error| error.into_inner());
                }
            }
        }
    };
    let mut guard = Guard { cache, key, wait, armed: true };
    let built = Arc::new(playback(identity, facts, &options)?);
    {
        let mut map = cache.lock().unwrap_or_else(|error| error.into_inner());
        map.insert(key, (base_key, SharedPlaybackEntry::Ready(Arc::downgrade(&built))));
        guard.armed = false;
    }
    Ok(built)
}

fn layer_display_name(layer: &facts::PackLayer, identity: &Identity) -> String {
    match layer.role {
        LayerRole::Vanilla => "base game".to_owned(),
        LayerRole::Dlc => layer
            .dlc_name
            .clone()
            .unwrap_or_else(|| layer.id.clone()),
        LayerRole::Mod => identity
            .mods
            .iter()
            .find(|recorded| same_mod_id(&recorded.id, &layer.id))
            .map_or_else(|| layer.id.clone(), |recorded| recorded.display_name.clone()),
        _ => layer.id.clone(),
    }
}

fn layer_name(layer: &facts::PackLayer, identity: &Identity) -> String {
    match layer.role {
        LayerRole::Vanilla => "the base game".to_owned(),
        LayerRole::Dlc => format!("DLC {}", layer.id),
        LayerRole::Mod => identity
            .mods
            .iter()
            .find(|recorded| same_mod_id(&recorded.id, &layer.id))
            .map_or_else(
                || format!("mod {}", layer.id),
                |recorded| format!("mod {}", recorded.display_name),
            ),
        _ => format!("the game's {}", layer.id),
    }
}

fn builtin_roots(game_dir: &Path) -> Vec<(LayerRole, String)> {
    let mut roots = Vec::new();
    let mut integrated = Vec::new();
    if find_descriptors(&game_dir.join("integrated_dlc"), &mut integrated).is_ok()
        && sort_descriptors(&mut integrated).is_ok()
    {
        for descriptor in integrated {
            if let Some(prefix) = descriptor
                .parent()
                .and_then(|parent| parent.strip_prefix(game_dir).ok())
                .and_then(|relative| relative.to_str())
                .and_then(|relative| normalize_relative(relative).ok())
            {
                roots.push((LayerRole::Builtin, prefix));
            }
        }
    }
    if game_dir.join("tweakergui_assets").is_dir() {
        roots.push((LayerRole::AboveMods, "tweakergui_assets".to_owned()));
    } else if game_dir.join("tweakergui_assets.zip").is_file() {
        roots.push((LayerRole::AboveMods, "tweakergui_assets.zip".to_owned()));
    }
    roots
}

#[derive(Default)]
struct Descriptors {
    dlc: BTreeMap<String, Vec<PathBuf>>,
    mods: Vec<visual::Candidate>,
    claimed: BTreeSet<String>,
}

impl Descriptors {
    fn installed(game_dir: Option<&Path>, user_dir: Option<&Path>, needs_mods: bool) -> Self {
        let read_dlc = || {
            let mut dlc_map: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
            let mut dlc = Vec::new();
            if let Some(game_dir) = game_dir
                && find_descriptors(&game_dir.join("dlc"), &mut dlc).is_ok()
            {
                for path in dlc {
                    if let Some(id) = path
                        .parent()
                        .and_then(Path::file_name)
                        .and_then(|name| name.to_str())
                    {
                        dlc_map.entry(id.to_owned()).or_default().push(path);
                    }
                }
            }
            dlc_map
        };
        if !needs_mods {
            return Self {
                dlc: read_dlc(),
                mods: Vec::new(),
                claimed: BTreeSet::new(),
            };
        }
        let (dlc, mods) = std::thread::scope(|scope| {
            let h_mods = crate::parallel::spawn(scope, || {
                visual::discover_installed(game_dir, user_dir, &AtomicBool::new(false))
                    .unwrap_or_default()
            });
            let dlc = read_dlc();
            let mods = crate::parallel::join(h_mods);
            (dlc, mods)
        });
        Self { dlc, mods, claimed: BTreeSet::new() }
    }

    fn claiming<'a>(mut self, ids: impl IntoIterator<Item = &'a str>) -> Self {
        self.claimed = ids.into_iter().map(str::to_owned).collect();
        self
    }

    fn find_mod(&self, id: &str) -> Result<(LayerSource, Option<PathBuf>), String> {
        let matched: Vec<&visual::Candidate> = self
            .mods
            .iter()
            .filter(|candidate| {
                let file = candidate.descriptor.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                !(candidate.launcher_descriptor() && file != id && self.claimed.contains(&file))
            })
            .filter(|candidate| {
                same_mod_id(&candidate.item.recorded_id, id)
                    || candidate.workshop_item.as_deref().is_some_and(|item| same_mod_id(item, id))
            })
            .collect();
        let by_file = || {
            let named: Vec<&visual::Candidate> = self
                .mods
                .iter()
                .filter(|candidate| candidate.descriptor.file_name().is_some_and(|name| name.to_string_lossy() == id))
                .collect();
            match named.as_slice() {
                [candidate] => Self::installed_candidate(candidate),
                _ => Err("not installed".to_owned()),
            }
        };
        match matched.as_slice() {
            [candidate] => Self::installed_candidate(candidate),
            [] => by_file(),
            several => match several
                .iter()
                .filter(|candidate| candidate.workshop_item.as_deref().is_some_and(|item| same_mod_id(item, id)))
                .collect::<Vec<_>>()
                .as_slice()
            {
                [candidate] => Self::installed_candidate(candidate),
                _ => Err("several installed descriptors have its id".to_owned()),
            },
        }
    }

    fn installed_candidate(candidate: &visual::Candidate) -> Result<(LayerSource, Option<PathBuf>), String> {
        if let Some(problem) = &candidate.item.problem {
            return Err(problem.clone());
        }
        let source = candidate
            .source
            .clone()
            .ok_or_else(|| "not installed".to_owned())?;
        let descriptor = (!candidate.descriptor.as_os_str().is_empty())
            .then(|| candidate.descriptor.clone());
        Ok((source, descriptor))
    }
}

fn installed_source(
    layer: &facts::PackLayer,
    descriptors: &Descriptors,
    game_dir: &Path,
    coverage: CoveragePolicy,
) -> Result<(LayerSource, Option<PathBuf>), String> {
    let one = |found: Option<&Vec<PathBuf>>| match found.map(Vec::as_slice) {
        Some([path]) => Ok(path.clone()),
        Some(_) => Err("several installed descriptors have its id".to_owned()),
        None => Err("not installed".to_owned()),
    };
    let found = match layer.role {
        LayerRole::Vanilla => return Ok((LayerSource::Folder(game_dir.to_owned()), None)),
        LayerRole::Builtin | LayerRole::AboveMods => {
            let path = game_dir.join(&layer.id);
            return if path.is_dir() {
                let descriptor = (layer.role == LayerRole::Builtin).then(|| {
                    let mut found = Vec::new();
                    let _ = find_descriptors(&path, &mut found);
                    let _ = sort_descriptors(&mut found);
                    found.into_iter().next()
                }).flatten();
                Ok((LayerSource::Folder(path), descriptor))
            } else if path.is_file() {
                Ok((LayerSource::Archive(path), None))
            } else {
                Err("not installed".to_owned())
            };
        }
        LayerRole::Dlc => {
            let path = one(descriptors.dlc.get(&layer.id))?;
            descriptor_layer(layer.id.clone(), path, game_dir, false, None, coverage)
        }
        LayerRole::Mod => return descriptors.find_mod(&layer.id),
        LayerRole::UserDirectory | LayerRole::Visual => {
            return Err("not a recorded layer".to_owned());
        }
    };
    found
        .map(|(resolved, _)| (resolved.source, resolved.descriptor))
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => "not installed".to_owned(),
            _ => error.to_string(),
        })
}

fn gather_selected(
    options: &GatherOptions,
    recorded: Option<&Identity>,
    cancelled: &[&AtomicBool],
) -> io::Result<GatheredContent> {
    let coverage = recorded
        .map(|identity| CoveragePolicy::recorded(identity.coverage_policy))
        .transpose()?
        .unwrap_or_default();
    let started = Instant::now();
    let game_dir = fs::canonicalize(&options.game_dir)?;
    let workshop = visual::workshop_root(&game_dir);
    let user_dir = fs::canonicalize(&options.user_dir)?;
    let (launcher, language) = if let Some(identity) = recorded {
        (
            LauncherState {
                enabled_mods: Vec::new(),
                disabled_dlcs: Vec::new(),
            },
            identity.language.clone(),
        )
    } else {
        (
            serde_json::from_slice(&fs::read(user_dir.join("dlc_load.json"))?)?,
            required(&read_document(&user_dir.join("settings.txt"))?, b"language")?,
        )
    };
    let _ = fs::create_dir_all(&options.cache_dir);
    let cache_path = options.cache_dir.join(HASH_CACHE);
    static UNHASHED: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let mut cache = HashCache::load(Some(&cache_path));
    let unread = cache.held.records().next().is_none() && cache.waiting.is_empty();
    let first = unread.then(|| UNHASHED.lock().unwrap_or_else(|error| error.into_inner()));
    if first.is_some() {
        cache = HashCache::load(Some(&cache_path));
    }
    cache.cancelled = cancelled;
    let result = (|| {
        let mut stats = HashStats::default();
        let mut changed = Vec::new();
        let mut notes = Vec::new();
        if let Some(identity) = recorded {
            match GameExecutable::find(&game_dir) {
                Some(GameExecutable::Windows(executable)) => check_hash(
                    &mut changed,
                    "Game",
                    WINDOWS_EXECUTABLE,
                    cache.file(&executable, &mut stats)?,
                    identity.exe_hash,
                ),
                Some(GameExecutable::Native(_)) => notes.push(NATIVE_EXECUTABLE_UNPROVEN.to_owned()),
                None => {
                    let missing = fs::metadata(game_dir.join(WINDOWS_EXECUTABLE)).err().unwrap_or_else(|| io::ErrorKind::NotFound.into());
                    return Err(named_error("Game", WINDOWS_EXECUTABLE, missing));
                }
            }
        }
        let mut vanilla = ResolvedLayer {
            display_name: Some("base game".to_owned()),
            ..ResolvedLayer::new(LayerRole::Vanilla, "vanilla".into(), LayerSource::Folder(game_dir.clone()), coverage)
        };
        vanilla.inventory()?;
        vanilla.hash(&mut cache, &mut stats)?;
        let mut vanilla_files = (*vanilla.hashes).clone();
        let mut layers = ResolvedLayers {
            context: [0; 32],
            base_uncompared: false,
            recorded_projection: Default::default(),
            generation: Default::default(),
            coverage,
            layers: vec![vanilla],
            effective: Arc::new(EffectiveList::default()),
            uncovered_reads: Default::default(),
            derived: Default::default(),
            cache_dir: Default::default(),
            read_trace: None,
            above_mods: 0,
            presentation: None,
            presentation_defines: None,
            defines_visible: false,
            aircraft_catalogue_scope: false,
            overlay_reads: Default::default(),
        };
        let mut order_notes = Vec::new();
        if recorded.is_none() {
            let mut user_layer = builtin_layer(
                LayerRole::UserDirectory,
                "user directory".into(),
                LayerSource::Folder(user_dir.clone()),
                None,
                coverage,
            )?;
            user_layer.inventory()?;
            if !user_layer.files.is_empty() {
                order_notes.push(OrderNote::whole(format!("The game's mounted user directory contains {} covered files outside the declared content layers", user_layer.files.len())));
                user_layer.hash(&mut cache, &mut stats)?;
            }
            layers.layers.push(user_layer);
        }
        let integrated_dir = game_dir.join("integrated_dlc");
        if integrated_dir.try_exists()? {
            let mut integrated = Vec::new();
            find_descriptors(&integrated_dir, &mut integrated)?;
            sort_descriptors(&mut integrated)?;
            for descriptor in integrated {
                let parent = descriptor
                    .parent()
                    .ok_or_else(|| invalid("integrated descriptor has no parent"))?
                    .to_owned();
                let prefix = normalize_relative(text_path(
                    parent
                        .strip_prefix(&game_dir)
                        .map_err(|_| invalid("integrated content escaped game folder"))?,
                )?)?;
                let layer = builtin_layer(
                    LayerRole::Builtin,
                    prefix.clone(),
                    LayerSource::Folder(parent),
                    Some(descriptor),
                    coverage,
                )?;
                append_builtin(
                    layer,
                    &prefix,
                    &mut vanilla_files,
                    &mut layers,
                    &mut cache,
                    &mut stats,
                )?;
            }
        }
        let mut descriptors = if let Some(identity) = recorded {
            let loaded = identity.verification.loaded();
            let mounted: Vec<Dlc> = identity.dlc.iter().filter(|dlc| !loaded.is_some_and(|loaded| loaded.absent(true, &dlc.id))).cloned().collect();
            recorded_dlc_paths(&game_dir, &mounted)?
        } else {
            let mut paths = Vec::new();
            find_descriptors(&game_dir.join("dlc"), &mut paths)?;
            paths
        };
        sort_descriptors(&mut descriptors)?;
        let disabled = launcher
            .disabled_dlcs
            .iter()
            .map(|path| normalize_relative(path))
            .collect::<io::Result<BTreeSet<_>>>()?;
        let mut dlc_layers = BTreeMap::new();
        let mut discovered_order = Vec::new();
        let mut dependent = Vec::new();
        for path in descriptors {
            let relative = normalize_relative(text_path(
                path.strip_prefix(&game_dir)
                    .map_err(|_| invalid("DLC descriptor escaped game folder"))?,
            )?)?;
            if disabled.contains(&relative) {
                continue;
            }
            let id = path
                .parent()
                .and_then(Path::file_name)
                .and_then(|name| name.to_str())
                .ok_or_else(|| invalid("DLC descriptor lacks a folder id"))?
                .to_owned();
            let (mut layer, document) =
                descriptor_layer(id.clone(), path, &game_dir, false, None, coverage)
                    .map_err(|error| named_error("DLC", &id, error))?;
            if document
                .get(b"dependencies")
                .is_some_and(|value| value.items().is_none_or(|items| !items.is_empty()))
            {
                dependent.push(id.clone());
            }
            layer
                .inventory()
                .map_err(|error| named_error("DLC", &id, error))?;
            let dlc = Dlc {
                id: id.clone(),
                hash: layer
                    .hash(&mut cache, &mut stats)
                    .map_err(|error| named_error("DLC", &id, error))?,
                declared_checksum: scalar(&document, b"checksum")?,
            };
            if let Some(identity) = recorded {
                let expected = identity
                    .dlc
                    .iter()
                    .find(|dlc| dlc.id == id)
                    .ok_or_else(|| {
                        invalid(format!("DLC {id}: descriptor id changed during resolution"))
                    })?;
                check_hash(&mut changed, "DLC", &id, dlc.hash, expected.hash);
            }
            discovered_order.push(id.clone());
            if dlc_layers.insert(id, (layer, dlc)).is_some() {
                return Err(invalid("multiple DLC descriptors have the same folder id"));
            }
        }
        let order = options.dlc_order.as_ref().unwrap_or(&discovered_order);
        let mut dlc = Vec::new();
        for id in order {
            let (layer, identity) = dlc_layers.remove(id).ok_or_else(|| {
                invalid(format!(
                    "DLC mount order names a missing, disabled or repeated layer: {id}"
                ))
            })?;
            layers.layers.push(layer);
            dlc.push(identity);
        }
        if !dlc_layers.is_empty() {
            return Err(invalid("DLC mount order omits enabled installed layers"));
        }
        if !dependent.is_empty() && options.dlc_order.is_none() {
            order_notes.push(OrderNote {
                text: format!("DLC {} have dependencies, which can change mount order, so the recording follows the order the game mounted them in", dependent.join(", ")),
                layers: Some(replay_identity::Roster { dlc: dependent, mods: Vec::new() }),
            });
        }
        let enabled: Vec<Result<String, String>> = match recorded {
            Some(identity) => recorded_mod_paths(&user_dir, &identity.mods)?,
            None => launcher.enabled_mods.into_iter().map(Ok).collect(),
        };
        let mut selected = Vec::new();
        for (index, descriptor) in enabled.into_iter().enumerate() {
            let descriptor = match descriptor {
                Ok(descriptor) => descriptor,
                Err(reason) => {
                    selected.push(Ordered { descriptor: String::new(), document: None, value: None, withheld: Some(reason) });
                    continue;
                }
            };
            let Ok(descriptor) = normalize_relative(&descriptor) else {
                let name = descriptor.rsplit(['/', '\\']).next().unwrap_or_default();
                order_notes.push(OrderNote::naming_none(format!(
                    "enabled mod descriptor {name:?} is not a path in mod/, where the game lists mods, so the game does not mount it"
                )));
                continue;
            };
            if !descriptor.split_once('/').is_some_and(|(folder, file)| {
                folder.eq_ignore_ascii_case("mod") && !file.contains('/')
            }) {
                order_notes.push(OrderNote::naming_none(format!(
                    "enabled mod descriptor {descriptor} is not directly in mod/, where the game lists mods, so the game does not mount it"
                )));
                continue;
            }
            if !listed_mod_descriptor(&descriptor) {
                order_notes.push(OrderNote::naming_none(format!(
                    "enabled mod descriptor {descriptor} does not end in .mod, the suffix the game lists mods by, so the game does not mount it"
                )));
                continue;
            }
            let path = user_dir.join(&descriptor);
            let requested_id = recorded
                .map(|identity| identity.mods[index].id.as_str())
                .unwrap_or(&descriptor);
            selected.push(
                match descriptor_layer(String::new(), path.clone(), &user_dir, true, workshop.as_deref(), coverage) {
                    Ok((layer, document)) => Ordered { descriptor, document: Some(document), value: Some(layer), withheld: None },
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
                    Err(error) => Ordered {
                        withheld: Some(named_error("Mod", requested_id, error).to_string()),
                        descriptor,
                        document: read_document(&path).ok(),
                        value: None,
                    },
                },
            );
        }
        let mut shared_names = Vec::new();
        if recorded.is_none() {
            selected = native_mod_order(selected, &mut shared_names);
        }
        let mut mods = Vec::new();
        let mut mod_ids = BTreeSet::new();
        let mut mod_descriptors = Vec::new();
        let mut withheld = BTreeMap::new();
        let mut withheld_causes = BTreeMap::new();
        let mut unmounted = BTreeMap::new();
        let missing = options.cache_dir.join("art-not-installed");
        let mut ids_of = BTreeMap::new();
        let mut keepers: BTreeMap<String, Vec<(usize, bool)>> = BTreeMap::new();
        if recorded.is_none() {
            for (index, enabled) in selected.iter().enumerate() {
                if let Some(document) = &enabled.document
                    && let Ok(id) = mod_id(document, Path::new(&enabled.descriptor))
                {
                    keepers.entry(mod_id_key(&id).to_owned()).or_default().push((index, names_workshop_item(document, &id)));
                }
            }
        }
        let keeper = |id: &str| {
            let claims = keepers.get(mod_id_key(id))?;
            match claims.iter().filter(|(_, workshop)| *workshop).collect::<Vec<_>>().as_slice() {
                [(index, _)] => Some(*index),
                _ => claims.first().map(|(index, _)| *index),
            }
        };
        for (index, enabled) in selected.into_iter().enumerate() {
            let Ordered { descriptor, document, value: layer, withheld: mut reason } = enabled;
            let file = Path::new(&descriptor)
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default()
                .to_owned();
            let recorded_mod = recorded.map(|identity| &identity.mods[index]);
            if recorded.zip(recorded_mod).is_some_and(|(identity, recorded)| identity.verification.loaded().is_some_and(|loaded| loaded.absent(false, &recorded.id))) {
                continue;
            }
            if let (Some(expected), Some(document), None) = (recorded_mod, &document, &reason)
                && let Ok(found) = mod_id(document, Path::new(&descriptor))
                && !same_mod_id(&found, &expected.id)
                && file != expected.id
            {
                return Err(invalid(format!(
                    "Mod {}: descriptor id changed during resolution to {found}",
                    expected.id
                )));
            }
            let id = match (recorded_mod, &document) {
                (Some(expected), _) => expected.id.clone(),
                (None, Some(document)) => match mod_id(document, Path::new(&descriptor)) {
                    Ok(id) if replay_identity::layer_id_is_valid(&id) => id,
                    Ok(id) => {
                        reason.get_or_insert_with(|| format!("its remote_file_id {id:?} is not one identifier"));
                        file.clone()
                    }
                    Err(error) => {
                        reason.get_or_insert_with(|| error.to_string());
                        file.clone()
                    }
                },
                (None, None) => file.clone(),
            };
            let id = if keeper(&id).is_none_or(|keeper| keeper == index) && mod_ids.insert(mod_id_key(&id).to_owned()) {
                id
            } else {
                reason.get_or_insert_with(|| format!("another enabled mod already has its id {id}"));
                let mut unique = file.clone();
                let mut suffix = index;
                while !mod_ids.insert(mod_id_key(&unique).to_owned()) {
                    unique = format!("{file}#{suffix}");
                    suffix += 1;
                }
                unique
            };
            ids_of.insert(descriptor, id.clone());
            mod_descriptors.push(file.clone());
            let display_name = match (recorded_mod, &document) {
                (Some(expected), _) => expected.display_name.clone(),
                (None, Some(document)) => required(document, b"name").unwrap_or_else(|error| {
                    reason.get_or_insert_with(|| error.to_string());
                    file.clone()
                }),
                (None, None) => file,
            };
            let declared_version = match (recorded_mod, &document) {
                (Some(expected), _) => expected.declared_version.clone(),
                (None, Some(document)) => scalar(document, b"version").unwrap_or_else(|error| {
                    reason.get_or_insert_with(|| error.to_string());
                    None
                }).unwrap_or_default(),
                (None, None) => String::new(),
            };
            let mut layer = layer;
            let hash = match &mut layer {
                Some(layer) => {
                    layer.id = id.clone();
                    let hashed = layer
                        .inventory()
                        .and_then(|()| layer.hash(&mut cache, &mut stats))
                        .map_err(|error| named_error("Mod", &id, error));
                    match hashed {
                        Ok(hash) => Some(hash),
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => return Err(error),
                        Err(error) => {
                            reason = Some(error.to_string());
                            None
                        }
                    }
                }
                None => None,
            };
            let portable = |cause: &str| {
                portable_reason(
                    cause,
                    &[(user_dir.as_path(), "the user folder"), (game_dir.as_path(), "the game folder"), (options.cache_dir.as_path(), "the cache folder")]
                        .into_iter()
                        .chain(workshop.as_deref().map(|root| (root, "the Workshop folder")))
                        .collect::<Vec<_>>(),
                )
            };
            let hash = match (hash, reason) {
                (Some(hash), reason) => {
                    if let Some(expected) = recorded_mod {
                        check_hash(&mut changed, "Mod", &id, hash, expected.hash);
                    }
                    if let Some(reason) = reason {
                        order_notes.push(OrderNote {
                            text: format!("mod {display_name} is recorded, but the game's handling of its descriptor is unproven: {}", portable(&reason)),
                            layers: Some(replay_identity::Roster { dlc: Vec::new(), mods: vec![id.clone()] }),
                        });
                    }
                    layers.layers.push(layer.expect("a hashed mod has its layer"));
                    hash
                }
                (None, reason) => {
                    let cause = reason.unwrap_or_else(|| "its content could not be read".to_owned());
                    let reason = portable(&cause);
                    let (mount, replace_paths) = match &layer {
                        Some(layer) => {
                            let (LayerSource::Folder(path) | LayerSource::Archive(path)) = &layer.source;
                            (path.to_str().unwrap_or_default().to_owned(), layer.replace_paths.clone())
                        }
                        None => (descriptor_mounts(document.as_ref(), &user_dir, workshop.as_deref()), Vec::new()),
                    };
                    unmounted.insert(layers.layers.len(), mount);
                    withheld_causes.insert(layers.layers.len(), cause);
                    withheld.insert(layers.layers.len(), reason.clone());
                    layers.layers.push(withheld_layer(
                        LayerRole::Mod,
                        id.clone(),
                        display_name.clone(),
                        replace_paths,
                        &reason,
                        coverage,
                        missing.clone(),
                    ));
                    replay_identity::WITHHELD_LAYER_HASH
                }
            };
            mods.push(Mod {
                id,
                display_name,
                declared_version,
                hash,
            });
        }
        for (text, descriptors) in shared_names {
            let mods = descriptors.iter().filter_map(|descriptor| ids_of.get(descriptor).cloned()).collect();
            order_notes.push(OrderNote { text, layers: Some(replay_identity::Roster { dlc: Vec::new(), mods }) });
        }
        let tweaker_folder = game_dir.join("tweakergui_assets");
        let tweaker_archive = game_dir.join("tweakergui_assets.zip");
        let tweaker = if tweaker_folder.is_dir() {
            Some(("tweakergui_assets", LayerSource::Folder(tweaker_folder)))
        } else if tweaker_archive.is_file() {
            Some((
                "tweakergui_assets.zip",
                LayerSource::Archive(tweaker_archive),
            ))
        } else {
            None
        };
        if let Some((prefix, source)) = tweaker {
            let layer = builtin_layer(LayerRole::AboveMods, prefix.into(), source, None, coverage)?;
            append_builtin(
                layer,
                prefix,
                &mut vanilla_files,
                &mut layers,
                &mut cache,
                &mut stats,
            )?;
            layers.above_mods += 1;
        }
        let vanilla_hash = layer_hash(&vanilla_files)?;
        if let Some(identity) = recorded {
            check_hash(
                &mut changed,
                "Game",
                "vanilla",
                vanilla_hash,
                identity.vanilla_hash,
            );
        }
        let expected_mounts = layers
            .layers
            .iter()
            .enumerate()
            .rev()
            .map(|(index, layer)| {
                if let Some(mount) = unmounted.get(&index) {
                    return Ok(mount.clone());
                }
                let path = match &layer.source {
                    LayerSource::Folder(path) | LayerSource::Archive(path) => path,
                };
                text_path(path).map(str::to_owned)
            })
            .collect::<io::Result<Vec<_>>>()?;
        let mount_layers = layers
            .layers
            .iter()
            .rev()
            .map(|layer| match layer.role {
                LayerRole::Dlc => Some(MountLayer::Dlc(layer.id.clone())),
                LayerRole::Mod => Some(MountLayer::Mod(layer.id.clone())),
                _ => None,
            })
            .collect();
        if recorded.is_some() {
            for (index, reason) in &withheld {
                let layer = &layers.layers[*index];
                notes.push(format!("Game facts of {} {} are withheld: {reason}", if layer.role == LayerRole::Dlc { "DLC" } else { "mod" }, layer.display_name().unwrap_or(&layer.id)));
            }
        }
        layers.finish()?;
    for layer in &mut layers.layers {
        layer.release_files();
    }
        Ok(GatheredContent {
            vanilla_hash,
            dlc,
            mods,
            language,
            layers,
            stats,
            order_notes,
            expected_mounts,
            mount_layers,
            mod_descriptors,
            withheld,
            withheld_causes,
            changed,
            notes,
        })
    })();
    let unsaved = if cache.dirty {
        publish_hash_cache(&cache_path, cache, [&options.game_dir, &options.user_dir])
            .err()
            .map(|error| format!("{}: {error}", cache_path.display()))
    } else {
        None
    };
    drop(first);
    result.map(|mut content: GatheredContent| {
        content.stats.elapsed_ms = started.elapsed().as_millis();
        content.stats.cache_unsaved = unsaved;
        content
    })
}

fn publish_hash_cache(path: &Path, cache: HashCache, present: [&Path; 2]) -> io::Result<()> {
    let turn = File::create(path.with_file_name(HASH_CACHE_LOCK))?;
    match turn.try_lock() {
        Ok(()) => {}
        Err(fs::TryLockError::WouldBlock) => {
            UNPUBLISHED.lock().unwrap_or_else(|error| error.into_inner()).entry(path.to_owned()).or_default().extend(cache.waiting.into_iter().chain(cache.entries));
            return Ok(());
        }
        Err(fs::TryLockError::Error(error)) => return Err(error),
    }
    let published = HeldHashes::read(path).unwrap_or_default();
    let framed = crate::disk_cache::encode_frame(HASH_CACHE_VERSION, hash_cache_key(), &cache.encode(&published, Uninstalled::beside(present)));
    let written = crate::disk_cache::write_atomic(path, &framed);
    if written.is_ok() {
        for earlier in EARLIER_HASH_CACHES {
            let _ = fs::remove_file(path.with_file_name(earlier));
        }
    }
    let _ = turn.unlock();
    written
}

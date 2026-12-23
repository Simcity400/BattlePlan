
use job_priority::SpawnCarried as _;
use viewer_runtime::errors::caught;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};

use content_reader_image::{Rgba8Image, dds};

use viewer_gpu::atlas_pages::{CellPages, page_limit};
use content_reader_layers::ResolvedLayers;
use content_reader_gui::flags::{self, FlagSet};

pub(crate) const DYNAMIC_BASE: usize = 1 << 40;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

pub(crate) trait PendingLoad: Send + Sync {
    fn background_only(&self) -> bool { false }

    fn load_pending(&self) -> bool;
    fn has_pending(&self) -> bool;
}

#[derive(Clone)]
pub struct Resident {
    pub revision: u64,
    pub texture: Arc<dds::Texture>,
    pub cells: Arc<BTreeMap<[u32; 4], u64>>,
}

#[derive(Default)]
struct Registry {
    entries: BTreeMap<usize, Resident>,
    drawn: HashMap<usize, u64>,
    next: usize,
}

pub(crate) const PIN_FRAMES: u64 = 8;

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct LazyTextures {
    registry: Mutex<Registry>,
    version: AtomicU64,
    frame: AtomicU64,
    loaders: Mutex<Vec<Weak<dyn PendingLoad>>>,
    running: AtomicBool,
    background: AtomicBool,
    wake: Mutex<Option<Wake>>,
}

impl LazyTextures {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            registry: Mutex::default(),
            version: AtomicU64::new(0),
            frame: AtomicU64::new(0),
            loaders: Mutex::default(),
            running: AtomicBool::new(false),
            background: AtomicBool::new(true),
            wake: Mutex::default(),
        })
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    pub(crate) fn bump(&self) {
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    pub(crate) fn insert(&self, texture: dds::Texture) -> usize {
        let mut registry = lock(&self.registry);
        let id = DYNAMIC_BASE + registry.next;
        registry.next += 1;
        registry.entries.insert(
            id,
            Resident {
                revision: 0,
                texture: Arc::new(texture),
                cells: Default::default(),
            },
        );
        id
    }

    pub(crate) fn image(&self, id: usize) -> Option<Arc<dds::Texture>> {
        lock(&self.registry).entries.get(&id).map(|entry| Arc::clone(&entry.texture))
    }

    fn modify(&self, id: usize, cell: [u32; 4], change: impl FnOnce(&mut dds::Texture)) {
        let mut registry = lock(&self.registry);
        if let Some(entry) = registry.entries.get_mut(&id) {
            change(Arc::make_mut(&mut entry.texture));
            entry.revision += 1;
            Arc::make_mut(&mut entry.cells).insert(cell, entry.revision);
        }
    }

    fn remove(&self, id: usize) {
        let mut registry = lock(&self.registry);
        registry.entries.remove(&id);
        registry.drawn.remove(&id);
    }

    pub fn frame(&self) -> u64 {
        self.frame.load(Ordering::Acquire)
    }

    pub(crate) fn mark_drawn(&self, ids: impl IntoIterator<Item = usize>) {
        let frame = self.frame();
        let mut registry = lock(&self.registry);
        for id in ids {
            if registry.entries.contains_key(&id) {
                registry.drawn.insert(id, frame);
            }
        }
        drop(registry);
        self.frame.fetch_add(1, Ordering::AcqRel);
    }

    fn drawn_at(&self, id: usize) -> Option<u64> {
        lock(&self.registry).drawn.get(&id).copied()
    }

    pub(crate) fn resident(&self, id: usize) -> Option<Resident> {
        lock(&self.registry).entries.get(&id).cloned()
    }

    pub fn resident_bytes(&self) -> usize {
        lock(&self.registry)
            .entries
            .values()
            .map(|entry| {
                entry
                    .texture
                    .mips
                    .iter()
                    .flatten()
                    .map(|mip| mip.data.len())
                    .sum::<usize>()
            })
            .sum()
    }

    pub(crate) fn register(&self, loader: Weak<dyn PendingLoad>) {
        lock(&self.loaders).push(loader);
    }

    fn loaders(&self) -> Vec<Arc<dyn PendingLoad>> {
        lock(&self.loaders)
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }

    pub fn set_wake(&self, wake: impl Fn() + Send + Sync + 'static) {
        *lock(&self.wake) = Some(Arc::new(wake));
    }

    pub fn has_wake(&self) -> bool {
        lock(&self.wake).is_some()
    }

    pub fn has_pending(&self) -> bool {
        self.loaders().iter().any(|loader| loader.has_pending())
    }

    pub fn busy(&self) -> bool {
        self.has_pending() || self.running.load(Ordering::Acquire)
    }

    pub fn settle_on_frame(&self) {
        for loader in self.loaders() { if !loader.background_only() { loader.load_pending(); } }
    }

    pub fn settle(&self) -> bool {
        let mut any = false;
        for loader in self.loaders() {
            any |= loader.load_pending();
        }
        any
    }

    pub fn settle_all(&self) {
        if let Err(why) = caught(|| while self.settle() {}) {
            self.bump();
            eprintln!("Warning: the lazy icon loader stopped: {why}; what it was loading is asked for again when next drawn.");
        }
    }

    fn settle_until_quiet(&self) {
        loop {
            self.settle_all();
            self.running.store(false, Ordering::Release);
            if !self.has_pending() || self.running.swap(true, Ordering::AcqRel) {
                break;
            }
        }
    }

    pub fn set_background(&self, on: bool) {
        self.background.store(on, Ordering::Release);
    }

    pub fn schedule(this: &Arc<Self>) {
        if !this.background.load(Ordering::Acquire) || this.running.swap(true, Ordering::AcqRel) {
            return;
        }
        let textures = Arc::clone(this);
        let spawned = std::thread::Builder::new()
            .name("lazy icon loader".into())
            .spawn_carried(move || {
                viewer_runtime::worker_priority::enter(viewer_runtime::worker_priority::Class::Normal);
                textures.settle_until_quiet();
                let wake = lock(&textures.wake).clone();
                if let Some(wake) = wake {
                    wake();
                }
            });
        if spawned.is_err() {
            this.settle_until_quiet();
        }
    }
}

pub type FlagReader = Arc<dyn Fn(&str) -> Option<Rgba8Image> + Send + Sync>;

fn fold(ch: char) -> char {
    let mut upper = ch.to_uppercase();
    match (upper.next(), upper.next()) {
        (Some(upper), None) => upper,
        _ => ch,
    }
}

fn folded_cmp(folded: &str, key: &str) -> std::cmp::Ordering {
    folded.chars().cmp(key.chars().map(fold))
}

#[derive(Default)]
struct FlagState {
    cells: HashMap<String, Option<u32>>,
    decoded: HashMap<String, Option<Rgba8Image>>,
    keys: Vec<String>,
    pending: BTreeSet<String>,
    pages: Vec<usize>,
    rejected: usize,
}

pub struct LazyFlags {
    index: Vec<(String, String)>,
    pages: CellPages,
    read: FlagReader,
    state: Mutex<FlagState>,
    loading: Mutex<()>,
    warming: Mutex<()>,
    own_version: AtomicU64,
    textures: Arc<LazyTextures>,
}

impl LazyFlags {
    pub fn new(
        index: BTreeMap<String, String>,
        pages: CellPages,
        read: FlagReader,
        textures: &Arc<LazyTextures>,
    ) -> Arc<Self> {
        let mut folded: BTreeMap<String, String> = BTreeMap::new();
        for (key, path) in index {
            folded
                .entry(key.chars().map(fold).collect())
                .or_insert(path);
        }
        let flags = Arc::new(Self {
            index: folded.into_iter().collect(),
            pages,
            read,
            state: Mutex::default(),
            loading: Mutex::default(),
            warming: Mutex::default(),
            own_version: AtomicU64::new(0),
            textures: Arc::clone(textures),
        });
        let weak: Weak<dyn PendingLoad> = Arc::downgrade(&flags) as Weak<dyn PendingLoad>;
        textures.register(weak);
        flags
    }

    pub fn version(&self) -> u64 {
        self.textures.version()
    }

    pub fn own_version(&self) -> u64 {
        self.own_version.load(Ordering::Acquire)
    }

    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    pub fn cell_size(&self) -> [u32; 2] {
        self.pages.cell
    }

    pub fn rejected(&self) -> usize {
        lock(&self.state).rejected
    }

    pub fn loaded(&self) -> usize {
        lock(&self.state).keys.len()
    }

    fn file(&self, key: &str) -> Option<&str> {
        let at = self
            .index
            .binary_search_by(|(folded, _)| folded_cmp(folded, key))
            .ok()?;
        Some(self.index[at].1.as_str())
    }

    pub fn contains(&self, key: &str) -> bool {
        self.file(key).is_some() && !matches!(lock(&self.state).cells.get(key), Some(None))
    }

    pub fn key_prefix(&self, text: &[char]) -> Option<usize> {
        let mut prefix = String::new();
        let mut found = None;
        for (index, ch) in text.iter().enumerate() {
            prefix.push(fold(*ch));
            let at = self
                .index
                .partition_point(|(folded, _)| folded.as_str() < prefix.as_str());
            let Some((key, _)) = self
                .index
                .get(at)
                .filter(|(key, _)| key.starts_with(&prefix))
            else {
                break;
            };
            if key == &prefix {
                found = Some(index + 1);
            }
        }
        found
    }

    pub fn resolve(&self, candidates: &[&str]) -> Option<(usize, [f32; 4])> {
        let mut state = lock(&self.state);
        let mut queued = false;
        let mut found = None;
        for key in candidates {
            if self.file(key).is_none() {
                continue;
            }
            match state.cells.get(*key) {
                Some(None) => continue,
                Some(Some(cell)) => {
                    let (page, uv) = self.pages.uv(*cell);
                    found = Some((state.pages[page as usize], uv));
                    break;
                }
                None if !queued => {
                    state.pending.insert((*key).to_owned());
                    queued = true;
                }
                None => {}
            }
        }
        drop(state);
        if queued {
            LazyTextures::schedule(&self.textures);
        }
        found
    }

    pub fn warm_in_turn(&self, countries: &[Vec<String>]) {
        let _serial = lock(&self.warming);
        self.warm(countries);
    }

    pub fn warm(&self, countries: &[Vec<String>]) {
        loop {
            let keys: Vec<&String> = {
                let state = lock(&self.state);
                countries.iter().filter_map(|candidates| self.unread(&state, candidates)).collect::<BTreeSet<_>>().into_iter().collect()
            };
            if keys.is_empty() {
                return;
            }
            let images = viewer_runtime::parallel::map(&keys, |key| caught(|| (self.read)(key)).ok().flatten());
            let mut state = lock(&self.state);
            for (key, image) in keys.into_iter().zip(images) {
                if !state.cells.contains_key(key) {
                    state.decoded.insert(key.clone(), image);
                }
            }
        }
    }

    fn unread<'a>(&self, state: &FlagState, candidates: &'a [String]) -> Option<&'a String> {
        let known = |key: &String| state.cells.get(key).map(Option::is_some).or_else(|| state.decoded.get(key).map(Option::is_some));
        candidates.iter().find(|&key| self.file(key).is_some() && known(key) != Some(false)).filter(|&key| known(key).is_none())
    }

    pub fn acquire(&self, candidates: &[String]) -> Option<(usize, [f32; 4])> {
        loop {
            let mut state = lock(&self.state);
            let key = candidates.iter().find(|&key| self.file(key).is_some() && state.cells.get(key) != Some(&None))?;
            if let Some(Some(cell)) = state.cells.get(key) {
                let (page, uv) = self.pages.uv(*cell);
                return Some((state.pages[page as usize], uv));
            }
            state.pending.insert(key.clone());
            drop(state);
            self.load_pending();
        }
    }

    pub fn get(&self, key: &str) -> Option<(usize, [f32; 4])> {
        self.resolve(&[key])
    }

    pub fn key_at(&self, texture: usize, uv: [f32; 4]) -> Option<String> {
        let state = lock(&self.state);
        let page = state.pages.iter().position(|page| *page == texture)?;
        let cell = self.pages.cell_at(u32::try_from(page).ok()?, uv)?;
        state.keys.get(cell as usize).cloned()
    }

    pub fn owns(&self, texture: usize) -> bool {
        lock(&self.state).pages.contains(&texture)
    }
}

impl PendingLoad for LazyFlags {
    fn has_pending(&self) -> bool {
        !lock(&self.state).pending.is_empty()
    }

    fn load_pending(&self) -> bool {
        let _serial = lock(&self.loading);
        let (mut images, keys) = {
            let mut state = lock(&self.state);
            let pending = std::mem::take(&mut state.pending);
            let mut images = BTreeMap::new();
            let mut keys = Vec::new();
            for key in pending {
                if state.cells.contains_key(&key) {
                    continue;
                }
                if let Some(image) = state.decoded.remove(&key).flatten() {
                    images.insert(key, Ok(Some(image)));
                } else {
                    keys.push(key);
                }
            }
            (images, keys)
        };
        if images.is_empty() && keys.is_empty() {
            return false;
        }
        let decoded = viewer_runtime::parallel::map(&keys, |key| caught(|| (self.read)(key)));
        images.extend(keys.into_iter().zip(decoded));
        let mut state = lock(&self.state);
        for (key, image) in images {
            state.decoded.remove(&key);
            let image = match image {
                Ok(Some(image)) => image,
                refused => {
                    let why = match refused {
                        Err(why) => format!("could not be read because its read panicked: {why}"),
                        Ok(_) => {
                            let [width, height] = self.pages.cell;
                            format!("does not open under that name or is not an uncompressed 24/32-bit {width} x {height} Targa")
                        }
                    };
                    eprintln!(
                        "Warning: flag {key} (indexed as {}) {why}; the next candidate flag is drawn instead.",
                        self.file(&key).unwrap_or(key.as_str()),
                    );
                    state.cells.insert(key, None);
                    state.rejected += 1;
                    continue;
                }
            };
            let cell = state.keys.len() as u32;
            let (page, at) = self.pages.locate(cell);
            while state.pages.len() <= page as usize {
                let [width, height] = self.pages.page_size();
                let id = self.textures.insert(dds::Texture::from_rgba8(Rgba8Image {
                    width,
                    height,
                    pixels: vec![0; self.pages.page_bytes()],
                }));
                state.pages.push(id);
            }
            let pages = self.pages;
            self.textures.modify(
                state.pages[page as usize],
                [at[0], at[1], pages.cell[0], pages.cell[1]],
                |texture| {
                    pages.blit(texture.mips[0][0].data.make_mut(), at, &image.pixels);
                },
            );
            state.cells.insert(key.clone(), Some(cell));
            state.keys.push(key);
        }
        drop(state);
        self.own_version.fetch_add(1, Ordering::AcqRel);
        self.textures.bump();
        true
    }
}

pub type ImageReader = Arc<dyn Fn(&str) -> io::Result<dds::Texture> + Send + Sync>;

enum ImageSlot {
    Loaded {
        id: usize,
        size: [u32; 2],
        used: u64,
    },
    Failed(String),
}

#[derive(Default)]
struct ImageState {
    slots: HashMap<String, ImageSlot>,
    pending: BTreeSet<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lookup {
    Loaded {
        texture: usize,
        size: [u32; 2],
    },
    Pending,
    Failed,
}

pub struct LazyImages {
    what: &'static str,
    read: ImageReader,
    state: Mutex<ImageState>,
    loading: Mutex<()>,
    textures: Arc<LazyTextures>,
}

impl LazyImages {
    pub fn new(what: &'static str, read: ImageReader, textures: &Arc<LazyTextures>) -> Arc<Self> {
        let images = Arc::new(Self {
            what,
            read,
            state: Mutex::default(),
            loading: Mutex::default(),
            textures: Arc::clone(textures),
        });
        let weak: Weak<dyn PendingLoad> = Arc::downgrade(&images) as Weak<dyn PendingLoad>;
        textures.register(weak);
        images
    }

    pub fn get(&self, path: &str) -> Lookup {
        let frame = self.textures.frame();
        let mut state = lock(&self.state);
        match state.slots.get_mut(path) {
            Some(ImageSlot::Loaded { id, size, used }) => {
                *used = frame;
                Lookup::Loaded {
                    texture: *id,
                    size: *size,
                }
            }
            Some(ImageSlot::Failed(_)) => Lookup::Failed,
            None => {
                state.pending.insert(path.to_owned());
                drop(state);
                LazyTextures::schedule(&self.textures);
                Lookup::Pending
            }
        }
    }

    pub fn peek(&self, path: &str) -> Lookup {
        match lock(&self.state).slots.get(path) {
            Some(ImageSlot::Loaded { id, size, .. }) => Lookup::Loaded {
                texture: *id,
                size: *size,
            },
            Some(ImageSlot::Failed(_)) => Lookup::Failed,
            None => Lookup::Pending,
        }
    }

    pub fn failure(&self, path: &str) -> Option<String> {
        match lock(&self.state).slots.get(path) {
            Some(ImageSlot::Failed(why)) => Some(why.clone()),
            _ => None,
        }
    }

    pub fn acquire(&self, path: &str) -> Lookup {
        let frame = self.textures.frame();
        {
            let mut state = lock(&self.state);
            match state.slots.get_mut(path) {
                Some(ImageSlot::Loaded { id, size, used }) => {
                    *used = frame;
                    return Lookup::Loaded {
                        texture: *id,
                        size: *size,
                    };
                }
                Some(ImageSlot::Failed(_)) => return Lookup::Failed,
                None => {
                    state.pending.insert(path.to_owned());
                }
            }
        }
        self.load_pending();
        self.peek(path)
    }

    pub fn path_of(&self, texture: usize) -> Option<String> {
        lock(&self.state)
            .slots
            .iter()
            .find_map(|(path, slot)| match slot {
                ImageSlot::Loaded { id, .. } if *id == texture => Some(path.clone()),
                _ => None,
            })
    }


}

impl PendingLoad for LazyImages {
    fn has_pending(&self) -> bool {
        !lock(&self.state).pending.is_empty()
    }

    fn load_pending(&self) -> bool {
        let _serial = lock(&self.loading);
        let paths: Vec<String> = {
            let mut state = lock(&self.state);
            let pending = std::mem::take(&mut state.pending);
            pending
                .into_iter()
                .filter(|path| !state.slots.contains_key(path))
                .collect()
        };
        if paths.is_empty() {
            return false;
        }
        let decoded = viewer_runtime::parallel::map(&paths, |path| {
            caught(|| (self.read)(path)).unwrap_or_else(|why| Err(io::Error::other(format!("its read panicked: {why}"))))
        });
        let frame = self.textures.frame();
        let mut state = lock(&self.state);
        for (path, texture) in paths.into_iter().zip(decoded) {
            let slot = match texture {
                Ok(texture) => ImageSlot::Loaded {
                    size: [texture.width, texture.height],
                    id: self.textures.insert(texture),
                    used: frame,
                },
                Err(error) => {
                    eprintln!(
                        "Warning: {} {path} cannot be decoded and is not drawn: {error}",
                        self.what
                    );
                    ImageSlot::Failed(error.to_string())
                }
            };
            state.slots.insert(path, slot);
        }
        let evicted = evictions(
            state.slots.iter().filter_map(|(path, slot)| match slot {
                ImageSlot::Loaded { id, used, .. } => Some((
                    path.clone(),
                    (*used).max(self.textures.drawn_at(*id).unwrap_or(0)),
                )),
                ImageSlot::Failed(_) => None,
            }),
            frame,
        );
        for path in evicted {
            if let Some(ImageSlot::Loaded { id, .. }) = state.slots.remove(&path) {
                self.textures.remove(id);
            }
        }
        drop(state);
        self.textures.bump();
        true
    }
}

fn evictions(resident: impl Iterator<Item = (String, u64)>, frame: u64) -> Vec<String> {
    resident
        .filter(|(_, used)| used + PIN_FRAMES <= frame)
        .map(|(key, _)| key)
        .collect()
}

pub fn flag_set(
    layers: &Arc<ResolvedLayers>,
    set: FlagSet,
    cell: [u32; 2],
    finish: impl Fn(&mut content_reader_image::Rgba8Image) + Send + Sync + 'static,
    textures: &Arc<LazyTextures>,
) -> io::Result<Arc<LazyFlags>> {
    let directory = set.directory();
    let mut index = BTreeMap::new();
    for path in layers.art_paths() {
        let Some(name) = path
            .get(..directory.len())
            .filter(|prefix| prefix.eq_ignore_ascii_case(directory.as_bytes()))
            .map(|_| &path[directory.len()..])
        else {
            continue;
        };
        let Some(stem) = name
            .len()
            .checked_sub(4)
            .filter(|&end| name[end..].eq_ignore_ascii_case(b".tga"))
            .map(|end| &name[..end])
        else {
            continue;
        };
        if stem.contains(&b'/') {
            continue;
        }
        let (Ok(key), Ok(path)) = (std::str::from_utf8(stem), std::str::from_utf8(path)) else {
            continue;
        };
        index.insert(key.to_owned(), path.to_owned());
    }
    let pages = CellPages::plan(cell, page_limit(), directory)?;
    let layers = Arc::clone(layers);
    let recorded = layers.without_overlays();
    let read: FlagReader = Arc::new(move |key: &str| {
        let path = format!("{directory}{key}.tga");
        let decoded = |stack: &ResolvedLayers| flags::decode(&stack.read(&path).ok()?, cell);
        let mut image = match decoded(&layers) {
            Some(image) => image,
            None => {
                let image = decoded(recorded.as_ref()?)?;
                layers.note_overlay_refusal(format!(
                    "flag {path} (not an uncompressed Targa of the flag cell's size)"
                ));
                image
            }
        };
        finish(&mut image);
        Some(image)
    });
    Ok(LazyFlags::new(index, pages, read, textures))
}

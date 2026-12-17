use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use dashboard_base::catalogue::Catalogue;
use dashboard_base::flags::{Flags, Image, Unavailable};
use dashboard_base::products::artwork::{ArtResolution, resolve_equipment_icon, resolve_portrait_entry, resolve_sprite, resolve_text_icon, sprites::unit_icon_key, url_bytes};
use dashboard_base::products::equipment_icon::Icon;
use dashboard_base::products::resources::ResourceIcons;
use dashboard_base::world::country_flags::ShieldStyle;
use content_reader_layers::content::{ResolvedContent, facts::Pack};
use replay::campaign::recorded::Recorded;
use dataset::art::EquipmentIcon;
use scene_marks::{ArtId, ArtSize};
use widget_data::{ArtAtlas, ArtLook};

pub const UNLOADED_ONE: &str = "A picture could not be loaded from the game installation; the facts beside it are still shown";
pub const UNLOADED_MANY: &str = "pictures could not be loaded from the game installation; the facts beside them are still shown";
pub const NO_GAME_FOLDER: &str = "Game folder not found.";
pub const NO_USER_FOLDER: &str = "Paradox user folder not found.";
pub const ICON_EDGE: u32 = dashboard_base::products::artwork::ICON_EDGE;
pub const STORED_PREFIX: &str = "stored-image/1/";

pub fn stored(name: &str, short: &str) -> widget_core::art::Art {
    widget_core::art::Art::new(format!("{STORED_PREFIX}{name}"), short)
}

pub fn stored_name(handle: &str) -> Option<&str> {
    handle.strip_prefix(STORED_PREFIX)
}

pub fn load_stored((data, largest): (&Path, u32), name: &str, size: ArtSize) -> Result<Image, Unavailable> {
    let ([width, height], rgba) = crate::theme_file::stored_rgba(data, name, largest).map_err(unavailable)?;
    let image = Image { name: name.to_owned(), width, height, rgba, fallback: None };
    Ok(if width > size[0] || height > size[1] { image.sized(contained([width, height], size)) } else { image })
}

fn unplaced(error: scene_render::ArtError) -> String {
    format!("The picture couldn’t be drawn: {error}.")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Set {
    pub recording: PathBuf,
    pub game: Option<PathBuf>,
    pub user: Option<PathBuf>,
}

pub trait Loader: Send + Sync {
    fn flag(&self, handle: &str, size: ArtSize) -> Result<Image, Unavailable>;

    fn equipment(&self, icon: EquipmentIcon<'_>, edge: u32) -> Result<Image, Unavailable>;

    fn unit(&self, unit: &str, edge: u32) -> Result<Image, Unavailable>;

    fn sprite(&self, name: &str, frame: u32, edge: u32) -> Result<Image, Unavailable>;

    fn portrait(&self, kind: u32, identity: &str, edge: u32) -> Result<Image, Unavailable>;

    fn resource(&self, token: &str, ordinal: u32, edge: u32) -> Result<Image, Unavailable>;

    fn text_icon(&self, name: &str, edge: u32) -> Result<Image, Unavailable>;

    fn template(&self, custom: u16, unit: Option<&str>, edge: u32) -> Result<Image, Unavailable>;

    fn shield(&self, handle: &str) -> Result<Image, Unavailable>;

    fn take_caches(&self) -> Option<Arc<dyn Send + Sync>> {
        None
    }
}

pub fn load(loader: Option<&dyn Loader>, data: (&Path, u32), handle: &str, size: ArtSize) -> Result<Image, Unavailable> {
    match (stored_name(handle), loader) {
        (Some(name), _) => load_stored(data, name, size),
        (None, Some(loader)) => dispatch(loader, handle, size),
        (None, None) => Err(unavailable(NO_GAME_FOLDER)),
    }
}

pub fn dispatch(loader: &dyn Loader, handle: &str, size: ArtSize) -> Result<Image, Unavailable> {
    let (_, inner) = dataset::art::stand_in(handle);
    let drawn = match dataset::art::missing_reason(handle) {
        Some(why) => Err(unavailable(why)),
        None => match dataset::art::parse(inner).map_err(unavailable)? {
            dataset::art::Handle::Flag(_) => return loader.flag(inner, size),
            dataset::art::Handle::Equipment(icon) => loader.equipment(icon, ICON_EDGE),
            dataset::art::Handle::Unit(unit) => loader.unit(unit, ICON_EDGE),
            dataset::art::Handle::Sprite { name, frame } => loader.sprite(name, frame, ICON_EDGE),
            dataset::art::Handle::Portrait { kind, identity } => loader.portrait(kind, identity, ICON_EDGE),
            dataset::art::Handle::Resource { token, ordinal } => loader.resource(token, ordinal, ICON_EDGE),
            dataset::art::Handle::TextIcon(name) => loader.text_icon(name, ICON_EDGE),
            dataset::art::Handle::Template { custom, unit } => loader.template(custom, unit, ICON_EDGE),
            dataset::art::Handle::Badge { inner } => dispatch(loader, inner, size).map(backed),
            dataset::art::Handle::Alpha { permille, inner } => dispatch(loader, inner, size).map(|image| lifted(image, permille)),
        },
    };
    let icon = drawn.or_else(|missing| {
        dataset::art::placeholders(handle)
            .into_iter()
            .find_map(|sprite| loader.sprite(sprite, 0, ICON_EDGE).ok().map(|image| Image { fallback: Some(format!("{sprite} stands in: {}", missing.reason)), ..image }))
            .ok_or(missing)
    })?;
    let natural = [icon.width, icon.height];
    Ok(if icon.width > size[0] || icon.height > size[1] { icon.sized(contained(natural, size)) } else { icon })
}

const OPEN_ALPHA: u8 = 40;

fn backed(mut image: Image) -> Image {
    let (w, h) = (image.width as usize, image.height as usize);
    let rgba = &mut image.rgba;
    let open = |rgba: &[u8], at: usize| rgba[at * 4 + 3] < OPEN_ALPHA;
    let near = |at: usize| {
        let (x, y) = (at % w, at / w);
        [(x > 0).then(|| at - 1), (x + 1 < w).then(|| at + 1), (y > 0).then(|| at - w), (y + 1 < h).then(|| at + w)].into_iter().flatten()
    };
    let mut outside = vec![false; w * h];
    let mut stack: Vec<usize> = (0..w).flat_map(|x| [x, h.saturating_sub(1) * w + x]).chain((0..h).flat_map(|y| [y * w, y * w + w.saturating_sub(1)])).filter(|&at| at < w * h).collect();
    while let Some(at) = stack.pop() {
        if outside[at] || !open(rgba, at) {
            continue;
        }
        outside[at] = true;
        stack.extend(near(at));
    }
    let hole: Vec<usize> = (0..w * h).filter(|&at| open(rgba, at) && !outside[at]).collect();
    let mut rim: Vec<usize> = hole.iter().flat_map(|&at| near(at)).filter(|&at| !open(rgba, at)).collect();
    rim.sort_unstable();
    rim.dedup();
    let weight: u64 = rim.iter().map(|&at| u64::from(rgba[at * 4 + 3])).sum();
    if hole.is_empty() || weight == 0 {
        return image;
    }
    let colour: [u8; 3] = std::array::from_fn(|c| u8::try_from(rim.iter().map(|&at| u64::from(rgba[at * 4 + c]) * u64::from(rgba[at * 4 + 3])).sum::<u64>() / weight).unwrap_or(u8::MAX));
    for &at in hole.iter().chain(&rim) {
        let a = u32::from(rgba[at * 4 + 3]);
        for c in 0..3 {
            rgba[at * 4 + c] = u8::try_from((u32::from(rgba[at * 4 + c]) * a + u32::from(colour[c]) * (255 - a)) / 255).unwrap_or(u8::MAX);
        }
        rgba[at * 4 + 3] = u8::MAX;
    }
    image
}

fn lifted(mut image: Image, permille: u32) -> Image {
    for alpha in image.rgba.iter_mut().skip(3).step_by(4) {
        *alpha = u8::try_from((u32::from(*alpha) * permille / 1000).min(u32::from(u8::MAX))).unwrap_or(u8::MAX);
    }
    image
}

fn contained([width, height]: ArtSize, [room_w, room_h]: ArtSize) -> ArtSize {
    let scale = (f64::from(room_w) / f64::from(width.max(1))).min(f64::from(room_h) / f64::from(height.max(1)));
    [((f64::from(width) * scale).round() as u32).max(1), ((f64::from(height) * scale).round() as u32).max(1)]
}

type Build = Box<dyn Fn() -> std::io::Result<Arc<Catalogue>> + Send + Sync>;

#[derive(Default)]
struct InstalledCaches {
    catalogue: OnceLock<Result<Arc<Catalogue>, String>>,
    resources: OnceLock<Result<ResourceIcons, String>>,
    shield: OnceLock<Result<ShieldStyle, String>>,
}

pub struct Installed {
    pack: Option<Arc<Pack>>,
    flags: Result<Flags, String>,
    build: Build,
    caches: RwLock<Arc<InstalledCaches>>,
}

fn unavailable(reason: impl Into<String>) -> Unavailable {
    Unavailable::new(reason)
}

const RETRIES: u8 = 3;

fn decode_png(name: String, bytes: &[u8]) -> Result<Image, Unavailable> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|error| unavailable(format!("Couldn’t decode rendered artwork {name}: {error}")))?;
    let Some(size) = reader.output_buffer_size() else {
        return Err(unavailable(format!("Rendered artwork {name} has an unreadable size")));
    };
    let mut rgba = vec![0; size];
    let info = reader.next_frame(&mut rgba).map_err(|error| unavailable(format!("Couldn’t read rendered artwork {name}: {error}")))?;
    rgba.truncate(info.buffer_size());
    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return Err(unavailable(format!("Rendered artwork {name} decoded as {:?} {:?}, not 8-bit RGBA", info.color_type, info.bit_depth)));
    }
    Ok(Image { name, width: info.width, height: info.height, rgba, fallback: None })
}

fn decode_resolution(resolution: ArtResolution) -> Result<Image, Unavailable> {
    match resolution {
        ArtResolution::Ready { url, file, .. } => {
            let bytes = url_bytes(&url).ok_or_else(|| unavailable(format!("Rendered artwork {url} is no longer available in memory")))?;
            decode_png(file, &bytes)
        }
        ArtResolution::NoArtExpected => Err(unavailable("No artwork is expected for this item")),
        ArtResolution::Pending => Err(Unavailable::passing("Artwork resolution is pending")),
        ArtResolution::Failed { reason, retryable: true } => Err(Unavailable::passing(reason)),
        ArtResolution::ConfirmedMissing { reason, .. }
        | ArtResolution::Unavailable { reason }
        | ArtResolution::Refused { reason, .. }
        | ArtResolution::Failed { reason, .. } => Err(unavailable(reason)),
    }
}

impl Installed {
    fn in_scope<T>(&self, work: impl FnOnce() -> T) -> T {
        dashboard_base::facts::in_scope(self.pack.as_deref(), work)
    }

    fn caches(&self) -> Arc<InstalledCaches> {
        Arc::clone(&self.caches.read().unwrap_or_else(PoisonError::into_inner))
    }

    fn catalogue(&self) -> Result<Arc<Catalogue>, Unavailable> {
        let caches = self.caches();
        caches
            .catalogue
            .get_or_init(|| {
                let result = self.in_scope(|| dashboard_base::stamps::span("art: catalogue", || (self.build)())).map_err(|error| format!("Couldn’t read the art of the installation: {error}"));
                if let Some(pack) = &self.pack {
                    pack.clear_kept();
                }
                result
            })
            .as_ref()
            .map(Arc::clone)
            .map_err(|why| unavailable(why.clone()))
    }
}

impl Loader for Installed {
    fn flag(&self, handle: &str, size: ArtSize) -> Result<Image, Unavailable> {
        self.flags.as_ref().map_err(|why| unavailable(why.clone()))?.load(handle, size)
    }

    fn equipment(&self, icon: EquipmentIcon<'_>, edge: u32) -> Result<Image, Unavailable> {
        let icon = match icon {
            EquipmentIcon::Sprite(name) => Icon::Sprite(name.to_owned()),
            EquipmentIcon::Path(path) => Icon::Path(path.to_owned()),
            EquipmentIcon::Unresolved(reason) => return Err(unavailable(reason)),
        };
        let catalogue = self.catalogue()?;
        decode_resolution(self.in_scope(|| resolve_equipment_icon(&catalogue, &icon, edge)))
    }

    fn unit(&self, unit: &str, edge: u32) -> Result<Image, Unavailable> {
        self.sprite(&unit_icon_key(unit), 0, edge)
    }

    fn sprite(&self, name: &str, frame: u32, edge: u32) -> Result<Image, Unavailable> {
        let catalogue = self.catalogue()?;
        decode_resolution(self.in_scope(|| resolve_sprite(&catalogue, name, frame, edge)))
    }

    fn portrait(&self, kind: u32, identity: &str, edge: u32) -> Result<Image, Unavailable> {
        let catalogue = self.catalogue()?;
        decode_resolution(self.in_scope(|| resolve_portrait_entry(&catalogue, kind, identity, edge)))
    }

    fn resource(&self, token: &str, ordinal: u32, edge: u32) -> Result<Image, Unavailable> {
        let catalogue = self.catalogue()?;
        let caches = self.caches();
        let icons = caches.resources.get_or_init(|| self.in_scope(|| ResourceIcons::load(&catalogue))).as_ref().map_err(|why| unavailable(why.clone()))?;
        let resolution = self.in_scope(|| icons.resolve(&catalogue, token, ordinal, edge)).map_err(unavailable)?;
        decode_resolution(resolution)
    }

    fn text_icon(&self, name: &str, edge: u32) -> Result<Image, Unavailable> {
        let catalogue = self.catalogue()?;
        decode_resolution(self.in_scope(|| resolve_text_icon(&catalogue, name, edge)))
    }

    fn template(&self, custom: u16, unit: Option<&str>, edge: u32) -> Result<Image, Unavailable> {
        let sprite = dataset::art::template_sprite(custom);
        if self.catalogue()?.sprites.find(&sprite).map_err(unavailable)?.is_some() {
            return self.sprite(&sprite, 0, edge);
        }
        let Some(unit) = unit else {
            return Err(unavailable(format!("interface/*.gfx declares no sprite {sprite}, and the template names no priority unit to draw instead")));
        };
        self.unit(unit, edge).map_err(|missing| unavailable(format!("interface/*.gfx declares no sprite {sprite}, so the priority unit is drawn instead, and it is unavailable: {}", missing.reason)))
    }

    fn shield(&self, handle: &str) -> Result<Image, Unavailable> {
        let catalogue = self.catalogue()?;
        let flags = self.flags.as_ref().map_err(|why| unavailable(why.clone()))?;
        let caches = self.caches();
        let style = caches.shield.get_or_init(|| self.in_scope(|| crate::shield_flag::style(&catalogue))).as_ref().map_err(|why| unavailable(why.clone()))?;
        self.in_scope(|| crate::shield_flag::compose(style, &catalogue.content.layers, flags, handle))
    }

    fn take_caches(&self) -> Option<Arc<dyn Send + Sync>> {
        let mut caches = self.caches.write().unwrap_or_else(PoisonError::into_inner);
        if caches.catalogue.get().is_none() && caches.resources.get().is_none() && caches.shield.get().is_none() {
            return None;
        }
        let detached = std::mem::take(&mut *caches);
        Some(detached)
    }
}

pub enum Done {
    Read { token: u64, result: Result<Arc<dyn Loader>, String>, cpu_ns: u64 },
    Loaded { token: u64, handle: Arc<str>, size: ArtSize, result: Result<Image, Unavailable>, cpu_ns: u64 },
}

struct Held {
    size: ArtSize,
    id: ArtId,
    pass: u64,
    scale: u64,
}

struct Crowded {
    size: ArtSize,
    retry: bool,
}

#[derive(Default)]
pub struct Art {
    token: u64,
    set: Option<Set>,
    loader: Option<Arc<dyn Loader>>,
    reading: bool,
    refused: Option<(ArtId, String)>,
    sprites: HashMap<Arc<str>, Vec<Held>>,
    missing: HashMap<Arc<str>, ArtId>,
    crowded: HashMap<Arc<str>, Vec<Crowded>>,
    retries: HashMap<(Arc<str>, ArtSize), u8>,
    blanks: HashSet<ArtId>,
    looks: HashMap<ArtId, ArtLook>,
    asked: HashSet<(Arc<str>, ArtSize)>,
    retired: Vec<ArtId>,
    free: Vec<ArtId>,
    scale: Option<f32>,
    scales: u64,
    pass: u64,
    swept: u64,
    next: u32,
    revision: u64,
    invalidation: u64,
    pub loaded: u64,
    pub placeholders: u64,
    pub unloaded: u64,
    pub released: u64,
    pub cpu_ns: u64,
    pub reasons: BTreeMap<String, u64>,
    pub fallbacks: BTreeMap<String, u64>,
    unregistered: Vec<(ArtId, String)>,
}

impl ArtAtlas for Art {
    fn sprite(&self, handle: &str, size: ArtSize) -> Option<ArtId> {
        if let Some(&id) = self.missing.get(handle) {
            return Some(id);
        }
        let held = self.sprites.get(handle).and_then(|list| list.iter().find(|held| held.size == size).or_else(|| list.iter().max_by_key(|held| (held.scale, held.pass))));
        held.map(|held| held.id).or(self.refused.as_ref().filter(|_| stored_name(handle).is_none()).map(|(id, _)| *id))
    }

    fn shown(&self, handle: &str) -> bool {
        !self.missing.contains_key(handle) && self.sprites.contains_key(handle)
    }

    fn revision(&self) -> u64 {
        self.revision
    }

    fn invalidation_revision(&self) -> u64 {
        self.invalidation
    }

    fn placeholder(&self, sprite: ArtId) -> bool {
        self.refused.as_ref().is_some_and(|(id, _)| *id == sprite) || self.missing.values().any(|id| *id == sprite)
    }

    fn look(&self, sprite: ArtId) -> Option<ArtLook> {
        self.looks.get(&sprite).copied()
    }
}

pub fn options(game: &Path, user: &Path, cache: &Path) -> dashboard_base::products::ContentOptions {
    let options = content_reader_layers::ResolveOptions { game_dir: game.to_owned(), user_dir: user.to_owned(), cache_dir: cache.to_owned() };
    dashboard_base::products::ContentOptions { options, allow_unverified: true }
}

fn installed(pack: Option<Arc<Pack>>, flags: Result<Flags, String>, build: Build) -> Arc<dyn Loader> {
    Arc::new(Installed { pack, flags, build, caches: RwLock::new(Arc::new(InstalledCaches::default())) })
}

struct SliceSource(recording::FactSlice);

impl content_reader_layers::content::facts::PackSource for SliceSource {
    fn read_at(&self, offset: u64, out: &mut [u8]) -> std::io::Result<()> {
        self.0.read_at(offset, out)
    }

    fn release(&self) {
        self.0.release();
    }
}

fn session_pack(recorded: &Recorded) -> Result<Arc<Pack>, String> {
    let (format, slice) = recorded.reader().facts().slice(recording_facts::SESSION_FACTS).ok_or_else(|| "Art cannot be drawn: the recording holds no content facts".to_owned())?;
    if format != recording_facts::SESSION_FACTS_FORMAT {
        return Err(format!("Art cannot be drawn: the recording's content facts are in format {format}, which this build does not read"));
    }
    let key = slice.identity_key();
    let length = slice.len();
    Pack::open_shared(key, Arc::new(SliceSource(slice)), 0, length).map_err(|error| format!("Art cannot be drawn: the recording's game facts cannot be read: {error}"))
}

fn dlc_label(layers: &[content_reader_layers::content::facts::PackLayer], id: &str, hash: [u8; 32]) -> String {
    layers
        .iter()
        .find(|layer| layer.role == content_reader_layers::content::LayerRole::Dlc && layer.id == id && layer.hash == hash)
        .and_then(|layer| layer.dlc_name.clone())
        .unwrap_or_else(|| id.to_owned())
}

pub fn dlc_names(recorded: &Recorded) -> Vec<String> {
    let pack = session_pack(recorded).ok();
    let layers = pack.as_deref().map_or(&[][..], |pack| pack.layers.as_slice());
    recorded.identity.dlc.iter().map(|dlc| dlc_label(layers, &dlc.id, dlc.hash)).collect()
}

pub fn play(recorded: &Recorded, content: &dashboard_base::products::ContentOptions) -> (Option<Arc<Pack>>, Result<Arc<ResolvedContent>, String>) {
    let pack = session_pack(recorded);
    let played = pack.clone().and_then(|pack| content_reader_layers::playback_shared(&recorded.identity, Ok(pack), &content.options).map_err(|error| format!("Couldn’t read the art of the installation: {error}")));
    (pack.ok(), played)
}

pub fn catalogue_of(recorded: &Recorded, played: Result<Arc<ResolvedContent>, String>, content: dashboard_base::products::ContentOptions) -> Build {
    let identity = recorded.identity.clone();
    let sessions: Vec<replay_data::identity::Identity> = recorded.sessions.iter().map(|session| session.identity.clone()).collect();
    Box::new(move || {
        let played = played.clone().map_err(std::io::Error::other)?;
        let result = dashboard_base::catalogue::installed_art(Arc::clone(&played), &identity, &sessions, &content).map(Arc::new);
        played.layers.release_caches();
        result
    })
}

pub fn read_native(recorded: &Recorded, game: &Path, user: &Path, cache: &Path) -> Arc<dyn Loader> {
    let content = options(game, user, cache);
    let (pack, played) = dashboard_base::stamps::span("art: content", || play(recorded, &content));
    let flags = played.clone().and_then(|played| {
        let _gen = played.layers.enter_generation();
        let _ = played.layers.admit_generation();
        let result = dashboard_base::facts::in_scope(pack.as_deref(), || dashboard_base::stamps::span("art: flags", || Flags::read(&played))).map_err(|error| format!("Couldn’t read the flags of the installation: {error}"));
        played.layers.release_caches();
        result
    });
    if let Some(pack) = &pack {
        pack.clear_kept();
    }
    let build = catalogue_of(recorded, played, content);
    installed(pack, flags, build)
}

impl Art {
    pub fn token(&self) -> u64 {
        self.token
    }

    pub fn loader(&self) -> Option<Arc<dyn Loader>> {
        self.loader.clone()
    }

    pub fn loader_for(&self, set: &Set) -> Option<Arc<dyn Loader>> {
        self.loader().filter(|_| self.set.as_ref() == Some(set))
    }

    pub fn take_idle_caches(&self) -> Option<Arc<dyn Send + Sync>> {
        if self.reading || !self.asked.is_empty() {
            return None;
        }
        self.loader.as_ref()?.take_caches()
    }

    pub fn reading(&self) -> bool {
        self.reading
    }

    pub fn without_folders(&self) -> bool {
        self.set.as_ref().is_some_and(|set| set.game.is_none() || set.user.is_none())
    }

    pub fn held(&self) -> usize {
        self.sprites.values().map(Vec::len).sum()
    }

    fn retire_blank(&mut self, id: ArtId) {
        self.retired.push(id);
    }

    fn retire_all(&mut self) {
        self.retired.extend(self.sprites.drain().flat_map(|(_, held)| held.into_iter().map(|held| held.id)));
        self.crowded.clear();
        self.retries.clear();
        self.asked.clear();
        self.revision += 1;
        self.invalidation += 1;
    }

    pub fn drop_atlas(&mut self) {
        self.sprites.clear();
        self.missing.clear();
        self.crowded.clear();
        self.retries.clear();
        self.blanks.clear();
        self.looks.clear();
        self.asked.clear();
        self.retired.clear();
        self.unregistered.clear();
        self.revision += 1;
        self.invalidation += 1;
        if let Some((_, why)) = self.refused.take() {
            self.refuse(why);
        }
    }

    pub fn trouble(&self) -> Option<String> {
        match (&self.refused, self.unloaded) {
            (Some((_, why)), _) => Some(why.clone()),
            (None, 0) => None,
            (None, 1) => Some(UNLOADED_ONE.to_owned()),
            (None, many) => Some(format!("{many} {UNLOADED_MANY}")),
        }
    }

    pub fn retry(&mut self) {
        if self.set.is_some() {
            let _ = self.show(None);
        }
    }

    pub fn show(&mut self, set: Option<Set>) -> Option<Set> {
        if self.set == set {
            return None;
        }
        self.token += 1;
        self.unloaded = 0;
        self.set = set.clone();
        self.loader = None;
        self.retire_all();
        let missing: Vec<ArtId> = self.missing.drain().map(|(_, id)| id).chain(self.refused.take().map(|(id, _)| id)).collect();
        for id in missing {
            self.retire_blank(id);
        }
        self.reading = set.as_ref().is_some_and(|set| set.game.is_some() && set.user.is_some());
        if let Some(folders) = &set && !self.reading {
            let missing = if folders.game.is_none() { NO_GAME_FOLDER } else { NO_USER_FOLDER };
            self.refuse(missing.to_owned());
        }
        set.filter(|_| self.reading)
    }

    pub fn rescale(&mut self, scale: f32) {
        if self.scale.replace(scale).is_some_and(|was| was != scale) {
            self.scales += 1;
            self.crowded.clear();
            self.revision += 1;
            self.invalidation += 1;
        }
    }

    fn holds(&self, handle: &str, size: ArtSize) -> bool {
        self.missing.contains_key(handle)
            || self.sprites.get(handle).is_some_and(|list| list.iter().any(|held| held.size == size))
            || self.crowded.get(handle).is_some_and(|list| list.iter().any(|crowded| crowded.size == size && !crowded.retry))
    }

    pub fn wanted(&mut self, wants: Vec<(Arc<str>, ArtSize)>) -> Vec<(Arc<str>, ArtSize)> {
        self.pass += 1;
        let mut fresh: Vec<(Arc<str>, ArtSize)> = Vec::new();
        for want in wants {
            if !self.holds(&want.0, want.1) && !self.asked.contains(&want) && !fresh.contains(&want) {
                fresh.push(want);
            }
        }
        if fresh.is_empty() {
            return fresh;
        }
        let (mut own, fresh): (Vec<_>, Vec<_>) = fresh.into_iter().partition(|(handle, _)| stored_name(handle).is_some());
        self.asked.extend(own.iter().cloned());
        if let Some((_, why)) = self.refused.clone() {
            for (handle, _) in fresh {
                self.withhold(handle, why.clone());
            }
            return own;
        }
        if self.loader.is_none() {
            return own;
        }
        self.asked.extend(fresh.iter().cloned());
        own.extend(fresh);
        own
    }

    pub fn reserve(&mut self) -> ArtId {
        self.id()
    }

    fn id(&mut self) -> ArtId {
        self.free.pop().unwrap_or_else(|| {
            let id = ArtId(self.next);
            self.next += 1;
            id
        })
    }

    fn blank(&mut self, reason: String) -> ArtId {
        let id = self.id();
        self.blanks.insert(id);
        self.unregistered.push((id, reason.clone()));
        self.placeholders += 1;
        *self.reasons.entry(reason).or_default() += 1;
        self.revision += 1;
        id
    }

    fn refuse(&mut self, why: String) {
        let id = self.blank(why.clone());
        self.refused = Some((id, why));
    }

    fn withhold(&mut self, handle: Arc<str>, reason: String) {
        if self.missing.contains_key(&handle) {
            return;
        }
        self.crowded.remove(&handle);
        let id = self.blank(reason);
        self.missing.insert(handle, id);
    }

    fn failed(&mut self, handle: Arc<str>, size: ArtSize, unavailable: Unavailable) {
        if unavailable.retry {
            let tries = self.retries.entry((Arc::clone(&handle), size)).or_default();
            *tries = tries.saturating_add(1);
            if *tries <= RETRIES {
                self.revision += 1;
                return;
            }
        }
        if dataset::art::missing_reason(&handle).is_none() && !self.missing.contains_key(&handle) {
            self.unloaded += 1;
        }
        self.withhold(handle, unavailable.reason);
    }

    fn crowd(&mut self, handle: Arc<str>, size: ArtSize) {
        if let Some(crowded) = self.crowded.get_mut(&handle).and_then(|list| list.iter_mut().find(|crowded| crowded.size == size)) {
            crowded.retry = false;
            return;
        }
        self.crowded.entry(handle).or_default().push(Crowded { size, retry: false });
    }

    fn settle(&mut self, handle: Arc<str>, size: ArtSize, placed: Result<ArtId, scene_render::ArtError>) {
        match placed {
            Ok(id) => {
                if let Some(list) = self.crowded.get_mut(&handle)
                    && let Some(at) = list.iter().position(|crowded| crowded.size == size)
                {
                    list.remove(at);
                    if list.is_empty() {
                        self.crowded.remove(&handle);
                    }
                }
                self.retries.remove(&(Arc::clone(&handle), size));
                let scales = self.scales;
                let list = self.sprites.entry(handle).or_default();
                let stale: Vec<ArtId> = list.iter().filter(|held| held.scale < scales).map(|held| held.id).collect();
                list.retain(|held| held.scale == scales);
                list.push(Held { size, id, pass: self.pass, scale: scales });
                self.retired.extend(stale);
                self.loaded += 1;
                self.revision += 1;
            }
            Err(scene_render::ArtError::AtlasFull) => self.crowd(handle, size),
            Err(error) => self.withhold(handle, unplaced(error)),
        }
    }

    pub fn register(&mut self, renderer: &mut scene_render::Renderer, queue: &wgpu::Queue) {
        for (id, reason) in self.unregistered.drain(..) {
            let _ = renderer.set_art(queue, id, &reason, 0, 0, &[]);
        }
    }

    fn release(&mut self, renderer: &mut scene_render::Renderer, candidates: &[ArtId]) {
        let released: HashSet<ArtId> = renderer.release_art(candidates).into_iter().collect();
        self.freed(released);
    }

    fn freed(&mut self, released: HashSet<ArtId>) {
        if released.is_empty() {
            return;
        }
        self.retired.retain(|id| !released.contains(id));
        self.missing.retain(|_, id| !released.contains(id));
        for list in self.sprites.values_mut() {
            list.retain(|held| !released.contains(&held.id));
        }
        self.sprites.retain(|_, list| !list.is_empty());
        self.revision += 1;
        self.invalidation += 1;
        let mut pictures = false;
        for id in &released {
            self.looks.remove(id);
            pictures |= !self.blanks.remove(id);
        }
        if pictures && !self.crowded.is_empty() {
            for crowded in self.crowded.values_mut().flatten() {
                crowded.retry = true;
            }
            self.revision += 1;
        }
        self.released += released.len() as u64;
        self.free.extend(released);
    }

    fn place(&mut self, renderer: &mut scene_render::Renderer, queue: &wgpu::Queue, id: ArtId, image: &Image) -> Result<(), scene_render::ArtError> {
        match renderer.set_art(queue, id, &image.name, image.width, image.height, &image.rgba) {
            Err(scene_render::ArtError::AtlasFull) => {
                let pass = self.pass;
                let idle: Vec<ArtId> = self.retired.iter().copied().chain(self.sprites.values().flatten().filter(|held| held.pass < pass).map(|held| held.id)).collect();
                self.release(renderer, &idle);
                renderer.set_art(queue, id, &image.name, image.width, image.height, &image.rgba)
            }
            placed => placed,
        }
    }

    fn read(&mut self, result: Result<Arc<dyn Loader>, String>) -> Option<String> {
        self.reading = false;
        match result {
            Ok(loader) => {
                self.loader = Some(loader);
                self.revision += 1;
                None
            }
            Err(why) => {
                self.refuse(why.clone());
                Some(why)
            }
        }
    }

    pub fn reply(&mut self, done: Done, renderer: &mut scene_render::Renderer, queue: &wgpu::Queue) -> Option<String> {
        let named = match done {
            Done::Read { token, result, cpu_ns } if token == self.token => {
                self.cpu_ns += cpu_ns;
                self.read(result)
            }
            Done::Loaded { token, handle, size, result, cpu_ns } if token == self.token => {
                self.cpu_ns += cpu_ns;
                if !self.retired.is_empty() && self.swept != self.pass {
                    self.swept = self.pass;
                    let retired = self.retired.clone();
                    self.release(renderer, &retired);
                }
                if self.asked.remove(&(Arc::clone(&handle), size)) {
                    match result {
                        Ok(image) => {
                            if let Some(note) = &image.fallback {
                                *self.fallbacks.entry(note.clone()).or_default() += 1;
                            }
                            let id = self.id();
                            let placed = self.place(renderer, queue, id, &image).map(|()| id);
                            if let Some(look) = placed.is_ok().then(|| ArtLook::of([image.width, image.height], &image.rgba)).flatten() {
                                self.looks.insert(id, look);
                            }
                            if placed.is_err() {
                                self.free.extend(renderer.release_art(&[id]));
                            }
                            self.settle(handle, size, placed);
                        }
                        Err(unavailable) => self.failed(handle, size, unavailable),
                    }
                }
                None
            }
            Done::Read { .. } | Done::Loaded { .. } => None,
        };
        self.register(renderer, queue);
        named
    }
}

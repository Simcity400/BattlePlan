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
        let before = self.held();
        for list in self.sprites.values_mut() {
            list.retain(|held| !released.contains(&held.id));
        }
        self.sprites.retain(|_, list| !list.is_empty());
        if self.held() != before {
            self.revision += 1;
            self.invalidation += 1;
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_image_far_larger_than_where_it_is_drawn_loads_fitted_to_that_place() {
        let data = std::env::temp_dir().join(format!("battleplan-stored-art-{}", std::process::id()));
        std::fs::create_dir_all(data.join(crate::theme_file::IMAGES)).unwrap();
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, 600, 300);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().unwrap().write_image_data(&vec![90; 600 * 300 * 3]).unwrap();
        std::fs::write(data.join(crate::theme_file::IMAGES).join("big.png"), bytes).unwrap();
        let image = load(None, (&data, 8192), &format!("{STORED_PREFIX}big.png"), [16, 16]).expect("an icon image wider than its slot still loads");
        assert_eq!([image.width, image.height], [16, 8], "fitted to its slot, keeping its shape");
        assert!(load(None, (&data, 8192), &format!("{STORED_PREFIX}gone.png"), [16, 16]).is_err(), "a missing file is named, not drawn");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_badge_backs_its_enclosed_hole_with_its_own_rim_and_leaves_the_outside_clear() {
        let mut rgba = vec![0u8; 5 * 5 * 4];
        for y in 1..4 {
            for x in 1..4 {
                if (x, y) != (2, 2) {
                    rgba[(y * 5 + x) * 4..(y * 5 + x) * 4 + 4].copy_from_slice(&[40, 10, 10, 255]);
                }
            }
        }
        let image = backed(Image { name: "badge".into(), width: 5, height: 5, rgba, fallback: None });
        let px = |x: usize, y: usize| image.rgba[(y * 5 + x) * 4..(y * 5 + x) * 4 + 4].to_vec();
        assert_eq!(px(2, 2), [40, 10, 10, 255], "the hole takes the rim's colour, opaque");
        assert_eq!(px(0, 0)[3], 0, "the outside stays clear");
    }

    #[test]
    fn a_recorded_dlc_shows_the_name_its_recording_gives_and_its_folder_when_it_gives_none() {
        use content_reader_layers::content::LayerRole;
        use content_reader_layers::content::facts::{LayerFacts, PackLayer};
        let layer = |role, id: &str, hash: u8, name: Option<&str>| PackLayer { role, id: id.into(), archive: false, hash: [hash; 32], replace_paths: Vec::new(), dlc_name: name.map(str::to_owned), facts: LayerFacts::Withheld(String::new()) };
        let layers = [layer(LayerRole::Dlc, "dlc014_wtt", 1, Some("Waking the Tiger")), layer(LayerRole::Dlc, "dlc020_unnamed", 2, None), layer(LayerRole::Mod, "dlc099_mod", 3, Some("A Mod"))];
        assert_eq!(dlc_label(&layers, "dlc014_wtt", [1; 32]), "Waking the Tiger");
        assert_eq!(dlc_label(&layers, "dlc020_unnamed", [2; 32]), "dlc020_unnamed", "a DLC the recording does not name keeps its folder, never a guess");
        assert_eq!(dlc_label(&layers, "dlc014_wtt", [9; 32]), "dlc014_wtt", "another build of the DLC is not the recorded one");
        assert_eq!(dlc_label(&layers, "dlc099_mod", [3; 32]), "dlc099_mod", "a mod layer names no DLC");
        assert_eq!(dlc_label(&[], "dlc001_x", [0; 32]), "dlc001_x");
    }

    struct Stub;

    const SIZE: ArtSize = [20, 13];

    fn ok(name: String, pixel: [u8; 4]) -> Result<Image, Unavailable> {
        Ok(Image { name, width: 2, height: 1, rgba: [pixel, pixel].concat(), fallback: None })
    }

    fn at(loader: &dyn Loader, handle: &str) -> Result<Image, Unavailable> {
        dispatch(loader, handle, [1, 1])
    }

    impl Loader for Stub {
        fn flag(&self, handle: &str, [width, height]: ArtSize) -> Result<Image, Unavailable> {
            ok(format!("flag:{handle}:{width}x{height}"), [1, 0, 0, 255])
        }

        fn equipment(&self, icon: EquipmentIcon<'_>, edge: u32) -> Result<Image, Unavailable> {
            match icon {
                EquipmentIcon::Sprite(name) => ok(format!("eq-sprite:{name}:{edge}"), [2, 0, 0, 255]),
                EquipmentIcon::Path(path) => ok(format!("eq-path:{path}:{edge}"), [3, 0, 0, 255]),
                EquipmentIcon::Unresolved(reason) => Err(unavailable(reason)),
            }
        }

        fn unit(&self, unit: &str, edge: u32) -> Result<Image, Unavailable> {
            ok(format!("unit:{unit}:{edge}"), [4, 0, 0, 255])
        }

        fn sprite(&self, name: &str, frame: u32, edge: u32) -> Result<Image, Unavailable> {
            ok(format!("sprite:{name}:{frame}:{edge}"), [5, 0, 0, 255])
        }

        fn portrait(&self, kind: u32, identity: &str, edge: u32) -> Result<Image, Unavailable> {
            ok(format!("portrait:{kind}:{identity}:{edge}"), [6, 0, 0, 255])
        }

        fn resource(&self, token: &str, ordinal: u32, edge: u32) -> Result<Image, Unavailable> {
            ok(format!("resource:{token}:{ordinal}:{edge}"), [7, 0, 0, 255])
        }

        fn text_icon(&self, name: &str, edge: u32) -> Result<Image, Unavailable> {
            ok(format!("text-icon:{name}:{edge}"), [8, 0, 0, 255])
        }

        fn template(&self, custom: u16, unit: Option<&str>, edge: u32) -> Result<Image, Unavailable> {
            ok(format!("template:{custom}:{}:{edge}", unit.unwrap_or("-")), [9, 0, 0, 255])
        }

        fn shield(&self, handle: &str) -> Result<Image, Unavailable> {
            ok(format!("shield:{handle}"), [9, 0, 0, 255])
        }
    }

    #[test]
    fn art_dispatch_routes_every_kind_and_refuses_bad_handles() {
        let flag = dataset::art::flag(["ZZA_zeal", "ZZA"], "ZZA");
        assert_eq!(dispatch(&Stub, &flag.handle, SIZE).unwrap().name, "flag:flag-chain/1/ZZA_zeal;ZZA:20x13", "a flag is asked for at the drawn size");

        let fitted = dispatch(&Stub, &dataset::art::unit("zz_troopers", "TR").handle, [1, 1]).unwrap();
        assert_eq!((fitted.width, fitted.height, fitted.rgba.as_slice()), (1, 1, &[4, 0, 0, 255][..]), "an icon larger than its box is resampled to the box");
        let kept = dispatch(&Stub, &dataset::art::unit("zz_troopers", "TR").handle, SIZE).unwrap();
        assert_eq!((kept.width, kept.height), (2, 1), "a smaller icon is left for the sampler to enlarge");

        let eq_sprite = dataset::art::equipment(EquipmentIcon::Sprite("GFX_zz_carbine"), "carbine");
        assert_eq!(dispatch(&Stub, &eq_sprite.handle, SIZE).unwrap().name, format!("eq-sprite:GFX_zz_carbine:{ICON_EDGE}"));

        let eq_path = dataset::art::equipment(EquipmentIcon::Path("gfx/interface/zz_carbine.png"), "carbine");
        assert_eq!(dispatch(&Stub, &eq_path.handle, SIZE).unwrap().name, format!("eq-path:gfx/interface/zz_carbine.png:{ICON_EDGE}"));

        let eq_unresolved = dataset::art::equipment(EquipmentIcon::Unresolved("no zz carbine picture"), "carbine");
        let stood_in = dispatch(&Stub, &eq_unresolved.handle, SIZE).unwrap();
        assert_eq!((stood_in.name, stood_in.fallback.as_deref()), (format!("sprite:{}:0:{ICON_EDGE}", dataset::art::FALLBACK), Some("GFX_default_fallback_texture stands in: no zz carbine picture")), "an equipment picture that is not resolved stands in with the game's generic placeholder");

        let template = dataset::art::template(121, Some("zz_troopers"), "TR");
        assert_eq!(dispatch(&Stub, &template.handle, SIZE).unwrap().name, format!("template:121:zz_troopers:{ICON_EDGE}"));

        let unit = dataset::art::unit("zz_troopers", "TR");
        assert_eq!(dispatch(&Stub, &unit.handle, SIZE).unwrap().name, format!("unit:zz_troopers:{ICON_EDGE}"));

        let sprite = dataset::art::sprite_frame("GFX_zz_medal", 2, "medal");
        assert_eq!(dispatch(&Stub, &sprite.handle, SIZE).unwrap().name, format!("sprite:GFX_zz_medal:2:{ICON_EDGE}"));

        let portrait = dataset::art::portrait(1, "gfx/leaders/ZZA/zz_leader.png", "LD");
        assert_eq!(dispatch(&Stub, &portrait.handle, SIZE).unwrap().name, format!("portrait:1:gfx/leaders/ZZA/zz_leader.png:{ICON_EDGE}"));

        let resource = dataset::art::resource("zz_ore", 1, "ore");
        assert_eq!(dispatch(&Stub, &resource.handle, SIZE).unwrap().name, format!("resource:zz_ore:1:{ICON_EDGE}"));

        let text_icon = dataset::art::text_icon("zz_quill_icon", "Quills");
        assert_eq!(dispatch(&Stub, &text_icon.handle, SIZE).unwrap().name, format!("text-icon:zz_quill_icon:{ICON_EDGE}"));

        let bad = dispatch(&Stub, "bogus/1/nope", SIZE).expect_err("unknown handle must become a named placeholder");
        assert!(bad.reason.contains("bogus/1/nope"), "{}", bad.reason);
    }

    struct Sparse(&'static [&'static str]);

    impl Loader for Sparse {
        fn flag(&self, handle: &str, _: ArtSize) -> Result<Image, Unavailable> {
            Err(unavailable(format!("{handle} is not drawn")))
        }

        fn equipment(&self, _: EquipmentIcon<'_>, _: u32) -> Result<Image, Unavailable> {
            Err(unavailable("the equipment picture is not drawn"))
        }

        fn unit(&self, unit: &str, _: u32) -> Result<Image, Unavailable> {
            Err(unavailable(format!("{unit} is not drawn")))
        }

        fn sprite(&self, name: &str, frame: u32, edge: u32) -> Result<Image, Unavailable> {
            if self.0.contains(&name) { ok(format!("sprite:{name}:{frame}:{edge}"), [5, 0, 0, 255]) } else { Err(unavailable(format!("{name} is not declared"))) }
        }

        fn portrait(&self, _: u32, identity: &str, _: u32) -> Result<Image, Unavailable> {
            Err(unavailable(format!("{identity} is not drawn")))
        }

        fn resource(&self, token: &str, _: u32, _: u32) -> Result<Image, Unavailable> {
            Err(unavailable(format!("{token} is not drawn")))
        }

        fn text_icon(&self, name: &str, _: u32) -> Result<Image, Unavailable> {
            Err(unavailable(format!("{name} is not drawn")))
        }

        fn template(&self, custom: u16, _: Option<&str>, _: u32) -> Result<Image, Unavailable> {
            Err(unavailable(format!("template {custom} is not drawn")))
        }

        fn shield(&self, handle: &str) -> Result<Image, Unavailable> {
            Err(unavailable(format!("{handle} is not drawn")))
        }
    }

    #[test]
    fn a_missing_picture_draws_the_games_placeholder_for_its_kind_then_the_generic_one_and_a_flag_none() {
        use dataset::art::{FALLBACK, IDEA_UNKNOWN, PORTRAIT_UNKNOWN, UNIT_UNKNOWN};
        let held = Sparse(&[IDEA_UNKNOWN, PORTRAIT_UNKNOWN, UNIT_UNKNOWN, FALLBACK, "GFX_zz_drawn"]);
        let drawn = |loader: &dyn Loader, art: &widget_data::Art| dispatch(loader, &art.handle, SIZE).map(|image| (image.name, image.fallback));
        let sprite = |name: &str| format!("sprite:{name}:0:{ICON_EDGE}");
        let idea = dataset::art::standing_in(IDEA_UNKNOWN, dataset::art::sprite("GFX_idea_zz_rain", "Rain"));
        assert_eq!(drawn(&held, &dataset::art::standing_in(IDEA_UNKNOWN, dataset::art::sprite("GFX_zz_drawn", "D"))), Ok((sprite("GFX_zz_drawn"), None)), "a picture that is drawn needs no placeholder");
        assert!(matches!(drawn(&held, &idea), Ok((name, Some(why))) if name == sprite(IDEA_UNKNOWN) && why.contains("GFX_idea_zz_rain")), "an idea without its picture draws the idea placeholder, noting why");
        assert!(matches!(drawn(&held, &dataset::art::portrait(1, "gfx/leaders/zz_gone.dds", "LD")), Ok((name, Some(_))) if name == sprite(PORTRAIT_UNKNOWN)));
        assert!(matches!(drawn(&held, &dataset::art::unit("zz_troopers", "TR")), Ok((name, Some(_))) if name == sprite(UNIT_UNKNOWN)));
        assert!(matches!(drawn(&held, &dataset::art::equipment(EquipmentIcon::Sprite("GFX_zz_gone"), "eq")), Ok((name, Some(_))) if name == sprite(FALLBACK)), "art the game has no placeholder of its own for draws the generic one");
        assert!(matches!(drawn(&Sparse(&[FALLBACK]), &idea), Ok((name, Some(_))) if name == sprite(FALLBACK)), "a recording without the idea placeholder falls to the generic one");
        assert!(matches!(drawn(&Sparse(&[]), &idea), Err(why) if why.reason.contains("GFX_idea_zz_rain")), "without either placeholder the picture is not recorded, naming why");
        assert!(drawn(&held, &dataset::art::flag(["ZZA"], "ZZA")).is_err(), "the game draws no placeholder for a flag");
        let unread = dataset::art::unknown(IDEA_UNKNOWN, "Rain", "The idea's icon is unreadable");
        assert!(matches!(drawn(&held, &unread), Ok((name, Some(why))) if name == sprite(IDEA_UNKNOWN) && why.contains("The idea's icon is unreadable")), "a picture that cannot be looked up draws its kind's placeholder, the reason kept for debug output");
    }

    #[test]
    fn a_full_atlas_draws_nothing_in_place_of_a_picture_until_space_is_released_and_a_new_scale_keeps_the_old_size_drawn() {
        let flag = dataset::art::flag(["ZZA"], "ZZA").handle;
        let other = dataset::art::flag(["ZZB"], "ZZB").handle;
        let lost = dataset::art::flag(["ZZC"], "ZZC").handle;
        let want = |handle: &Arc<str>, size: ArtSize| vec![(Arc::clone(handle), size)];
        let arrive = |art: &mut Art, handle: &Arc<str>, size: ArtSize, placed: Result<ArtId, scene_render::ArtError>| {
            art.asked.remove(&(Arc::clone(handle), size));
            art.settle(Arc::clone(handle), size, placed);
        };
        let mut art = Art { loader: Some(Arc::new(Stub)), ..Art::default() };
        art.rescale(1.0);

        assert_eq!(art.wanted(want(&flag, SIZE)), want(&flag, SIZE));
        arrive(&mut art, &flag, SIZE, Err(scene_render::ArtError::AtlasFull));
        assert_eq!(art.sprite(&flag, SIZE), None, "a full atlas is not a content fact: nothing stands in for the picture, so no Not Recorded mark is drawn");
        assert!(!art.shown(&flag) && art.placeholders == 0);
        assert_eq!(art.wanted(want(&flag, [32, 21])), want(&flag, [32, 21]), "the flag is still asked at other sizes");
        assert!(art.wanted(want(&flag, SIZE)).is_empty(), "no retry before the renderer releases space");

        arrive(&mut art, &other, SIZE, Ok(ArtId(90)));
        art.freed(HashSet::from([ArtId(90)]));
        assert_eq!(art.wanted(want(&flag, SIZE)), want(&flag, SIZE), "a released picture makes room, so the flag is asked again");
        arrive(&mut art, &flag, SIZE, Ok(ArtId(91)));
        assert_eq!(art.sprite(&flag, SIZE), Some(ArtId(91)));
        assert!(!art.placeholder(ArtId(91)) && art.shown(&flag));

        assert_eq!(art.wanted(want(&other, SIZE)), want(&other, SIZE));
        arrive(&mut art, &other, SIZE, Err(scene_render::ArtError::AtlasFull));
        let blank = art.reserve();
        art.blanks.insert(blank);
        art.freed(HashSet::from([blank]));
        assert!(art.wanted(want(&other, SIZE)).is_empty(), "releasing a placeholder frees no atlas space, so nothing is retried");

        art.withhold(Arc::clone(&lost), "zz flag unavailable".to_owned());
        let unavailable = art.sprite(&lost, SIZE).expect("content that is missing has a placeholder");
        assert_eq!(art.sprite(&lost, [32, 21]), Some(unavailable), "missing content is missing at every size");
        assert!(art.wanted(want(&lost, [32, 21])).is_empty());

        art.rescale(2.0);
        assert_eq!(art.sprite(&flag, [40, 26]), Some(ArtId(91)), "a new scale keeps the old size drawn until the new one arrives");
        assert_eq!(art.wanted(want(&flag, [40, 26])), want(&flag, [40, 26]));
        arrive(&mut art, &flag, [40, 26], Ok(ArtId(92)));
        assert_eq!(art.sprite(&flag, [40, 26]), Some(ArtId(92)));
        assert!(art.retired.contains(&ArtId(91)), "the old size is released once the new one is drawn");
    }

    #[test]
    fn an_atlas_that_can_draw_no_art_gives_every_picture_its_named_placeholder_before_it_is_asked_for() {
        let flag = dataset::art::flag(["ZZA"], "ZZA").handle;
        let recording = PathBuf::from("zz.battleplan");
        let mut art = Art::default();
        assert_eq!(art.show(Some(Set { recording: recording.clone(), game: None, user: None })), None, "nothing is read without a game folder");
        let shown = art.sprite(&flag, SIZE).expect("a flag never asked for is already known to be missing, so no frame draws it blank");
        assert!(art.placeholder(shown) && !art.shown(&flag) && art.reasons.contains_key(NO_GAME_FOLDER));
        assert_eq!(art.sprite(&dataset::art::sprite("GFX_zz_medal", "medal").handle, [60, 44]), Some(shown), "every kind of picture, at every size");
        assert!(art.wanted(vec![(Arc::clone(&flag), SIZE)]).is_empty());

        assert_eq!(art.show(Some(Set { recording: recording.clone(), game: Some(PathBuf::from("game")), user: None })), None);
        assert_eq!(art.trouble().as_deref(), Some("Paradox user folder not found."));
        let folders = Set { recording, game: Some(PathBuf::from("game")), user: Some(PathBuf::from("user")) };
        assert!(art.show(Some(folders)).is_some());
        assert_eq!(art.sprite(&flag, SIZE), None, "while the installation is read a picture is loading, not missing");
        assert!(art.retired.contains(&shown), "the old placeholder is released");
        assert_eq!(art.read(Err("zz installation unreadable".to_owned())).as_deref(), Some("zz installation unreadable"));
        let unread = art.sprite(&flag, SIZE).expect("an unreadable installation draws no art, so every picture is missing at once");
        assert!(art.placeholder(unread) && art.reasons.contains_key("zz installation unreadable"));
    }

    #[test]
    fn a_picture_that_failed_for_a_passing_reason_is_asked_again_and_only_a_lasting_failure_is_held_missing() {
        let flag = dataset::art::flag(["ZZA"], "ZZA").handle;
        let lost = dataset::art::flag(["ZZC"], "ZZC").handle;
        let want = |handle: &Arc<str>| vec![(Arc::clone(handle), SIZE)];
        let mut art = Art { loader: Some(Arc::new(Stub)), ..Art::default() };
        for _ in 0..RETRIES {
            assert_eq!(art.wanted(want(&flag)), want(&flag));
            art.asked.remove(&(Arc::clone(&flag), SIZE));
            art.failed(Arc::clone(&flag), SIZE, Unavailable::passing("the game file could not be read just now"));
            assert_eq!(art.sprite(&flag, SIZE), None, "a passing failure draws no Not Recorded mark");
        }
        assert_eq!(art.wanted(want(&flag)), want(&flag), "and is asked again");
        art.asked.remove(&(Arc::clone(&flag), SIZE));
        art.failed(Arc::clone(&flag), SIZE, Unavailable::passing("the game file could not be read just now"));
        assert!(art.sprite(&flag, SIZE).is_some_and(|id| art.placeholder(id)), "a failure that keeps coming back is held missing, so it is not asked for ever");

        assert_eq!(art.wanted(want(&lost)), want(&lost));
        art.asked.remove(&(Arc::clone(&lost), SIZE));
        art.failed(Arc::clone(&lost), SIZE, Unavailable::new("no such flag"));
        assert!(art.sprite(&lost, SIZE).is_some_and(|id| art.placeholder(id)) && art.wanted(want(&lost)).is_empty(), "a lasting failure is held missing at once");
        assert_eq!(art.trouble(), Some(format!("2 {UNLOADED_MANY}")), "the app says once how many pictures the installation could not give");
        art.set = Some(Set { recording: PathBuf::from("zz.battleplan"), game: Some(PathBuf::from("game")), user: Some(PathBuf::from("user")) });
        art.retry();
        assert_eq!((art.trouble(), art.sprite(&lost, SIZE)), (None, None), "Try Again forgets what failed, so the next pass asks for it again");
        assert!(decode_resolution(ArtResolution::Pending).is_err_and(|why| why.retry) && decode_resolution(ArtResolution::Failed { reason: "read failed".into(), retryable: true }).is_err_and(|why| why.retry));
        assert!(decode_resolution(ArtResolution::Failed { reason: "bad file".into(), retryable: false }).is_err_and(|why| !why.retry));
    }

    fn png_1x1(rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&rgba).unwrap();
        writer.finish().unwrap();
        out
    }

    #[test]
    fn installed_art_loader_reads_sprite_equipment_unit_portrait_and_resource_from_synthetic_recording() {
        dashboard_base::test_fixtures::game::enter();
        let root = std::env::temp_dir().join(format!("bp-art-dispatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        dashboard_base::catalogue::texture_tests::write_sprite_program(&root);
        let gfx = concat!(
            "spriteTypes = {\n",
            "  spriteType = { name = \"GFX_zz_sprite\" texturefile = \"gfx/interface/zz_sprite.png\" }\n",
            "  spriteType = { name = \"GFX_zz_equip\" texturefile = \"gfx/interface/zz_equip.png\" }\n",
            "  spriteType = { name = \"GFX_unit_zz_troopers_icon_medium\" texturefile = \"gfx/interface/zz_unit.png\" }\n",
            "  spriteType = { name = \"GFX_zz_portrait\" texturefile = \"gfx/leaders/zz_portrait.png\" }\n",
            "  spriteType = { name = \"GFX_zz_resources\" texturefile = \"gfx/interface/zz_resources.png\" noOfFrames = 2 }\n",
            "  spriteType = { name = \"GFX_zz_quill_icon\" texturefile = \"gfx/interface/zz_sprite.png\" }\n",
            "  spriteType = { name = \"GFX_div_templ_7_large\" texturefile = \"gfx/interface/zz_equip.png\" }\n",
            "  spriteType = { name = \"GFX_idea_unknown\" texturefile = \"gfx/interface/zz_replaced.png\" }\n",
            "}\n",
        );
        let gui = concat!(
            "guiTypes = {\n",
            "  containerWindowType = {\n",
            "    name = \"resources_info_entry\"\n",
            "    buttonType = { name = \"resources_icon\" spriteType = \"GFX_zz_resources\" }\n",
            "  }\n",
            "}\n",
        );
        let resources = "resources = {\n  zz_ore = { icon_frame = 2 }\n}\n";
        let defines = concat!(
            "NDefines = { NGraphics = {\n",
            "  COUNTRY_FLAG_TEX_WIDTH = 1, COUNTRY_FLAG_TEX_HEIGHT = 1, COUNTRY_FLAG_TEX_MAX_SIZE = 1,\n",
            "  COUNTRY_FLAG_MEDIUM_TEX_WIDTH = 1, COUNTRY_FLAG_MEDIUM_TEX_HEIGHT = 1, COUNTRY_FLAG_MEDIUM_TEX_MAX_SIZE = 1,\n",
            "  COUNTRY_FLAG_SMALL_TEX_WIDTH = 1, COUNTRY_FLAG_SMALL_TEX_HEIGHT = 1, COUNTRY_FLAG_SMALL_TEX_MAX_SIZE = 1,\n",
            "} }\n",
        );
        let replacing = root.join("mods/zz_replacing");
        std::fs::create_dir_all(replacing.join("gfx/interface")).unwrap();
        std::fs::write(replacing.join("gfx/interface/zz_replaced.png"), png_1x1([5, 6, 7, 255])).unwrap();
        let descriptor = format!("name=\"zz_replacing\"\npath=\"{}\"\n", replacing.display().to_string().replace('\\', "/"));
        let files = [
            ("interface/zz_art.gfx", gfx),
            ("interface/zz_resources.gui", gui),
            ("common/resources/zz_resources.txt", resources),
            ("common/defines/00_graphics.lua", defines),
            ("user/mod/zz_replacing.mod", descriptor.as_str()),
            ("user/dlc_load.json", r#"{"enabled_mods":["mod/zz_replacing.mod"],"disabled_dlcs":[]}"#),
        ];
        let native = dashboard_base::test_fixtures::native_recording_with_facts(&root, &files);
        let mut strip = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut strip, 2, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().unwrap();
            writer.write_image_data(&[10, 20, 30, 255, 200, 150, 50, 255]).unwrap();
            writer.finish().unwrap();
        }
        let flag_tga: [u8; 22] = [0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 32, 0x28, 30, 20, 10, 255];
        std::fs::create_dir_all(root.join("gfx/flags")).unwrap();
        std::fs::create_dir_all(root.join("gfx/interface")).unwrap();
        std::fs::create_dir_all(root.join("gfx/leaders")).unwrap();
        std::fs::write(root.join("gfx/flags/ZZA.tga"), flag_tga).unwrap();
        std::fs::write(root.join("gfx/interface/zz_sprite.png"), png_1x1([11, 22, 33, 255])).unwrap();
        std::fs::write(root.join("gfx/interface/zz_equip.png"), png_1x1([44, 55, 66, 255])).unwrap();
        std::fs::write(root.join("gfx/interface/zz_unit.png"), png_1x1([77, 88, 99, 255])).unwrap();
        std::fs::write(root.join("gfx/leaders/zz_portrait.png"), png_1x1([111, 122, 133, 255])).unwrap();
        std::fs::write(root.join("gfx/interface/zz_resources.png"), strip).unwrap();
        std::fs::write(root.join("gfx/interface/zz_replaced.png"), png_1x1([1, 2, 3, 255])).unwrap();

        let recorded = Recorded::open_path(&native).unwrap();
        let loader = read_native(&recorded, &root, &root.join("user"), &root.join("art-cache"));

        let flag = at(&*loader, &dataset::art::flag(["ZZA_alt", "ZZA"], "ZZA").handle).unwrap();
        assert_eq!((flag.width, flag.height, flag.rgba.as_slice()), (1, 1, &[10, 20, 30, 255][..]));

        let replaced = at(&*loader, &dataset::art::equipment(EquipmentIcon::Path("gfx/interface/zz_replaced.png"), "eq").handle).unwrap();
        assert_eq!(replaced.rgba, [5, 6, 7, 255], "the recorded mod stack's icon replaces the base game's");

        let eq_path = at(&*loader, &dataset::art::equipment(EquipmentIcon::Path("gfx/interface/zz_equip.png"), "eq").handle).unwrap();
        assert_eq!((eq_path.width, eq_path.height, eq_path.rgba.as_slice()), (1, 1, &[44, 55, 66, 255][..]));

        let portrait_path = at(&*loader, &dataset::art::portrait(1, "gfx/leaders/zz_portrait.png", "p").handle).unwrap();
        assert_eq!((portrait_path.width, portrait_path.height, portrait_path.rgba.as_slice()), (1, 1, &[111, 122, 133, 255][..]));

        let has_dxc = shader_pipeline::Compiler::discover_path().is_ok_and(|library| library.is_file());
        let check_shader_sprite = |handle: &str, expected_pixel: [u8; 4], expected_sprite: &str| {
            let result = at(&*loader, handle);
            if has_dxc {
                let image = result.unwrap();
                assert_eq!((image.width, image.height, image.rgba.as_slice()), (1, 1, expected_pixel.as_slice()));
            } else {
                let why = result.expect_err("without staged DXC, shader sprite reports missing compiler").reason;
                assert!(why.contains(expected_sprite) && why.contains("DXC not found"), "{why}");
            }
        };
        check_shader_sprite(&dataset::art::sprite("GFX_zz_sprite", "spr").handle, [11, 22, 33, 255], "GFX_zz_sprite");
        check_shader_sprite(&dataset::art::equipment(EquipmentIcon::Sprite("GFX_zz_equip"), "eq").handle, [44, 55, 66, 255], "GFX_zz_equip");
        check_shader_sprite(&dataset::art::unit("zz_troopers", "tr").handle, [77, 88, 99, 255], "GFX_unit_zz_troopers_icon_medium");
        check_shader_sprite(&dataset::art::portrait(0, "GFX_zz_portrait", "p").handle, [111, 122, 133, 255], "GFX_zz_portrait");
        check_shader_sprite(&dataset::art::resource("zz_ore", 1, "ore").handle, [200, 150, 50, 255], "GFX_zz_resources");

        check_shader_sprite(&dataset::art::text_icon("zz_quill_icon", "q").handle, [11, 22, 33, 255], "GFX_zz_quill_icon");
        let missing_text_icon = at(&*loader, &dataset::art::text_icon("zz_absent_icon", "abs").handle).expect_err("an undeclared text icon becomes a named placeholder");
        assert!(missing_text_icon.reason.contains("zz_absent_icon"), "{}", missing_text_icon.reason);

        if has_dxc {
            let stood_in = at(&*loader, &dataset::art::standing_in(dataset::art::IDEA_UNKNOWN, dataset::art::sprite("GFX_zz_absent", "abs")).handle).unwrap();
            assert_eq!(stood_in.rgba, [5, 6, 7, 255], "the idea placeholder is read through the recorded mod stack, so a mod's own placeholder is drawn");
        }

        let missing_sprite = at(&*loader, &dataset::art::sprite("GFX_zz_absent", "abs").handle).expect_err("undeclared sprite becomes a placeholder");
        assert!(missing_sprite.reason.contains("GFX_zz_absent"), "{}", missing_sprite.reason);

        let missing_unit = at(&*loader, &dataset::art::unit("zz_absent", "abs").handle).expect_err("undeclared unit becomes a placeholder");
        assert!(missing_unit.reason.contains("GFX_unit_zz_absent_icon_medium"), "{}", missing_unit.reason);

        let missing_resource = at(&*loader, &dataset::art::resource("zz_absent", 1, "abs").handle).expect_err("undeclared resource becomes a placeholder");
        assert!(missing_resource.reason.contains("zz_absent"), "{}", missing_resource.reason);

        check_shader_sprite(&dataset::art::template(7, Some("zz_troopers"), "tr").handle, [44, 55, 66, 255], "GFX_div_templ_7_large");
        check_shader_sprite(&dataset::art::template(121, Some("zz_troopers"), "tr").handle, [77, 88, 99, 255], "GFX_unit_zz_troopers_icon_medium");
        let no_template = at(&*loader, &dataset::art::template(121, Some("zz_absent"), "abs").handle).expect_err("an undeclared custom icon over an undeclared unit is a named placeholder");
        assert!(no_template.reason.contains("GFX_div_templ_121_large") && no_template.reason.contains("GFX_unit_zz_absent_icon_medium"), "{}", no_template.reason);
        let no_unit = at(&*loader, &dataset::art::template(121, None, "custom").handle).expect_err("an undeclared custom icon without a unit is a named placeholder");
        assert!(no_unit.reason.contains("GFX_div_templ_121_large") && no_unit.reason.contains("no priority unit"), "{}", no_unit.reason);

        let unresolved_equipment = at(&*loader, &dataset::art::equipment(EquipmentIcon::Unresolved("no zz equipment picture"), "eq").handle)
            .expect_err("an unresolved equipment icon becomes a named placeholder");
        assert_eq!(unresolved_equipment.reason, "no zz equipment picture");

        let _ = std::fs::remove_dir_all(&root);
    }
}

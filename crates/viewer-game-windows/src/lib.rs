use content_reader_gui::gui::native::{self, Element, resources};
#[cfg(test)]
use content_reader_image::dds;
use content_reader_image::native::Decode;
use content_reader_layers::ResolvedLayers;
use content_reader_localisation::localisation::{self, Localisation, Piece, pieces};
use replay_data::rows::TableId;
use replay_frame::frame::DecodedFrame;
use viewer_playback_support::reader_frames::{Framed, Frames};
use eframe::wgpu;
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    fmt, io,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use viewer_foundation::tooltip_text::{TextIcons, Tooltip};
use viewer_gpu::{
    gpu_contract::{OUTPUT_FORMAT, device_descriptor, read_texture, select_adapter},
    ui_scale::valid as valid_ui_scale,
};
use viewer_native_gui::{
    counter_hovers::gui_authored::Authored,
    lazy_icons::LazyTextures,
    native_gui::{
        self, Assets, Hit, Layout, Region, Resources, Sheets, SpriteInfo, Texture,
        lifecycle::{Instance, Tick},
    },
    native_resources::GuiResources,
    sprites::{Batch, IconTextures, Quad, SpritePass, SpriteSheet},
};

#[cfg(test)]
mod tests;

mod compose;
pub mod division_designer;
pub mod equipment_designer;
pub mod event_window;
pub mod facts;
pub mod industrial_organisation;
mod panel;
pub mod refusal;
mod tooltip;

pub use facts::{Art, Asked, Facts, View, Window};
pub use panel::{Panel, PanelBytes, TipPanel};
pub use tooltip::{Tip, TooltipArt};
pub use viewer_native_gui::tooltip_state::{HoverState, TooltipDefines};

pub const SETTLE_TICK: Tick = Tick {
    time: 10.0,
    dt: 10.0,
};
pub const STEADY_TICK: Tick = Tick {
    time: 10.0,
    dt: 0.0,
};
pub const DEFAULT_VIEWPORT: [u32; 2] = [2752, 1152];
pub const BLANK_VALUE: &str = "";
pub const WINDOW_BYTES: u64 = 128 * 1024 * 1024;
pub const DYNAMIC_IMAGE_BYTES: u64 = 32 * 1024 * 1024;
pub const RENDER_BYTES: u64 = 32 * 1024 * 1024;
const MAX_DECODED_FRAMES: usize = 4;
const MAX_SURFACE_DIM: u32 = 4096;
const NO_COUNTRIES: &str =
    "a flag's country is unknown: the hour's countries (CountryAppearance) are not recorded";
const BITMAP_FORMAT: &str =
    "A game window bitmap is drawn only in the viewer's output format; this renderer draws into the app's frame.";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameWindowError {
    Refused(String),
    Failed(String),
    Waiting(String),
    Setup(String),
    Cancelled,
}

impl GameWindowError {
    pub fn refused(message: impl Into<String>) -> Self {
        Self::Refused(message.into())
    }

    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }
}

impl fmt::Display for GameWindowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Refused(text) | Self::Failed(text) | Self::Waiting(text) | Self::Setup(text) => f.write_str(text),
            Self::Cancelled => f.write_str("Request cancelled"),
        }
    }
}

impl std::error::Error for GameWindowError {}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameWindowRequest {
    pub source_id: String,
    pub revision: String,
    pub branch_id: String,
    pub hour: i32,
    pub kind: String,
    #[serde(default)]
    pub target: serde_json::Value,
    #[serde(default = "default_scale")]
    pub scale: f32,
    #[serde(default)]
    pub sub_view: Option<String>,
    #[serde(default)]
    pub scroll: BTreeMap<String, f32>,
}

fn default_scale() -> f32 {
    1.0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameWindowTooltip {
    pub title: String,
    pub body: Option<String>,
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionAlphaMask {
    pub width: u32,
    pub height: u32,
    pub bits_base64: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum GameWindowScrollControl {
    List,
    Step { direction: i32 },
    Track,
    Thumb { travel: i32, thumb: i32 },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameWindowScroll {
    pub list: String,
    pub vertical: bool,
    pub position: f32,
    pub range: f32,
    pub step: f32,
    pub page: f32,
    pub control: GameWindowScrollControl,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameWindowText {
    pub path: String,
    pub label: String,
    pub value: Option<String>,
    pub missing: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Modifiers {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shift: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ctrl: bool,
}

impl Modifiers {
    pub const SHIFT: Self = Self { shift: true, ctrl: false };
    pub const CTRL: Self = Self { shift: false, ctrl: true };
    pub const CTRL_SHIFT: Self = Self { shift: true, ctrl: true };
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameWindowRegion {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub path: String,
    pub rect: [f32; 4],
    pub clip: Option<[f32; 4]>,
    pub disabled: bool,
    pub close: bool,
    #[serde(default)]
    pub passthrough: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preview: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub modified_views: Vec<(Modifiers, String)>,
    pub tooltip: Option<GameWindowTooltip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha_mask: Option<RegionAlphaMask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scroll: Option<GameWindowScroll>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameWindowPlaceholder {
    pub path: String,
    pub rect: [f32; 4],
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameWindowRender {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub png_base64: String,
    pub logical_size: [f32; 2],
    pub pixel_size: [u32; 2],
    pub scale: f32,
    pub read_hour: Option<i32>,
    pub art_from_current_install: bool,
    pub art_label: Option<String>,
    pub regions: Vec<GameWindowRegion>,
    pub warnings: Vec<String>,
    pub text: Vec<GameWindowText>,
    #[serde(default)]
    pub placeholders: Vec<GameWindowPlaceholder>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct InterfaceCacheKey {
    pub source_id: String,
    pub revision: String,
    pub game_dir: PathBuf,
    pub user_dir: PathBuf,
    pub visual_revision: String,
    pub language: String,
    pub force_pow2_textures: bool,
    pub art_stack: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WindowCacheKey {
    pub source_id: String,
    pub revision: String,
    pub game_dir: PathBuf,
    pub user_dir: PathBuf,
    pub visual_revision: String,
    pub language: String,
    pub force_pow2_textures: bool,
    pub art_stack: [u8; 32],
    pub window: String,
}

impl WindowCacheKey {
    pub fn interface_key(&self) -> InterfaceCacheKey {
        InterfaceCacheKey {
            source_id: self.source_id.clone(),
            revision: self.revision.clone(),
            game_dir: self.game_dir.clone(),
            user_dir: self.user_dir.clone(),
            visual_revision: self.visual_revision.clone(),
            language: self.language.clone(),
            force_pow2_textures: self.force_pow2_textures,
            art_stack: self.art_stack,
        }
    }
}

pub struct WindowCache<V> {
    budget: u64,
    held: u64,
    entries: HashMap<WindowCacheKey, (V, u64)>,
    order: VecDeque<WindowCacheKey>,
}

impl<V> WindowCache<V> {
    pub fn new(budget: u64) -> Self {
        Self {
            budget,
            held: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub fn get_mut(&mut self, key: &WindowCacheKey) -> Option<&mut V> {
        if !self.entries.contains_key(key) {
            return None;
        }
        self.touch(key);
        self.entries.get_mut(key).map(|(value, _)| value)
    }

    pub fn insert(&mut self, key: WindowCacheKey, value: V, bytes: u64) -> Vec<V> {
        let mut evicted = Vec::new();
        self.held += bytes;
        if let Some((previous, weight)) = self.entries.insert(key.clone(), (value, bytes)) {
            self.held -= weight;
            evicted.push(previous);
            self.touch(&key);
        } else {
            self.order.push_back(key.clone());
        }
        evicted.extend(self.shed(&key));
        evicted
    }

    pub fn reweigh(&mut self, key: &WindowCacheKey, bytes: u64) -> Vec<V> {
        let Some((_, weight)) = self.entries.get_mut(key) else {
            return Vec::new();
        };
        self.held = self.held - *weight + bytes;
        *weight = bytes;
        self.shed(key)
    }

    fn shed(&mut self, keep: &WindowCacheKey) -> Vec<V> {
        let mut evicted = Vec::new();
        while self.held > self.budget {
            let Some(at) = self.order.iter().position(|held| held != keep) else { break };
            let Some(oldest) = self.order.remove(at) else { break };
            if let Some((removed, weight)) = self.entries.remove(&oldest) {
                self.held -= weight;
                evicted.push(removed);
            }
        }
        evicted
    }

    pub fn remove(&mut self, key: &WindowCacheKey) -> Option<V> {
        if let Some(position) = self.order.iter().position(|existing| existing == key) {
            self.order.remove(position);
        }
        let (value, weight) = self.entries.remove(key)?;
        self.held -= weight;
        Some(value)
    }

    pub fn evict_source(&mut self, source_id: &str) -> Vec<V> {
        let keys: Vec<WindowCacheKey> = self
            .entries
            .keys()
            .filter(|key| key.source_id == source_id)
            .cloned()
            .collect();
        self.order.retain(|key| key.source_id != source_id);
        let mut out = Vec::with_capacity(keys.len());
        for key in keys {
            if let Some((value, weight)) = self.entries.remove(&key) {
                self.held -= weight;
                out.push(value);
            }
        }
        out
    }

    pub fn clear(&mut self) -> Vec<V> {
        self.order.clear();
        self.held = 0;
        self.entries.drain().map(|(_, (value, _))| value).collect()
    }

    pub fn bytes(&self) -> u64 {
        self.held
    }

    pub fn budget(&self) -> u64 {
        self.budget
    }

    pub fn drop_unused_interfaces<I>(
        &self,
        interfaces: &mut HashMap<InterfaceCacheKey, I>,
        loading: &InterfaceCacheKey,
    ) -> Vec<I> {
        let used: HashSet<InterfaceCacheKey> =
            self.entries.keys().map(WindowCacheKey::interface_key).collect();
        let unused: Vec<InterfaceCacheKey> = interfaces
            .keys()
            .filter(|key| *key != loading && !used.contains(*key))
            .cloned()
            .collect();
        unused
            .into_iter()
            .filter_map(|key| interfaces.remove(&key))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn touch(&mut self, key: &WindowCacheKey) {
        if let Some(position) = self.order.iter().position(|existing| existing == key) {
            self.order.remove(position);
        }
        self.order.push_back(key.clone());
    }
}

pub struct GpuContext {
    device: wgpu::Device,
    queue: wgpu::Queue,
    arena: shader_pipeline::gpu::Arena,
    format: wgpu::TextureFormat,
}

impl GpuContext {
    pub fn initialize() -> Result<Self, GameWindowError> {
        let instance = shader_pipeline::gpu::instance();
        let adapters = pollster::block_on(instance.enumerate_adapters(wgpu::Backends::all()));
        let adapter =
            select_adapter(&adapters, None).map_err(|error| GameWindowError::failed(error.to_string()))?;
        let descriptor = device_descriptor(&adapter);
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).map_err(
            |error| {
                GameWindowError::failed(format!(
                    "Could not open graphics device for game window: {error}"
                ))
            },
        )?;
        Ok(Self::in_frame(device, queue, OUTPUT_FORMAT))
    }

    pub fn from_device(device: wgpu::Device, queue: wgpu::Queue) -> Self {
        Self::in_frame(device, queue, OUTPUT_FORMAT)
    }

    pub fn in_frame(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let arena = shader_pipeline::gpu::Arena::new(&device);
        Self {
            device,
            queue,
            arena,
            format,
        }
    }

    pub fn format(&self) -> wgpu::TextureFormat {
        self.format
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub fn arena(&self) -> &shader_pipeline::gpu::Arena {
        &self.arena
    }
}

pub struct SharedInterface {
    pub guis: Arc<native::Guis>,
    pub localisation: Arc<Localisation>,
    pub language: String,
    pub registry: Arc<resources::Registry>,
    pub recorded_registry: Option<Arc<resources::Registry>>,
    icon_content: std::sync::OnceLock<
        Result<Arc<dashboard_base::products::equipment_icon::IconContent>, String>,
    >,
}

impl SharedInterface {
    pub fn load(
        layers: &ResolvedLayers,
        viewport: [u32; 2],
        requested_language: Option<&str>,
    ) -> Result<Self, GameWindowError> {
        let art_layers = layers.presentation();
        let guis =
            native::read_layers_kept_at(art_layers, viewport.map(|value| value as i32)).map_err(
                |error| {
                    GameWindowError::failed(format!("Could not load interface definitions: {error}"))
                },
            )?;
        let selected = match requested_language {
            Some(lang) if !lang.is_empty() => lang.strip_prefix("l_").unwrap_or(lang).to_owned(),
            _ => localisation::selected_language(layers, None).map_err(|error| {
                GameWindowError::failed(format!("Could not determine game language: {error}"))
            })?,
        };
        let localisation = localisation::read_shared(layers, &selected, localisation::read)
            .map_err(|error| {
                GameWindowError::failed(format!("Could not load game localisation: {error}"))
            })?;
        let language = if localisation.language.is_empty() {
            selected
        } else {
            localisation.language.clone()
        };
        let registry = resources::Registry::load_layers_kept(art_layers).map_err(|error| {
            GameWindowError::failed(format!("Could not load interface sprite registry: {error}"))
        })?;
        let recorded_registry = art_layers
            .without_overlays()
            .and_then(|recorded| resources::Registry::load_layers_kept(&recorded).ok());
        Ok(Self {
            guis,
            localisation,
            language,
            registry,
            recorded_registry,
            icon_content: std::sync::OnceLock::new(),
        })
    }

    pub fn icon_content(
        &self,
        layers: &ResolvedLayers,
        units: &Arc<content_reader_key_names::equipment::Database>,
        make_scripted: impl FnOnce() -> Result<dashboard_text::scripted_text::ScriptedContent, String>,
    ) -> Result<Arc<dashboard_base::products::equipment_icon::IconContent>, String> {
        self.icon_content
            .get_or_init(|| {
                let scripted = make_scripted();
                dashboard_base::products::equipment_icon::IconContent::native(
                    Arc::new(layers.clone()),
                    Arc::clone(units),
                    &scripted,
                    self.registry.as_ref(),
                )
                .map(Arc::new)
                .map_err(|error| error.to_string())
            })
            .clone()
    }
}

pub struct WindowGuiAssets<'a> {
    pub gui: &'a GuiResources,
    pub guis: &'a native::Guis,
    pub localisation: &'a Localisation,
    pub physical_viewport: Option<[i32; 2]>,
}

impl Resources for WindowGuiAssets<'_> {
    fn physical_viewport(&self) -> Option<[i32; 2]> {
        self.physical_viewport
    }

    fn sprite(&self, name: &[u8]) -> Option<SpriteInfo> {
        self.gui.sprite(name)
    }

    fn sprite_info(&self, name: &[u8]) -> Option<Cow<'_, SpriteInfo>> {
        self.gui.sprite_info(name).map(Cow::Borrowed)
    }

    fn portrait_texture(&self, _name: &[u8]) -> Option<Texture> {
        None
    }

    fn sprite_alpha(&self, name: &[u8]) -> Option<native_gui::AlphaMask> {
        self.gui.sprite_alpha(name)
    }

    fn unloaded_sprite(&self, name: &[u8]) -> bool {
        self.gui.registry().sprite(name).is_some()
    }

    fn font(&self, name: &[u8]) -> Option<&viewer_native_gui::native_text::Font> {
        self.gui.font(name)
    }

    fn localisation(&self) -> &Localisation {
        self.localisation
    }

    fn text_colors(&self) -> &native::fonts::TextColors {
        self.gui.text_colors()
    }

    fn text_effect(&self) -> Result<viewer_native_gui::native_effects::Effect, String> {
        self.gui.text_effect()
    }

    fn effect(&self, file: &str) -> Result<viewer_native_gui::native_effects::Effect, String> {
        self.gui.effect(file)
    }

    fn shield_flag(&self, _small: bool, _index: i32) -> Result<Option<(Texture, [f32; 4])>, String> {
        Err(NO_COUNTRIES.to_owned())
    }

    fn text_flag(&self, _tag: &str) -> Result<Option<Texture>, String> {
        Err(NO_COUNTRIES.to_owned())
    }

    fn resolved_text_flag(&self, _key: &[u8]) -> Result<Option<Texture>, String> {
        Err(NO_COUNTRIES.to_owned())
    }

    fn resolved_text_flag_key(&self, _text: &[char]) -> Option<usize> {
        None
    }

    fn gui_type(&self, name: &[u8]) -> Option<&Element> {
        self.guis.template(name)
    }

    fn session_text_sprite(&self, name: &[u8]) -> bool {
        self.guis.text_box_named(name)
    }

    fn texture_file(&self, path: &[u8]) -> Option<native_gui::TextureFile> {
        self.gui.texture_file(path)
    }

    fn sprite_animations(&self, sprite: &[u8]) -> Option<Vec<native_gui::AnimationRecord>> {
        self.gui.sprite_animations(sprite)
    }
}

impl Sheets for WindowGuiAssets<'_> {
    fn sheet(&self, sprite: &[u8]) -> Option<&SpriteSheet> {
        self.gui.sheet(sprite)
    }

    fn progress(&self, sprite: &[u8]) -> Option<[&SpriteSheet; 2]> {
        self.gui.progress(sprite)
    }

    fn masking(&self, sprite: &[u8]) -> Option<&SpriteSheet> {
        self.gui.masking(sprite)
    }

    fn mask(&self, sprite: &[u8]) -> Option<&SpriteSheet> {
        self.gui.mask(sprite)
    }
}

pub struct CachedWindow {
    pub guis: Arc<native::Guis>,
    pub gui: GuiResources,
    pub localisation: Arc<Localisation>,
    pub images: Vec<viewer_gpu::textures::GuiSource>,
    pub textures: IconTextures,
    pub lazy: Arc<LazyTextures>,
    pub pass: SpritePass,
    pub warnings: Vec<String>,
    window_name: String,
    registry: Arc<resources::Registry>,
    recorded_registry: Option<Arc<resources::Registry>>,
    font_language: Vec<u8>,
    map_size: [u32; 2],
    decode: Decode,
    base_assets: Assets,
    base_bytes: u64,
    dirty_textures: bool,
    tooltip: Result<Arc<TooltipArt>, String>,
    tooltip_defines: Result<TooltipDefines, String>,
    tooltip_icons: BTreeSet<Vec<u8>>,
}

fn tooltip_defines(layers: &ResolvedLayers) -> Result<TooltipDefines, String> {
    content_reader_defines::defines::for_layers(layers)
        .and_then(|defines| TooltipDefines::read(&defines))
        .map_err(|error| format!("The mod stack's tooltip defines fail to load ({error}): a tooltip opens at once and keeps no screen margin."))
}

fn resolve_map_size(recorded_layers: &ResolvedLayers, warnings: &mut Vec<String>) -> [u32; 2] {
    match shader_pipeline::artwork::map_size(recorded_layers) {
        Ok(size) => size,
        Err(error) => {
            warnings.push(format!(
                "The recorded map size is unknown ({error}): shaders that read the map size draw with a 1x1 map."
            ));
            [1, 1]
        }
    }
}

impl CachedWindow {
    pub fn load(
        gpu: &GpuContext,
        layers: &ResolvedLayers,
        shared: &SharedInterface,
        window_name: &str,
        extra_assets: &Assets,
        decode: Decode,
    ) -> Result<Self, GameWindowError> {
        let mut warnings = Vec::new();
        let art_layers = layers.presentation();
        let guis = Arc::clone(&shared.guis);
        let Some(root) = guis.template(window_name.as_bytes()) else {
            return Err(GameWindowError::refused(missing_window_refusal(window_name)));
        };
        let localisation = Arc::clone(&shared.localisation);
        let font_language = format!("l_{}", shared.language).into_bytes();
        let map_size = resolve_map_size(layers, &mut warnings);
        let mut gui = GuiResources::new(
            Arc::clone(&shared.registry),
            &font_language,
            map_size,
            decode,
        );
        if let Some(recorded_registry) = &shared.recorded_registry {
            gui = gui.with_recorded_registry(Arc::clone(recorded_registry));
        }
        let mut base_assets = native_gui::assets_in(
            root,
            &|name| guis.template(name),
            localisation.as_ref(),
        );
        base_assets.extend(TooltipArt::assets(guis.as_ref(), localisation.as_ref()));
        let mut images = Vec::new();
        gui.load(art_layers, &base_assets, &mut images).map_err(|error| {
            GameWindowError::failed(format!("Could not load assets for '{window_name}': {error}"))
        })?;
        if !extra_assets.sprites.is_empty()
            || !extra_assets.fonts.is_empty()
            || !extra_assets.textures.is_empty()
        {
            gui.load(art_layers, extra_assets, &mut images).map_err(|error| {
                GameWindowError::failed(format!("Could not load extra assets for '{window_name}': {error}"))
            })?;
        }
        if let Some(note) = gui.uncovered_note(window_name) {
            warnings.push(note);
        }
        let textures = IconTextures::from_sources(&gpu.device, &gpu.queue, &images).map_err(|error| {
            GameWindowError::failed(format!(
                "Could not upload textures for '{window_name}': {error}"
            ))
        })?;
        let lazy = LazyTextures::new();
        let mut pass =
            SpritePass::new(&gpu.device, &gpu.queue, &textures, &lazy, gpu.format).map_err(
                |error| {
                    GameWindowError::failed(format!(
                        "Could not prepare renderer for '{window_name}': {error}"
                    ))
                },
            )?;
        pass.set_layer(true);
        pass.warm(&gpu.device, gui.effects());
        let base_bytes = textures.resident_bytes();
        let tooltip = TooltipArt::read(&gui, guis.as_ref(), Arc::clone(&localisation)).map(Arc::new);
        let tooltip_defines = tooltip_defines(layers);
        if let Err(why) = &tooltip_defines {
            warnings.push(why.clone());
        }
        Ok(Self {
            guis,
            gui,
            localisation,
            images,
            textures,
            lazy,
            pass,
            warnings,
            window_name: window_name.to_owned(),
            registry: Arc::clone(&shared.registry),
            recorded_registry: shared.recorded_registry.as_ref().map(Arc::clone),
            font_language,
            map_size,
            decode,
            base_assets,
            base_bytes,
            dirty_textures: false,
            tooltip,
            tooltip_defines,
            tooltip_icons: BTreeSet::new(),
        })
    }

    fn refresh_tooltip(&mut self) {
        self.tooltip = TooltipArt::read(&self.gui, self.guis.as_ref(), Arc::clone(&self.localisation)).map(|art| Arc::new(art.with_icons(&self.gui, &self.tooltip_icons)));
    }

    pub fn ensure_tooltip_icons<'t>(
        &mut self,
        gpu: &GpuContext,
        layers: &ResolvedLayers,
        extra: &Assets,
        texts: impl IntoIterator<Item = &'t str>,
    ) -> Result<bool, GameWindowError> {
        let mut wanted = Assets::default();
        for text in texts {
            wanted.add_text(text);
        }
        wanted.sprites.retain(|name| !self.tooltip_icons.contains(name));
        if wanted.sprites.is_empty() {
            return Ok(false);
        }
        self.tooltip_icons.extend(wanted.sprites.iter().cloned());
        self.base_assets.sprites.extend(wanted.sprites.iter().cloned());
        let mut asked = extra.clone();
        asked.sprites.extend(wanted.sprites);
        let loaded = self.ensure_assets(gpu, layers, &asked);
        self.refresh_tooltip();
        loaded.map(|()| true)
    }

    pub fn bytes(&self) -> u64 {
        self.textures.resident_bytes() + self.pass.held_bytes()
    }

    pub fn ensure_assets(
        &mut self,
        gpu: &GpuContext,
        layers: &ResolvedLayers,
        extra: &Assets,
    ) -> Result<(), GameWindowError> {
        let art_layers = layers.presentation();
        let before = self.images.len();
        let loaded = self.gui.load(art_layers, extra, &mut self.images);
        if self.images.len() != before {
            self.dirty_textures = true;
        }
        loaded.map_err(|error| {
            GameWindowError::failed(format!("Could not load extra window assets: {error}"))
        })?;
        if !self.dirty_textures {
            return Ok(());
        }
        let textures =
            IconTextures::from_sources(&gpu.device, &gpu.queue, &self.images).map_err(|error| {
                GameWindowError::failed(format!("Could not upload extra window textures: {error}"))
            })?;
        if textures.resident_bytes() > self.base_bytes.saturating_add(DYNAMIC_IMAGE_BYTES) {
            drop(textures);
            let mut fresh = GuiResources::new(
                Arc::clone(&self.registry),
                &self.font_language,
                self.map_size,
                self.decode,
            );
            if let Some(recorded_registry) = &self.recorded_registry {
                fresh = fresh.with_recorded_registry(Arc::clone(recorded_registry));
            }
            let mut rebuilt = Vec::new();
            fresh
                .load(art_layers, &self.base_assets, &mut rebuilt)
                .map_err(|error| {
                    GameWindowError::failed(format!(
                        "Could not compact base assets for '{}': {error}",
                        self.window_name
                    ))
                })?;
            fresh
                .load(art_layers, extra, &mut rebuilt)
                .map_err(|error| {
                    GameWindowError::failed(format!(
                        "Could not load extra window assets after compaction: {error}"
                    ))
                })?;
            let textures =
                IconTextures::from_sources(&gpu.device, &gpu.queue, &rebuilt).map_err(|error| {
                    GameWindowError::failed(format!(
                        "Could not upload extra window textures: {error}"
                    ))
                })?;
            let mut pass = SpritePass::new(
                &gpu.device,
                &gpu.queue,
                &textures,
                &self.lazy,
                gpu.format,
            )
            .map_err(|error| {
                GameWindowError::failed(format!(
                    "Could not rebuild renderer for extra assets: {error}"
                ))
            })?;
            pass.set_layer(true);
            pass.warm(&gpu.device, fresh.effects());
            self.gui = fresh;
            self.refresh_tooltip();
            self.images = rebuilt;
            self.base_bytes = textures.resident_bytes();
            self.textures = textures;
            self.pass = pass;
            self.dirty_textures = false;
            return Ok(());
        }
        let mut pass = SpritePass::new(
            &gpu.device,
            &gpu.queue,
            &textures,
            &self.lazy,
            gpu.format,
        )
        .map_err(|error| {
            GameWindowError::failed(format!(
                "Could not rebuild renderer for extra assets: {error}"
            ))
        })?;
        pass.set_layer(true);
        pass.warm(&gpu.device, self.gui.effects());
        self.textures = textures;
        self.pass = pass;
        self.dirty_textures = false;
        Ok(())
    }

    pub fn gui_assets(&self, physical_viewport: [i32; 2]) -> WindowGuiAssets<'_> {
        WindowGuiAssets {
            gui: &self.gui,
            guis: &self.guis,
            localisation: &self.localisation,
            physical_viewport: Some(physical_viewport),
        }
    }
}

pub struct OffscreenOutput {
    pub rgba: Vec<u8>,
    pub png: Vec<u8>,
    pub logical_size: [f32; 2],
    pub pixel_size: [u32; 2],
    pub origin: [f32; 2],
}

pub fn normalize_scale(scale: f32) -> f32 {
    if scale.is_finite() && valid_ui_scale(scale) {
        (scale * 100.0).round() / 100.0
    } else if scale.is_finite() {
        scale.clamp(0.5, 3.0)
    } else {
        1.0
    }
}

pub fn missing_window_refusal(window_name: &str) -> String {
    format!(
        "Game window '{window_name}' is not declared in the loaded interface files (unsupported mod or missing game files)."
    )
}

pub fn unsupported_window_kind_refusal(kind: &str) -> String {
    format!("Game window '{kind}' is not supported yet.")
}

pub fn read_through(frames: &Frames, branch: u64, hour: i32, tables: &[TableId]) -> Result<Box<DecodedFrame>, GameWindowError> {
    frames.declare(branch, tables);
    match frames.at(branch, hour, tables, None) {
        Framed::Frame(frame) => Ok(frame),
        Framed::Gap(reason) => Err(GameWindowError::refused(format!("Hour {hour} is not recorded on this branch: {reason}"))),
        Framed::Refused(why) => Err(GameWindowError::failed(format!("Could not seek recording to hour {hour}: {why}"))),
        Framed::NotReady => Err(GameWindowError::Cancelled),
    }
}

pub fn batch_bounds(batch: &Batch) -> Option<[i32; 4]> {
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for quad in &batch.quads {
        let (mut x0, mut y0, mut x1, mut y1) = if let Some(exact) = &quad.exact {
            let mut qx0 = f32::INFINITY;
            let mut qy0 = f32::INFINITY;
            let mut qx1 = f32::NEG_INFINITY;
            let mut qy1 = f32::NEG_INFINITY;
            for [cx, cy] in exact.corners {
                qx0 = qx0.min(cx);
                qy0 = qy0.min(cy);
                qx1 = qx1.max(cx);
                qy1 = qy1.max(cy);
            }
            if let Some([left, top, right, bottom]) = exact.scissor {
                qx0 = qx0.max(left as f32);
                qy0 = qy0.max(top as f32);
                qx1 = qx1.min(right as f32);
                qy1 = qy1.min(bottom as f32);
            }
            (qx0, qy0, qx1, qy1)
        } else {
            let [x, y, w, h] = quad.screen_bounds();
            (x, y, x + w, y + h)
        };
        if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
            continue;
        }
        if x1 <= x0 || y1 <= y0 {
            continue;
        }
        x0 = x0.min(x1);
        y0 = y0.min(y1);
        x1 = x1.max(x0);
        y1 = y1.max(y0);
        min_x = min_x.min(x0);
        min_y = min_y.min(y0);
        max_x = max_x.max(x1);
        max_y = max_y.max(y1);
    }
    if !min_x.is_finite() || !min_y.is_finite() || max_x <= min_x || max_y <= min_y {
        return None;
    }
    let left = min_x.floor() as i32;
    let top = min_y.floor() as i32;
    let width = (max_x.ceil() as i32 - left).max(1);
    let height = (max_y.ceil() as i32 - top).max(1);
    Some([left, top, width, height])
}

fn unpremultiply_rgba(rgba: &mut [u8]) {
    for pixel in rgba.chunks_exact_mut(4) {
        let a = pixel[3];
        if a == 0 {
            pixel[0] = 0;
            pixel[1] = 0;
            pixel[2] = 0;
        } else if a < 255 {
            let alpha = u32::from(a);
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
}

fn trim_transparent_edges(
    rgba: Vec<u8>,
    pixel_size: [u32; 2],
    origin: [i32; 2],
    scale: f32,
) -> Result<(Vec<u8>, [f32; 2], [u32; 2], [f32; 2]), GameWindowError> {
    let width = pixel_size[0] as usize;
    let height = pixel_size[1] as usize;
    let mut min_x = width;
    let mut min_y = height;
    let mut max_x = 0usize;
    let mut max_y = 0usize;
    let mut any_visible = false;
    for y in 0..height {
        let row = y * width * 4;
        for x in 0..width {
            if rgba[row + x * 4 + 3] > 0 {
                any_visible = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if !any_visible {
        return Err(GameWindowError::refused(
            "Game window produced no visible pixels (missing artwork or refused shader).",
        ));
    }
    let crop_x0 = min_x;
    let crop_y0 = min_y;
    let crop_x1 = max_x + 1;
    let crop_y1 = max_y + 1;
    let new_w = crop_x1 - crop_x0;
    let new_h = crop_y1 - crop_y0;
    let new_logical = [new_w as f32 / scale, new_h as f32 / scale];
    let new_origin = [
        origin[0] as f32 + crop_x0 as f32 / scale,
        origin[1] as f32 + crop_y0 as f32 / scale,
    ];
    if crop_x0 == 0 && crop_y0 == 0 && crop_x1 == width && crop_y1 == height {
        return Ok((rgba, new_logical, pixel_size, new_origin));
    }
    let mut cropped = Vec::with_capacity(new_w * new_h * 4);
    for y in crop_y0..crop_y1 {
        let start = (y * width + crop_x0) * 4;
        cropped.extend_from_slice(&rgba[start..start + new_w * 4]);
    }
    Ok((cropped, new_logical, [new_w as u32, new_h as u32], new_origin))
}

pub struct ComposedSubWindow {
    pub before_part: usize,
    pub parts: Vec<native_gui::Part>,
    pub regions: Vec<Region>,
    pub diagnostics: Vec<native_gui::Diagnostic>,
    pub root_window: String,
    pub path_prefix: String,
    pub close_paths: Vec<String>,
    pub tooltip_overrides: BTreeMap<String, GameWindowTooltip>,
    pub views: BTreeMap<String, String>,
    pub labels: BTreeMap<String, String>,
}

#[derive(Default)]
pub struct ComposedPlan {
    pub sub_windows: Vec<ComposedSubWindow>,
    pub extra_regions: Vec<GameWindowRegion>,
    pub warnings: Vec<String>,
    pub title: Option<String>,
    pub read_hour: Option<i32>,
    pub art_label: Option<String>,
    pub view_links: BTreeMap<String, String>,
    pub view_labels: BTreeMap<String, String>,
    pub previews: BTreeMap<String, String>,
    pub modified_views: BTreeMap<String, Vec<(Modifiers, String)>>,
    pub covers: Vec<(usize, [f32; 4])>,
    scroll: BTreeMap<String, f32>,
    scrollbars: Vec<ComposedSubWindow>,
    text: Vec<GameWindowText>,
    placeholders: Vec<(String, Option<[f32; 4]>, GameWindowTooltip)>,
    art: BTreeSet<String>,
}

impl ComposedPlan {
    pub fn scrolled(scroll: BTreeMap<String, f32>) -> Self {
        Self {
            scroll,
            ..Self::default()
        }
    }

    pub fn cover(&mut self, layout: &Layout, path: &str) {
        let inside = |part: &str| part == path || part.strip_prefix(path).is_some_and(|rest| rest.starts_with('/') || rest.starts_with('.'));
        let rect = layout.regions.iter().find(|region| region.path == path).map(|region| region.rect);
        if let (Some(rect), Some(above)) = (rect, layout.parts.iter().position(|part| inside(&part.path))) {
            self.covers.push((above, rect));
        }
    }

    pub fn scroll_position(&self, list: &str) -> f32 {
        self.scroll.get(list).copied().filter(|position| position.is_finite()).unwrap_or(0.0)
    }

    pub fn text(&mut self, path: &str, label: &str, value: Result<String, String>) {
        let (value, missing) = match value {
            Ok(value) => (Some(value), None),
            Err(missing) => (None, Some(missing)),
        };
        self.text.push(GameWindowText {
            path: path.to_owned(),
            label: strip_markup(label),
            value: value.map(|value| strip_markup(&value)),
            missing,
        });
    }

    pub fn placeholder(&mut self, path: &str, rect: Option<[f32; 4]>, item: &str, asset: &str, reason: &str) {
        let missing = format!("{asset}: {reason}");
        self.text(path, item, Err(missing.clone()));
        self.warnings.push(format!("{item}: {missing}"));
        self.art.insert(path.to_owned());
        self.placeholders.push((
            path.to_owned(),
            rect,
            GameWindowTooltip {
                title: item.to_owned(),
                body: None,
                detail: None,
                missing: Vec::new(),
            },
        ));
    }

    fn place_placeholders(&mut self, layout: &mut Layout) -> Vec<GameWindowPlaceholder> {
        let mut placed = Vec::with_capacity(self.placeholders.len());
        for (path, rect, tooltip) in std::mem::take(&mut self.placeholders) {
            let rect = rect.or_else(|| blank(layout, &path).map(|region| region.rect));
            let Some(rect) = rect else {
                self.warnings.push(format!("{}: not drawn at {path}", tooltip.title));
                continue;
            };
            placed.push(GameWindowPlaceholder {
                path: path.clone(),
                rect,
                label: tooltip.title.clone(),
            });
            self.extra_regions.push(GameWindowRegion {
                label: None,
                path,
                rect,
                clip: None,
                disabled: true,
                close: false,
                passthrough: false,
                view: None,
                preview: None,
                modified_views: Vec::new(),
                tooltip: Some(tooltip),
                alpha_mask: None,
                scroll: None,
            });
        }
        placed
    }

    fn register_list_scrollbar(
        &mut self,
        list: &Element,
        holder: &native_gui::Holder,
        rows: &mut native_gui::widgets::ListBoxRows,
        meta: ListScrollMeta,
    ) -> [i32; 4] {
        let [x, y, width, height] = rows.rect;
        let own = [
            holder.logical[0] + x,
            holder.logical[1] + y,
            holder.logical[0] + x + width,
            holder.logical[1] + y + height,
        ];
        let bounds @ [left, top, right, bottom] = match holder.clip {
            Some(clip) => [
                own[0].max(clip[0]),
                own[1].max(clip[1]),
                own[2].min(clip[2]),
                own[3].min(clip[3]),
            ],
            None => own,
        };
        if rows.range > 0 {
            let scroll = |control| {
                Some(GameWindowScroll {
                    list: list.path.clone(),
                    vertical: meta.vertical,
                    position: meta.position,
                    range: meta.range,
                    step: meta.step,
                    page: rows.page.max(1) as f32,
                    control,
                })
            };
            self.extra_regions.push(GameWindowRegion {
                label: None,
                path: list.path.clone(),
                rect: [
                    left as f32,
                    top as f32,
                    (right - left).max(0) as f32,
                    (bottom - top).max(0) as f32,
                ],
                clip: None,
                disabled: false,
                close: false,
                passthrough: true,
                view: None,
                preview: None,
                modified_views: Vec::new(),
                tooltip: None,
                alpha_mask: None,
                scroll: scroll(GameWindowScrollControl::List),
            });
            let (controls, regions): (Vec<_>, Vec<_>) = rows.controls.drain(..).unzip();
            for (control, region) in controls.into_iter().zip(holder.place_regions([0, 0], &regions)) {
                let control = match control {
                    native_gui::widgets::ListControl::Step(direction) => {
                        GameWindowScrollControl::Step { direction }
                    }
                    native_gui::widgets::ListControl::Track => GameWindowScrollControl::Track,
                    native_gui::widgets::ListControl::Thumb(slide) => GameWindowScrollControl::Thumb {
                        travel: slide.travel,
                        thumb: slide.thumb,
                    },
                };
                self.extra_regions.push(GameWindowRegion {
                    label: None,
                    path: format!("{}:scrollbar/{}", list.path, region.path),
                    rect: region.rect,
                    clip: region.clip.map(|[left, top, right, bottom]| {
                        [
                            left as f32,
                            top as f32,
                            (right - left).max(0) as f32,
                            (bottom - top).max(0) as f32,
                        ]
                    }),
                    disabled: region.disabled,
                    close: false,
                    passthrough: false,
                    view: None,
                    preview: None,
                    modified_views: Vec::new(),
                    tooltip: None,
                    alpha_mask: None,
                    scroll: scroll(control),
                });
            }
            self.scrollbars.push(ComposedSubWindow {
                labels: Default::default(),
                views: Default::default(),
                before_part: holder.before,
                parts: holder.place_scrollbar(rows),
                regions: Vec::new(),
                diagnostics: std::mem::take(&mut rows.diagnostics),
                root_window: list.path.clone(),
                path_prefix: format!("{}:scrollbar/", list.path),
                close_paths: Vec::new(),
                tooltip_overrides: BTreeMap::new(),
            });
        }
        bounds
    }

    pub fn scroll_steps(&mut self, path: &str, rect: [f32; 4], range: usize, page: usize) -> usize {
        let top = range as f32;
        let position = self.scroll.get(path).copied().filter(|position| position.is_finite()).unwrap_or(0.0).clamp(0.0, top).round();
        if range > 0 {
            self.extra_regions.push(GameWindowRegion {
                label: None,
                path: path.to_owned(),
                rect,
                clip: None,
                disabled: false,
                close: false,
                passthrough: true,
                view: None,
                preview: None,
                modified_views: Vec::new(),
                tooltip: None,
                alpha_mask: None,
                scroll: Some(GameWindowScroll { list: path.to_owned(), vertical: true, position, range: top, step: 1.0, page: page.max(1) as f32, control: GameWindowScrollControl::List }),
            });
        }
        position as usize
    }

    pub fn list_uniform_rows(
        &mut self,
        list: &Element,
        holder: &native_gui::Holder,
        item_size: [i32; 2],
        count: usize,
        visible: std::ops::Range<usize>,
        resources: &dyn Resources,
    ) -> Result<Vec<(usize, [i32; 2])>, GameWindowError> {
        let native::Fields::ListBox(fields) = &list.fields else {
            return Err(GameWindowError::failed(format!("{} is not a list box", list.path)));
        };
        let mut bindings = native_gui::Bindings::default();
        bindings.viewport = Some(DEFAULT_VIEWPORT.map(|value| value as i32));
        bindings.regions = true;
        let smooth = list.kind == native::Kind::SmoothListBox;
        let vertical = !(smooth && fields.horizontal != 0);
        let range = uniform_list_overflow(smooth, vertical, fields, item_size, count) as f32;
        let position = self
            .scroll
            .get(&list.path)
            .copied()
            .filter(|position| position.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, range);
        let start = visible.start.min(count);
        let end = visible.end.min(count).max(start);
        let mut rows = native_gui::widgets::list_box_uniform_rows(
            list,
            item_size,
            count,
            start..end,
            (position > 0.0).then_some(position),
            resources,
            &bindings,
        )
        .map_err(|refusals| GameWindowError::failed(format_refusals(&refusals)))?;
        let step = if smooth {
            item_size[usize::from(vertical)].max(1) as f32
        } else {
            1.0
        };
        let [left, top, right, bottom] = self.register_list_scrollbar(
            list,
            holder,
            &mut rows,
            ListScrollMeta {
                vertical,
                position,
                range,
                step,
            },
        );
        let [width, height] = item_size;
        Ok((start..end)
            .zip(rows.places)
            .filter_map(|(index, place)| {
                place
                    .filter(|&[x, y]| {
                        let x = holder.logical[0] + x;
                        let y = holder.logical[1] + y;
                        x < right && x + width > left && y < bottom && y + height > top
                    })
                    .map(|place| (index, place))
            })
            .collect())
    }

    pub fn list_rows(
        &mut self,
        list: &Element,
        holder: &native_gui::Holder,
        sizes: &[[i32; 2]],
        resources: &dyn Resources,
    ) -> Result<Vec<Option<[i32; 2]>>, GameWindowError> {
        let native::Fields::ListBox(fields) = &list.fields else {
            return Err(GameWindowError::failed(format!("{} is not a list box", list.path)));
        };
        let mut bindings = native_gui::Bindings::default();
        bindings.viewport = Some(DEFAULT_VIEWPORT.map(|value| value as i32));
        bindings.regions = true;
        let smooth = list.kind == native::Kind::SmoothListBox;
        let vertical = !(smooth && fields.horizontal != 0);
        let range = list_overflow(smooth, vertical, fields, sizes) as f32;
        let position = self
            .scroll
            .get(&list.path)
            .copied()
            .filter(|position| position.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, range);
        let mut rows = native_gui::widgets::list_box_rows(
            list,
            sizes,
            (position > 0.0).then_some(position),
            resources,
            &bindings,
        )
        .map_err(|refusals| GameWindowError::failed(format_refusals(&refusals)))?;
        let [left, top, right, bottom] = self.register_list_scrollbar(
            list,
            holder,
            &mut rows,
            ListScrollMeta {
                vertical,
                position,
                range,
                step: list_row_step(smooth, vertical, sizes),
            },
        );
        Ok(rows
            .places
            .iter()
            .zip(sizes)
            .map(|(place, &[width, height])| {
                place.filter(|&[x, y]| {
                    let x = holder.logical[0] + x;
                    let y = holder.logical[1] + y;
                    x < right && x + width > left && y < bottom && y + height > top
                })
            })
            .collect())
    }
}

struct ListScrollMeta {
    vertical: bool,
    position: f32,
    range: f32,
    step: f32,
}

fn uniform_list_overflow(
    smooth: bool,
    vertical: bool,
    fields: &native::ListBox,
    item_size: [i32; 2],
    count: usize,
) -> i32 {
    if count == 0 {
        return 0;
    }
    if smooth {
        let axis = usize::from(vertical);
        let run = i64::from(item_size[axis]) * count as i64;
        (run - i64::from(fields.size[axis])).clamp(0, i64::from(i32::MAX)) as i32
    } else {
        let fit = if item_size[1] > 0 {
            fields.size[1] / item_size[1]
        } else {
            0
        };
        (count as i32).saturating_sub(fit).max(0)
    }
}

pub fn blank(layout: &mut Layout, path: &str) -> Option<Region> {
    let region = layout.regions.iter().find(|region| region.path == path)?.clone();
    layout.parts.retain(|part| part.path != path);
    layout.regions.retain(|region| region.path != path);
    Some(region)
}

fn list_overflow(smooth: bool, vertical: bool, fields: &native::ListBox, sizes: &[[i32; 2]]) -> i32 {
    if smooth {
        let axis = usize::from(vertical);
        let run: i64 = sizes.iter().map(|size| i64::from(size[axis])).sum();
        (run - i64::from(fields.size[axis])).clamp(0, i64::from(i32::MAX)) as i32
    } else {
        let fit = match sizes.last() {
            Some(&[_, height]) if height > 0 => fields.size[1] / height,
            _ => 0,
        };
        (sizes.len() as i32).saturating_sub(fit).max(0)
    }
}

fn list_row_step(smooth: bool, vertical: bool, sizes: &[[i32; 2]]) -> f32 {
    match (smooth, sizes.first()) {
        (true, Some(&[width, height])) => (if vertical { height } else { width }).max(1) as f32,
        _ => 1.0,
    }
}

pub fn container_holder(layout: &Layout, container_path: &str) -> Option<native_gui::Holder> {
    let region = layout
        .regions
        .iter()
        .find(|region| region.path == container_path)?;
    let dot_prefix = format!("{container_path}.");
    let slash_prefix = format!("{container_path}/");
    let before = layout
        .parts
        .iter()
        .enumerate()
        .rev()
        .find(|(_, part)| {
            part.path == container_path
                || part.path.starts_with(&dot_prefix)
                || part.path.starts_with(&slash_prefix)
        })
        .map_or(layout.parts.len(), |(index, _)| index + 1);
    Some(native_gui::Holder {
        path: container_path.to_owned(),
        child: None,
        content: [region.rect[2].round() as i32, region.rect[3].round() as i32],
        origin: [region.rect[0], region.rect[1]],
        scale: 1.0,
        hit_scales: Some(Vec::new()),
        logical: [region.rect[0].round() as i32, region.rect[1].round() as i32],
        clip: region.clip,
        opacity: 1.0,
        before,
        position: None,
    })
}

pub fn merge_composed_layout(main_layout: &Layout, sub_windows: &[ComposedSubWindow]) -> Layout {
    let extra_parts: usize = sub_windows.iter().map(|sub| sub.parts.len()).sum();
    let mut parts = Vec::with_capacity(main_layout.parts.len() + extra_parts);
    let main_len = main_layout.parts.len();
    for index in 0..=main_len {
        for sub in sub_windows {
            if sub.before_part.min(main_len) == index {
                parts.extend(sub.parts.iter().cloned());
            }
        }
        if let Some(part) = main_layout.parts.get(index) {
            parts.push(part.clone());
        }
    }
    let mut diagnostics = main_layout.diagnostics.clone();
    for sub in sub_windows {
        diagnostics.extend(sub.diagnostics.iter().cloned());
    }
    Layout {
        size: main_layout.size,
        parts,
        holders: Vec::new(),
        regions: Vec::new(),
        diagnostics,
        pointed: None,
        hovered: None,
        target: None,
        boxes: Vec::new(),
        read_flags: main_layout.read_flags,
    }
}

fn empty_art_refusal(layout: &Layout) -> GameWindowError {
    let details: Vec<String> = layout
        .diagnostics
        .iter()
        .take(4)
        .map(|d| format!("{}: {}", d.path, d.detail))
        .collect();
    if details.is_empty() {
        GameWindowError::refused(
            "Game window produced no drawable art (missing artwork or unsupported interface layout).",
        )
    } else {
        GameWindowError::refused(format!(
            "Game window produced no drawable art ({}).",
            details.join("; ")
        ))
    }
}

pub fn render_composed_layout_offscreen(
    gpu: &GpuContext,
    pass: &mut SpritePass,
    main_layout: &Layout,
    sub_windows: &[ComposedSubWindow],
    sheets: &dyn Sheets,
    scale: f32,
) -> Result<OffscreenOutput, GameWindowError> {
    let merged = merge_composed_layout(main_layout, sub_windows);
    render_layout_offscreen(gpu, pass, &merged, sheets, scale)
}

pub fn compose_batch(layout: &Layout, sheets: &dyn Sheets) -> Result<(Batch, [i32; 4]), GameWindowError> {
    if layout.parts.is_empty() {
        return Err(empty_art_refusal(layout));
    }
    let mut probe = Batch::default();
    native_gui::draw(layout, [0, 0], sheets, &mut probe)
        .map_err(|refusal| GameWindowError::failed(format!("Could not draw game window: {refusal}")))?;
    let Some(extent @ [min_x, min_y, _, _]) = batch_bounds(&probe) else {
        return Err(empty_art_refusal(layout));
    };
    if min_x == 0 && min_y == 0 {
        return Ok((probe, extent));
    }
    let mut shifted = Batch::default();
    native_gui::draw(layout, [-min_x, -min_y], sheets, &mut shifted).map_err(|refusal| {
        GameWindowError::failed(format!("Could not draw game window: {refusal}"))
    })?;
    Ok((shifted, extent))
}

pub fn surface_pixels(logical_size: [u32; 2], scale: f32) -> Result<[u32; 2], GameWindowError> {
    let scale = normalize_scale(scale);
    let pixel_w = (logical_size[0] as f32 * scale).round() as u64;
    let pixel_h = (logical_size[1] as f32 * scale).round() as u64;
    if pixel_w == 0 || pixel_h == 0 {
        return Err(GameWindowError::refused(
            "Game window has an empty drawable extent.",
        ));
    }
    if pixel_w > u64::from(MAX_SURFACE_DIM) || pixel_h > u64::from(MAX_SURFACE_DIM) {
        return Err(GameWindowError::refused(format!(
            "Game window surface {}×{} at {:.2}× scale exceeds the {}×{} off-screen limit.",
            logical_size[0], logical_size[1], scale, MAX_SURFACE_DIM, MAX_SURFACE_DIM
        )));
    }
    Ok([pixel_w as u32, pixel_h as u32])
}

pub fn render_layout_offscreen(
    gpu: &GpuContext,
    pass: &mut SpritePass,
    layout: &Layout,
    sheets: &dyn Sheets,
    scale: f32,
) -> Result<OffscreenOutput, GameWindowError> {
    let (batch, [min_x, min_y, width, height]) = compose_batch(layout, sheets)?;
    render_batch_offscreen(
        gpu,
        pass,
        &batch,
        [width as u32, height as u32],
        [min_x, min_y],
        scale,
    )
}

pub fn render_batch_pixels(
    gpu: &GpuContext,
    pass: &mut SpritePass,
    batch: &Batch,
    logical_size: [u32; 2],
    scale: f32,
) -> Result<(Vec<u8>, [u32; 2]), GameWindowError> {
    let scale = normalize_scale(scale);
    let pixel_size = surface_pixels(logical_size, scale)?;
    pass.set_layer(true);
    pass.upload(
        &gpu.device,
        &gpu.queue,
        &gpu.arena,
        batch,
        pixel_size,
        scale,
    );
    refused_draws(pass)?;
    let target = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("game window offscreen"),
        size: wgpu::Extent3d {
            width: pixel_size[0],
            height: pixel_size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: pass.format(),
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("game window render"),
        });
    pass.draw_layer(&mut encoder, &view, pixel_size)
        .map_err(|error| GameWindowError::failed(format!("Could not render game window layer: {error}")))?;
    let mut submissions = pass.bake_buffers();
    submissions.push(encoder.finish());
    gpu.queue.submit(submissions);
    let rgba = read_texture(&gpu.device, &gpu.queue, &target, 4).map_err(|error| {
        GameWindowError::failed(format!("Could not read back rendered game window: {error}"))
    })?;
    Ok((rgba, pixel_size))
}

pub fn refused_draws(pass: &SpritePass) -> Result<(), GameWindowError> {
    if pass.native_refusals.is_empty() {
        return Ok(());
    }
    let reasons: Vec<String> = pass
        .native_refusals
        .iter()
        .map(|(reason, count)| format!("{reason} ({count}×)"))
        .collect();
    Err(GameWindowError::failed(format!(
        "Game window GPU render refused draws: {}",
        reasons.join("; ")
    )))
}

pub fn render_batch_offscreen(
    gpu: &GpuContext,
    pass: &mut SpritePass,
    batch: &Batch,
    logical_size: [u32; 2],
    origin: [i32; 2],
    scale: f32,
) -> Result<OffscreenOutput, GameWindowError> {
    let scale = normalize_scale(scale);
    if pass.format() != OUTPUT_FORMAT {
        return Err(GameWindowError::refused(BITMAP_FORMAT));
    }
    let (mut rgba, pixel_size) = render_batch_pixels(gpu, pass, batch, logical_size, scale)?;
    unpremultiply_rgba(&mut rgba);
    let (rgba, logical_size, pixel_size, origin) =
        trim_transparent_edges(rgba, pixel_size, origin, scale)?;
    let png = encode_png(pixel_size[0], pixel_size[1], &rgba)?;
    Ok(OffscreenOutput {
        rgba,
        png,
        logical_size,
        pixel_size,
        origin,
    })
}

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, GameWindowError> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        let mut writer = encoder.write_header().map_err(|error| {
            GameWindowError::failed(format!("Could not start game window PNG: {error}"))
        })?;
        writer.write_image_data(rgba).map_err(|error| {
            GameWindowError::failed(format!("Could not write game window PNG: {error}"))
        })?;
    }
    Ok(out)
}

pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3f) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3f) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

pub fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for piece in pieces(text) {
        if let Piece::Text(segment) = piece {
            out.push_str(segment);
        }
    }
    out.trim().to_owned()
}

struct RegistryIcons<'a> {
    resources: &'a dyn Resources,
}

impl TextIcons for RegistryIcons<'_> {
    fn icon(&self, name: &str) -> Option<(u32, i64)> {
        let (candidates, frame) = localisation::icon_lookup(name);
        let info = candidates
            .iter()
            .find_map(|candidate| self.resources.sprite_info(candidate))?;
        Some((info.frames.max(1) as u32, i64::from(frame.unwrap_or(0))))
    }
}

pub fn element_by_path<'a>(root: &'a Element, path: &str) -> Option<&'a Element> {
    if root.path == path {
        return Some(root);
    }
    for child in root.nested() {
        if let Some(found) = element_by_path(child, path) {
            return Some(found);
        }
    }
    None
}

fn element_always_transparent(element: &Element) -> bool {
    element
        .button()
        .is_some_and(|button| button.always_transparent)
        || element.icon().is_some_and(|icon| icon.always_transparent)
        || element
            .text_box()
            .is_some_and(|text| text.always_transparent)
}

fn region_alpha_mask(
    hit: &native_gui::HitGeometry,
    rect: [f32; 4],
) -> Option<Option<RegionAlphaMask>> {
    if hit.form != Hit::Alpha {
        return Some(None);
    }
    let width = rect[2].ceil().max(1.0) as u32;
    let height = rect[3].ceil().max(1.0) as u32;
    let total = (width as usize).checked_mul(height as usize)?;
    let mut bits = vec![0u8; total.div_ceil(8)];
    let mut any_opaque = false;
    let mut any_transparent = false;
    for py in 0..height {
        let y = rect[1] + py as f32 + 0.5;
        for px in 0..width {
            let x = rect[0] + px as f32 + 0.5;
            let opaque = hit.contains([x, y]);
            if opaque {
                any_opaque = true;
                let idx = (py * width + px) as usize;
                bits[idx >> 3] |= 1 << (idx & 7);
            } else {
                any_transparent = true;
            }
        }
    }
    if !any_opaque {
        return None;
    }
    if !any_transparent {
        return Some(None);
    }
    Some(Some(RegionAlphaMask {
        width,
        height,
        bits_base64: encode_base64(&bits),
    }))
}

pub struct RegionActions<'a> {
    pub close_paths: &'a [&'a str],
    pub tooltips: &'a BTreeMap<String, GameWindowTooltip>,
    pub views: &'a BTreeMap<String, String>,
    pub labels: &'a BTreeMap<String, String>,
}

fn button_label(element: &Element, localisation: &Localisation) -> Option<String> {
    let native::Fields::Button(button) = &element.fields else { return None };
    let key = std::str::from_utf8(content_reader_parser::parser::c_string(&button.text)).ok().filter(|key| !key.is_empty())?;
    let text = localisation.get(key).map_or_else(|| key.to_owned(), strip_markup);
    (!text.is_empty()).then_some(text)
}

pub fn regions_from_layout(
    roots: &[&Element],
    regions: &[Region],
    origin: [f32; 2],
    resources: &dyn Resources,
    localisation: &Localisation,
    actions: &RegionActions<'_>,
) -> Vec<GameWindowRegion> {
    let RegionActions { close_paths, tooltips: overrides, views, labels } = *actions;
    let icons = RegistryIcons { resources };
    let mut out = Vec::new();
    for region in regions {
        let [rx, ry, width, height] = region.rect;
        let x0 = rx - origin[0];
        let y0 = ry - origin[1];
        if width <= 0.0 || height <= 0.0 {
            continue;
        }
        let has_override = overrides.contains_key(&region.path);
        let element = roots
            .iter()
            .find_map(|root| element_by_path(root, &region.path));
        let through = region
            .hit
            .as_ref()
            .is_some_and(|geometry| geometry.form == Hit::Through)
            || element.is_some_and(element_always_transparent);
        if through && !has_override {
            continue;
        }
        let close = !through
            && close_paths.iter().any(|candidate| {
                region.path == *candidate
                    || region.path.ends_with(&format!(".{candidate}"))
                    || region.path.ends_with(&format!("/{candidate}"))
            });
        let alpha_mask = if !through
            && let Some(hit) = region.hit.as_ref()
        {
            match region_alpha_mask(hit, region.rect) {
                Some(mask) => mask,
                None => continue,
            }
        } else {
            None
        };
        let clip = region.clip.map(|[left, top, right, bottom]| {
            let cx = left as f32 - origin[0];
            let cy = top as f32 - origin[1];
            [
                cx,
                cy,
                (right as f32 - left as f32).max(0.0),
                (bottom as f32 - top as f32).max(0.0),
            ]
        });
        let tooltip = if let Some(custom) = overrides.get(&region.path) {
            Some(custom.clone())
        } else {
            element
                .and_then(|element| Authored::read(element, region.disabled))
                .and_then(|authored| {
                    let mut tip = Tooltip::default();
                    authored.fallback(localisation, &icons, &mut tip);
                    let missing: Vec<String> = tip.refused.keys().cloned().collect();
                    let [title, body] = [tip.title, tip.body].map(|text| text.trim_end_matches('\n').to_owned());
                    let said = |text: &str| !strip_markup(text).is_empty();
                    if !said(&title) && !said(&body) {
                        None
                    } else if !said(&title) {
                        Some(GameWindowTooltip {
                            title: body,
                            body: None,
                            detail: None,
                            missing,
                        })
                    } else {
                        Some(GameWindowTooltip {
                            title,
                            body: said(&body).then_some(body),
                            detail: None,
                            missing,
                        })
                    }
                })
        };
        let view = (!through && !close).then(|| views.get(&region.path).cloned()).flatten();
        let label = labels.get(&region.path).map(|label| strip_markup(label)).or_else(|| element.and_then(|element| button_label(element, localisation)));
        if close || tooltip.is_some() || view.is_some() {
            out.push(GameWindowRegion {
                label,
                path: region.path.clone(),
                rect: [x0, y0, width, height],
                clip,
                disabled: region.disabled,
                close,
                passthrough: through,
                view,
                preview: None,
                modified_views: Vec::new(),
                tooltip,
                alpha_mask,
                scroll: None,
            });
        }
    }
    out
}

pub fn layout_window(
    root: &Element,
    resources: &dyn Resources,
    viewport: [i32; 2],
    configure: impl FnOnce(&mut Instance),
) -> Result<Layout, GameWindowError> {
    let mut instance = Instance::construct(root, viewport, resources)
        .map_err(GameWindowError::failed)?;
    instance.set_size_cornered_buttons(true);
    instance
        .gui_show(root, root)
        .map_err(GameWindowError::failed)?;
    configure(&mut instance);
    instance
        .tick(root, resources, SETTLE_TICK)
        .map_err(GameWindowError::failed)?;
    instance
        .tick(root, resources, STEADY_TICK)
        .map_err(GameWindowError::failed)?;
    let layout = instance
        .layout_with_regions(root, resources, None, true)
        .map_err(|refusals| GameWindowError::failed(format_refusals(&refusals)))?
        .ok_or_else(|| {
            GameWindowError::refused(format!(
                "Game window '{}' did not produce a layout.",
                root.path
            ))
        })?;
    Ok(layout)
}

fn paint_ordered_regions(
    part_paths: &[&str],
    main: Vec<GameWindowRegion>,
    mut subs: Vec<(usize, Vec<GameWindowRegion>)>,
    covers: &[(usize, [f32; 4])],
) -> Vec<GameWindowRegion> {
    let mut last_part: HashMap<&str, usize> = HashMap::with_capacity(part_paths.len());
    for (index, path) in part_paths.iter().enumerate() {
        last_part.insert(path, index);
    }
    let mut floor = 0;
    let mut placed: Vec<(usize, usize, GameWindowRegion)> = Vec::with_capacity(main.len());
    for region in main {
        floor = last_part.get(region.path.as_str()).copied().unwrap_or(floor).max(floor);
        placed.push((floor, 1, region));
    }
    for (before, regions) in subs.drain(..) {
        let at = before.min(part_paths.len());
        placed.extend(regions.into_iter().map(|region| (at, 0, region)));
    }
    placed.sort_by_key(|(slot, rank, _)| (*slot, *rank));
    let covered = |slot: usize, [x, y, w, h]: [f32; 4]| {
        let centre = [x + w / 2.0, y + h / 2.0];
        covers.iter().any(|&(above, [cx, cy, cw, ch])| slot < above && centre[0] >= cx && centre[0] < cx + cw && centre[1] >= cy && centre[1] < cy + ch)
    };
    placed.into_iter().filter(|(slot, _, region)| !covered(*slot, region.rect)).map(|(_, _, region)| region).collect()
}

fn format_refusals(refusals: &[native_gui::Refusal]) -> String {
    refusals
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("; ")
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RenderFrameKey {
    window: WindowCacheKey,
    scale_bits: u32,
    fingerprint: [u8; 32],
}

pub struct Prepared<S> {
    pub assets: Assets,
    pub state: S,
    pub fingerprint: Option<[u8; 32]>,
}

impl<S> Prepared<S> {
    pub fn uncached(assets: Assets, state: S) -> Self {
        Self {
            assets,
            state,
            fingerprint: None,
        }
    }
}

fn frame_fingerprint(
    window: [u8; 32],
    read_hour: Option<i32>,
    art_from_current_install: bool,
    warnings: &[String],
    scroll: &BTreeMap<String, f32>,
) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(window);
    hash.update(read_hour.map_or([0; 5], |hour| {
        let [a, b, c, d] = hour.to_le_bytes();
        [1, a, b, c, d]
    }));
    hash.update([u8::from(art_from_current_install)]);
    for warning in warnings {
        hash.update((warning.len() as u64).to_le_bytes());
        hash.update(warning.as_bytes());
    }
    for (list, position) in scroll {
        hash.update((list.len() as u64).to_le_bytes());
        hash.update(list.as_bytes());
        hash.update(position.to_bits().to_le_bytes());
    }
    hash.finalize().into()
}

struct RenderFrameCache {
    budget: u64,
    held: u64,
    entries: HashMap<RenderFrameKey, GameWindowRender>,
    order: VecDeque<RenderFrameKey>,
}

fn render_bytes(render: &GameWindowRender) -> u64 {
    render.png_base64.len().max(1) as u64
}

impl RenderFrameCache {
    fn new(budget: u64) -> Self {
        Self {
            budget,
            held: 0,
            entries: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn touch(&mut self, key: &RenderFrameKey) {
        if let Some(pos) = self.order.iter().position(|existing| existing == key) {
            self.order.remove(pos);
        }
        self.order.push_back(key.clone());
    }

    fn get(&mut self, key: &RenderFrameKey) -> Option<GameWindowRender> {
        let value = self.entries.get(key)?.clone();
        self.touch(key);
        Some(value)
    }

    fn insert(&mut self, key: RenderFrameKey, value: GameWindowRender) {
        self.held += render_bytes(&value);
        if let Some(previous) = self.entries.insert(key.clone(), value) {
            self.held -= render_bytes(&previous);
        }
        self.touch(&key);
        while self.held > self.budget && self.order.len() > 1 {
            let Some(oldest) = self.order.pop_front() else {
                break;
            };
            self.forget(&oldest);
        }
    }

    fn forget(&mut self, key: &RenderFrameKey) {
        if let Some(removed) = self.entries.remove(key) {
            self.held -= render_bytes(&removed);
        }
    }

    fn remove(&mut self, key: &RenderFrameKey) {
        self.order.retain(|entry| entry != key);
        self.forget(key);
    }

    fn len(&self) -> usize {
        self.entries.len()
    }

    fn bytes(&self) -> u64 {
        self.held
    }

    fn evict_source(&mut self, source_id: &str) {
        let gone: Vec<RenderFrameKey> = self.order.iter().filter(|key| key.window.source_id == source_id).cloned().collect();
        for key in gone {
            self.remove(&key);
        }
    }

    fn clear(&mut self) {
        self.order.clear();
        self.entries.clear();
        self.held = 0;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DecodedFrameKey {
    source_id: String,
    revision: String,
    branch: u64,
    hour: i32,
    tables: Vec<TableId>,
}

struct DecodedFrames<T> {
    capacity: usize,
    entries: VecDeque<(DecodedFrameKey, Arc<T>)>,
}

impl<T> DecodedFrames<T> {
    fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::new(),
        }
    }

    fn get(&mut self, key: &DecodedFrameKey) -> Option<Arc<T>> {
        let at = self.entries.iter().position(|(held, _)| held == key)?;
        let entry = self.entries.remove(at)?;
        let frame = Arc::clone(&entry.1);
        self.entries.push_back(entry);
        Some(frame)
    }

    fn insert(&mut self, key: DecodedFrameKey, frame: Arc<T>) {
        self.entries.retain(|(held, _)| *held != key);
        self.entries.push_back((key, frame));
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    fn evict_source(&mut self, source_id: &str) {
        self.entries.retain(|(held, _)| held.source_id != source_id);
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

struct CacheState {
    interfaces: HashMap<InterfaceCacheKey, Arc<SharedInterface>>,
    windows: WindowCache<Arc<Mutex<CachedWindow>>>,
    art: HashMap<WindowCacheKey, usize>,
    renders: RenderFrameCache,
    frames: DecodedFrames<DecodedFrame>,
    source_generations: HashMap<String, u64>,
    global_generation: u64,
    cancels: HashMap<String, Arc<AtomicBool>>,
    early_cancels: VecDeque<String>,
}

impl Default for CacheState {
    fn default() -> Self {
        Self {
            interfaces: HashMap::new(),
            windows: WindowCache::new(WINDOW_BYTES),
            art: HashMap::new(),
            renders: RenderFrameCache::new(RENDER_BYTES),
            frames: DecodedFrames::new(MAX_DECODED_FRAMES),
            source_generations: HashMap::new(),
            global_generation: 0,
            cancels: HashMap::new(),
            early_cancels: VecDeque::new(),
        }
    }
}

pub struct CancelRegistration {
    service: Arc<Service>,
    request_id: String,
    token: Arc<AtomicBool>,
}

impl CancelRegistration {
    pub fn token(&self) -> &AtomicBool {
        &self.token
    }
}

impl Drop for CancelRegistration {
    fn drop(&mut self) {
        let mut cache = self
            .service
            .cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if cache.cancels.get(&self.request_id).is_some_and(|token| Arc::ptr_eq(token, &self.token)) {
            cache.cancels.remove(&self.request_id);
        }
    }
}

pub struct RenderParams<'a> {
    pub window_name: &'a str,
    pub scale: f32,
    pub read_hour: Option<i32>,
    pub art_from_current_install: bool,
    pub close_paths: &'a [&'a str],
    pub tooltip_overrides: &'a BTreeMap<String, GameWindowTooltip>,
    pub extra_warnings: Vec<String>,
    pub admitted_gen: Option<(u64, u64)>,
    pub scroll: &'a BTreeMap<String, f32>,
}

pub struct Composition {
    pub batch: Batch,
    pub logical_size: [u32; 2],
    pub extent_origin: [i32; 2],
    pub textures: IconTextures,
    pub lazy: Arc<LazyTextures>,
    pub effects: Vec<Arc<shader_pipeline::library::Effect>>,
    pub title: Option<String>,
    pub read_hour: Option<i32>,
    pub art_from_current_install: bool,
    pub art_label: Option<String>,
    pub regions: Vec<GameWindowRegion>,
    pub warnings: Vec<String>,
    pub text: Vec<GameWindowText>,
    pub placeholders: Vec<GameWindowPlaceholder>,
    pub withheld: Vec<(String, String)>,
    pub tooltip: Result<Arc<TooltipArt>, String>,
    pub tooltip_defines: Result<TooltipDefines, String>,
}

impl Composition {
    pub fn cpu_bytes(&self) -> u64 {
        let quads = self.batch.quads.len() * std::mem::size_of::<Quad>();
        let regions = self.regions.len() * std::mem::size_of::<GameWindowRegion>();
        let text: usize = self
            .text
            .iter()
            .map(|entry| {
                entry.path.len()
                    + entry.label.len()
                    + entry.value.as_ref().map_or(0, String::len)
                    + entry.missing.as_ref().map_or(0, String::len)
            })
            .sum();
        (quads + regions + text) as u64
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServiceCensus {
    pub windows: usize,
    pub window_bytes: u64,
    pub render_bytes: u64,
    pub art: Vec<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wanted {
    Bitmap,
    Panel,
}

pub enum Made {
    Bitmap(GameWindowRender),
    Panel(Box<Composition>),
}

impl Made {
    pub fn bitmap(self) -> Result<GameWindowRender, GameWindowError> {
        match self {
            Self::Bitmap(render) => Ok(render),
            Self::Panel(_) => Err(GameWindowError::failed(NOT_A_BITMAP)),
        }
    }

    pub fn panel(self) -> Result<Composition, GameWindowError> {
        match self {
            Self::Panel(composition) => Ok(*composition),
            Self::Bitmap(_) => Err(GameWindowError::failed(NOT_A_PANEL)),
        }
    }
}


enum Composed {
    Hit(GameWindowRender, RenderFrameKey),
    Drawn(GameWindowRender, Option<RenderFrameKey>),
    Panel(Composition),
}

pub const ART_FROM_CURRENT_INSTALL: &str = "Artwork from current installation";
const NO_DEVICE: &str = "The game window has no graphics device.";
const NOT_A_BITMAP: &str = "The game window was composed for the app's frame, not as a bitmap.";
const NOT_A_PANEL: &str = "The game window was drawn as a bitmap, not composed for the app's frame.";

pub fn over_budget(window_name: &str, bytes: u64, budget: u64) -> String {
    format!(
        "Game window '{window_name}' needs {bytes} bytes of art, more than the {budget} bytes game windows may hold."
    )
}

fn shift_region(region: &mut GameWindowRegion, by: [f32; 2]) {
    region.rect[0] -= by[0];
    region.rect[1] -= by[1];
    if let Some(clip) = &mut region.clip {
        clip[0] -= by[0];
        clip[1] -= by[1];
    }
}

struct WindowLoadRequest<'a> {
    key: &'a WindowCacheKey,
    layers: &'a ResolvedLayers,
    shared: &'a SharedInterface,
    window_name: &'a str,
    extra_assets: &'a Assets,
    expected_gen: (u64, u64),
}

#[derive(Default)]
pub struct Service {
    cache: Mutex<CacheState>,
    gpu: Mutex<Option<GpuContext>>,
}

impl Service {
    pub fn register_cancel(self: &Arc<Self>, request_id: String) -> CancelRegistration {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let cancelled = cache.early_cancels.iter().position(|id| id == &request_id)
            .and_then(|at| cache.early_cancels.remove(at)).is_some();
        let token = Arc::new(AtomicBool::new(cancelled));
        cache.cancels.insert(request_id.clone(), Arc::clone(&token));
        CancelRegistration {
            service: Arc::clone(self),
            request_id,
            token,
        }
    }

    pub fn cancel_request(&self, request_id: &str) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(token) = cache.cancels.get(request_id) {
            token.store(true, Ordering::SeqCst);
        } else if !cache.early_cancels.iter().any(|id| id == request_id) {
            cache.early_cancels.push_back(request_id.to_owned());
            if cache.early_cancels.len() > dashboard_core::transport::MAX_PENDING_REQUESTS * 4 {
                cache.early_cancels.pop_front();
            }
        }
    }

    pub fn forget_cancel(&self, request_id: &str) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        cache.early_cancels.retain(|id| id != request_id);
    }

    pub fn evict_source(&self, source_id: &str) {
        let (dropped_interfaces, dropped_windows) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            *cache
                .source_generations
                .entry(source_id.to_owned())
                .or_default() += 1;
            let keys: Vec<InterfaceCacheKey> = cache
                .interfaces
                .keys()
                .filter(|key| key.source_id == source_id)
                .cloned()
                .collect();
            let interfaces: Vec<Arc<SharedInterface>> = keys
                .into_iter()
                .filter_map(|key| cache.interfaces.remove(&key))
                .collect();
            let windows = cache.windows.evict_source(source_id);
            cache.art.retain(|key, _| key.source_id != source_id);
            cache.renders.evict_source(source_id);
            cache.frames.evict_source(source_id);
            (interfaces, windows)
        };
        drop(dropped_windows);
        drop(dropped_interfaces);
    }

    pub fn clear_cache(&self) {
        let (dropped_interfaces, dropped_windows) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.global_generation += 1;
            let interfaces: Vec<Arc<SharedInterface>> =
                cache.interfaces.drain().map(|(_, value)| value).collect();
            let windows = cache.windows.clear();
            cache.art.clear();
            cache.renders.clear();
            cache.frames.clear();
            (interfaces, windows)
        };
        drop(dropped_windows);
        drop(dropped_interfaces);
    }

    pub fn cache_len(&self) -> usize {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .windows
            .len()
    }

    pub fn capture_generation(&self, source_id: &str) -> (u64, u64) {
        self.generations(source_id)
    }

    pub fn admit<T, E>(
        &self,
        source_id: &str,
        acquire: impl FnOnce() -> Result<T, E>,
    ) -> Result<Option<(T, (u64, u64))>, E> {
        let generation = self.generations(source_id);
        let value = acquire()?;
        Ok(self
            .is_fresh(source_id, generation)
            .then_some((value, generation)))
    }

    pub fn cached_render_count(&self) -> usize {
        self.cache
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .renders
            .len()
    }

    fn cached_render(
        &self,
        key: &RenderFrameKey,
        expected_gen: (u64, u64),
    ) -> Option<GameWindowRender> {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let current = (
            cache
                .source_generations
                .get(&key.window.source_id)
                .copied()
                .unwrap_or(0),
            cache.global_generation,
        );
        if current != expected_gen {
            return None;
        }
        cache.renders.get(key)
    }

    fn finish_render(
        &self,
        source_id: &str,
        key: Option<&RenderFrameKey>,
        expected_gen: (u64, u64),
        layers: &ResolvedLayers,
        render: GameWindowRender,
        from_cache: bool,
    ) -> Result<GameWindowRender, GameWindowError> {
        let store = key.filter(|_| !from_cache).map(|key| (key.clone(), render.clone()));
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let current = (
            cache
                .source_generations
                .get(source_id)
                .copied()
                .unwrap_or(0),
            cache.global_generation,
        );
        if current == expected_gen {
            if layers.generation_is_current() {
                if let Some((key, frame)) = store {
                    cache.renders.insert(key, frame);
                }
                return Ok(render);
            }
            if from_cache && let Some(key) = key {
                cache.renders.remove(key);
            }
        }
        Err(GameWindowError::Cancelled)
    }

    pub fn frame_through(
        &self,
        frames: &Frames,
        request: &GameWindowRequest,
        admitted_gen: (u64, u64),
        branch: u64,
        tables: &[TableId],
    ) -> Result<Arc<DecodedFrame>, GameWindowError> {
        let key = DecodedFrameKey {
            source_id: request.source_id.clone(),
            revision: request.revision.clone(),
            branch,
            hour: request.hour,
            tables: tables.to_vec(),
        };
        if let Some(frame) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).frames.get(&key) {
            return Ok(frame);
        }
        let frame: Arc<DecodedFrame> = Arc::from(read_through(frames, branch, request.hour, tables)?);
        self.keep_frame(key, &frame, &request.source_id, admitted_gen);
        Ok(frame)
    }

    fn keep_frame(&self, key: DecodedFrameKey, frame: &Arc<DecodedFrame>, source_id: &str, admitted_gen: (u64, u64)) {
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        let current = (
            cache
                .source_generations
                .get(source_id)
                .copied()
                .unwrap_or(0),
            cache.global_generation,
        );
        if current == admitted_gen {
            cache.frames.insert(key, Arc::clone(frame));
        }
    }

    fn generations(&self, source_id: &str) -> (u64, u64) {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        (
            cache
                .source_generations
                .get(source_id)
                .copied()
                .unwrap_or(0),
            cache.global_generation,
        )
    }

    fn is_fresh(&self, source_id: &str, expected: (u64, u64)) -> bool {
        self.generations(source_id) == expected
    }

    fn with_gpu<T>(
        &self,
        work: impl FnOnce(&GpuContext) -> Result<T, GameWindowError>,
    ) -> Result<T, GameWindowError> {
        let mut guard = self.gpu.lock().unwrap_or_else(|e| e.into_inner());
        if guard.is_none() {
            *guard = Some(GpuContext::initialize()?);
        }
        match guard.as_ref() {
            Some(gpu) => work(gpu),
            None => Err(GameWindowError::failed(NO_DEVICE)),
        }
    }

    fn load_and_cache_window(
        &self,
        req: &WindowLoadRequest<'_>,
        cancel: &AtomicBool,
    ) -> Result<Arc<Mutex<CachedWindow>>, GameWindowError> {
        let decode = Decode {
            force_pow2_textures: req.key.force_pow2_textures,
        };
        let loaded = self.with_gpu(|gpu| {
            CachedWindow::load(
                gpu,
                req.layers,
                req.shared,
                req.window_name,
                req.extra_assets,
                decode,
            )
        })?;
        if cancel.load(Ordering::SeqCst) {
            return Err(GameWindowError::Cancelled);
        }
        let bytes = loaded.bytes();
        let art = loaded.textures.identity();
        let budget = self.window_budget();
        if bytes > budget {
            return Err(GameWindowError::refused(over_budget(req.window_name, bytes, budget)));
        }
        let wrapped = Arc::new(Mutex::new(loaded));
        let evicted = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let current_gen = (
                cache
                    .source_generations
                    .get(&req.key.source_id)
                    .copied()
                    .unwrap_or(0),
                cache.global_generation,
            );
            if current_gen == req.expected_gen {
                let windows = cache.windows.insert(req.key.clone(), Arc::clone(&wrapped), bytes);
                cache.art.insert(req.key.clone(), art);
                let state = &mut *cache;
                state.art.retain(|key, _| state.windows.entries.contains_key(key));
                let interfaces = state
                    .windows
                    .drop_unused_interfaces(&mut state.interfaces, &req.key.interface_key());
                (windows, interfaces)
            } else {
                return Err(GameWindowError::Cancelled);
            }
        };
        drop(evicted);
        Ok(wrapped)
    }

    fn window_budget(&self) -> u64 {
        self.cache.lock().unwrap_or_else(|e| e.into_inner()).windows.budget()
    }

    fn reweigh_window(&self, key: &WindowCacheKey, held: &Arc<Mutex<CachedWindow>>, (bytes, art): (u64, usize)) {
        let evicted = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let same = cache
                .windows
                .entries
                .get(key)
                .is_some_and(|(existing, _)| Arc::ptr_eq(existing, held));
            if same {
                let evicted = cache.windows.reweigh(key, bytes);
                cache.art.insert(key.clone(), art);
                let state = &mut *cache;
                state.art.retain(|key, _| state.windows.entries.contains_key(key));
                evicted
            } else {
                Vec::new()
            }
        };
        drop(evicted);
    }

    fn discard_poisoned_window(
        &self,
        key: &WindowCacheKey,
        poisoned: &Arc<Mutex<CachedWindow>>,
    ) {
        let removed = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let same = cache
                .windows
                .entries
                .get(key)
                .is_some_and(|(existing, _)| Arc::ptr_eq(existing, poisoned));
            if same { cache.windows.remove(key) } else { None }
        };
        drop(removed);
    }

    pub fn render_composed_from_layers<S>(
        &self,
        key: WindowCacheKey,
        layers: &ResolvedLayers,
        params: RenderParams<'_>,
        cancel: &AtomicBool,
        prepare_assets: impl FnOnce(&SharedInterface) -> Result<Prepared<S>, GameWindowError>,
        configure_main: impl FnOnce(
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &mut Instance,
            &mut BTreeMap<String, GameWindowTooltip>,
            &S,
        ),
        compose: impl FnOnce(
            &mut ComposedPlan,
            &Layout,
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &S,
        ) -> Result<(), GameWindowError>,
    ) -> Result<GameWindowRender, GameWindowError> {
        let source_id = key.source_id.clone();
        let (composed, expected_gen) =
            self.compose_inner(key, layers, params, cancel, Wanted::Bitmap, prepare_assets, configure_main, compose)?;
        match composed {
            Composed::Hit(render, frame_key) => {
                self.finish_render(&source_id, Some(&frame_key), expected_gen, layers, render, true)
            }
            Composed::Drawn(render, frame_key) => {
                self.finish_render(&source_id, frame_key.as_ref(), expected_gen, layers, render, false)
            }
            Composed::Panel(_) => Err(GameWindowError::failed(NOT_A_BITMAP)),
        }
    }

    #[expect(clippy::too_many_arguments, reason = "the bitmap and the in-frame compose's own inputs, and which of the two is wanted")]
    pub fn made_from_layers<S>(
        &self,
        wanted: Wanted,
        key: WindowCacheKey,
        layers: &ResolvedLayers,
        params: RenderParams<'_>,
        cancel: &AtomicBool,
        prepare_assets: impl FnOnce(&SharedInterface) -> Result<Prepared<S>, GameWindowError>,
        configure_main: impl FnOnce(
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &mut Instance,
            &mut BTreeMap<String, GameWindowTooltip>,
            &S,
        ),
        compose: impl FnOnce(
            &mut ComposedPlan,
            &Layout,
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &S,
        ) -> Result<(), GameWindowError>,
    ) -> Result<Made, GameWindowError> {
        match wanted {
            Wanted::Bitmap => self.render_composed_from_layers(key, layers, params, cancel, prepare_assets, configure_main, compose).map(Made::Bitmap),
            Wanted::Panel => self.compose_from_layers(key, layers, params, cancel, prepare_assets, configure_main, compose).map(|composition| Made::Panel(Box::new(composition))),
        }
    }

    pub fn compose_from_layers<S>(
        &self,
        key: WindowCacheKey,
        layers: &ResolvedLayers,
        params: RenderParams<'_>,
        cancel: &AtomicBool,
        prepare_assets: impl FnOnce(&SharedInterface) -> Result<Prepared<S>, GameWindowError>,
        configure_main: impl FnOnce(
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &mut Instance,
            &mut BTreeMap<String, GameWindowTooltip>,
            &S,
        ),
        compose: impl FnOnce(
            &mut ComposedPlan,
            &Layout,
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &S,
        ) -> Result<(), GameWindowError>,
    ) -> Result<Composition, GameWindowError> {
        let source_id = key.source_id.clone();
        let (composed, expected_gen) =
            self.compose_inner(key, layers, params, cancel, Wanted::Panel, prepare_assets, configure_main, compose)?;
        if !self.is_fresh(&source_id, expected_gen) || !layers.generation_is_current() {
            return Err(GameWindowError::Cancelled);
        }
        match composed {
            Composed::Panel(composition) => Ok(composition),
            Composed::Hit(..) | Composed::Drawn(..) => Err(GameWindowError::failed(NOT_A_PANEL)),
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one composition pipeline shared by the bitmap and the in-frame paths: its inputs, the three window hooks and which output is wanted"
    )]
    fn compose_inner<S>(
        &self,
        key: WindowCacheKey,
        layers: &ResolvedLayers,
        params: RenderParams<'_>,
        cancel: &AtomicBool,
        wanted: Wanted,
        prepare_assets: impl FnOnce(&SharedInterface) -> Result<Prepared<S>, GameWindowError>,
        configure_main: impl FnOnce(
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &mut Instance,
            &mut BTreeMap<String, GameWindowTooltip>,
            &S,
        ),
        compose: impl FnOnce(
            &mut ComposedPlan,
            &Layout,
            &Element,
            &native::Guis,
            &dyn Resources,
            &Localisation,
            &S,
        ) -> Result<(), GameWindowError>,
    ) -> Result<(Composed, (u64, u64)), GameWindowError> {
        if cancel.load(Ordering::SeqCst) {
            return Err(GameWindowError::Cancelled);
        }
        let RenderParams {
            window_name,
            scale,
            read_hour,
            art_from_current_install,
            close_paths,
            tooltip_overrides,
            extra_warnings,
            admitted_gen,
            scroll,
        } = params;
        let interface_key = key.interface_key();
        let (expected_gen, cached_interface, cached_window) = {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            let current_gen = (
                cache
                    .source_generations
                    .get(&key.source_id)
                    .copied()
                    .unwrap_or(0),
                cache.global_generation,
            );
            if let Some(expected) = admitted_gen
                && expected != current_gen
            {
                return Err(GameWindowError::Cancelled);
            }
            let iface = cache.interfaces.get(&interface_key).map(Arc::clone);
            let win = cache.windows.get_mut(&key).map(|entry| Arc::clone(entry));
            (admitted_gen.unwrap_or(current_gen), iface, win)
        };

        let shared = match cached_interface {
            Some(shared) => shared,
            None => {
                let requested = (!key.language.is_empty()).then_some(key.language.as_str());
                let loaded = Arc::new(SharedInterface::load(layers, DEFAULT_VIEWPORT, requested)?);
                if cancel.load(Ordering::SeqCst) {
                    return Err(GameWindowError::Cancelled);
                }
                let replaced = {
                    let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
                    let current_gen = (
                        cache
                            .source_generations
                            .get(&key.source_id)
                            .copied()
                            .unwrap_or(0),
                        cache.global_generation,
                    );
                    if current_gen != expected_gen {
                        return Err(GameWindowError::Cancelled);
                    }
                    cache
                        .interfaces
                        .insert(interface_key, Arc::clone(&loaded))
                };
                drop(replaced);
                loaded
            }
        };

        if shared.guis.template(window_name.as_bytes()).is_none() {
            return Err(GameWindowError::refused(missing_window_refusal(window_name)));
        }

        let Prepared {
            assets: extra_assets,
            state,
            fingerprint,
        } = prepare_assets(shared.as_ref())?;
        if cancel.load(Ordering::SeqCst) {
            return Err(GameWindowError::Cancelled);
        }
        let frame_key = fingerprint.filter(|_| wanted == Wanted::Bitmap).map(|window| RenderFrameKey {
            window: key.clone(),
            scale_bits: normalize_scale(scale).to_bits(),
            fingerprint: frame_fingerprint(
                window,
                read_hour,
                art_from_current_install,
                &extra_warnings,
                scroll,
            ),
        });
        if let Some(frame_key) = &frame_key
            && let Some(hit) = self.cached_render(frame_key, expected_gen)
        {
            return Ok((Composed::Hit(hit, frame_key.clone()), expected_gen));
        }

        let load_req = WindowLoadRequest {
            key: &key,
            layers,
            shared: &shared,
            window_name,
            extra_assets: &extra_assets,
            expected_gen,
        };
        let window_entry = match cached_window {
            Some(existing) => existing,
            None => self.load_and_cache_window(&load_req, cancel)?,
        };

        let scale = normalize_scale(scale);
        let physical_viewport = [
            (DEFAULT_VIEWPORT[0] as f32 * scale).round() as i32,
            (DEFAULT_VIEWPORT[1] as f32 * scale).round() as i32,
        ];

        let reloaded_entry: Arc<Mutex<CachedWindow>>;
        let mut cached = match window_entry.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                drop(poisoned);
                self.discard_poisoned_window(&key, &window_entry);
                reloaded_entry = self.load_and_cache_window(&load_req, cancel)?;
                reloaded_entry.lock().map_err(|_| {
                    GameWindowError::failed(
                        "Game window renderer state became poisoned after reload.",
                    )
                })?
            }
        };
        if !extra_assets.sprites.is_empty()
            || !extra_assets.fonts.is_empty()
            || !extra_assets.textures.is_empty()
        {
            let before = (cached.bytes(), cached.textures.identity());
            self.with_gpu(|gpu| cached.ensure_assets(gpu, layers, &extra_assets))?;
            let after = (cached.bytes(), cached.textures.identity());
            if after != before {
                self.reweigh_window(&key, &window_entry, after);
            }
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(GameWindowError::Cancelled);
        }
        let guis = Arc::clone(&cached.guis);
        let root = guis
            .template(window_name.as_bytes())
            .ok_or_else(|| GameWindowError::refused(missing_window_refusal(window_name)))?;
        let assets = cached.gui_assets(physical_viewport);
        let mut instance = Instance::construct(
            root,
            DEFAULT_VIEWPORT.map(|value| value as i32),
            &assets,
        )
        .map_err(GameWindowError::failed)?;
        instance.set_size_cornered_buttons(true);
        instance
            .gui_show(root, root)
            .map_err(GameWindowError::failed)?;
        let mut main_tooltips = tooltip_overrides.clone();
        configure_main(
            root,
            cached.guis.as_ref(),
            &assets,
            cached.localisation.as_ref(),
            &mut instance,
            &mut main_tooltips,
            &state,
        );
        instance
            .tick(root, &assets, SETTLE_TICK)
            .map_err(GameWindowError::failed)?;
        instance
            .tick(root, &assets, STEADY_TICK)
            .map_err(GameWindowError::failed)?;
        let mut layout = instance
            .layout_with_regions(root, &assets, None, true)
            .map_err(|refusals| GameWindowError::failed(format_refusals(&refusals)))?
            .ok_or_else(|| {
                GameWindowError::refused(format!(
                    "Game window '{window_name}' did not produce a layout."
                ))
            })?;
        let mut plan = ComposedPlan::scrolled(scroll.clone());
        compose(
            &mut plan,
            &layout,
            root,
            cached.guis.as_ref(),
            &assets,
            cached.localisation.as_ref(),
            &state,
        )?;
        let mut scrollbars = std::mem::take(&mut plan.scrollbars);
        plan.sub_windows.append(&mut scrollbars);
        let mut placeholders = plan.place_placeholders(&mut layout);
        if cancel.load(Ordering::SeqCst) {
            return Err(GameWindowError::Cancelled);
        }
        let (mut batch, [min_x, min_y, width, height]) = {
            let draw_assets = cached.gui_assets(physical_viewport);
            if plan.sub_windows.is_empty() {
                compose_batch(&layout, &draw_assets)?
            } else {
                compose_batch(&merge_composed_layout(&layout, &plan.sub_windows), &draw_assets)?
            }
        };
        let logical_size = [width as u32, height as u32];
        let extent_origin = [min_x as f32, min_y as f32];
        let assets = cached.gui_assets(physical_viewport);
        let main_regions = regions_from_layout(
            &[root],
            &layout.regions,
            extent_origin,
            &assets,
            cached.localisation.as_ref(),
            &RegionActions { close_paths, tooltips: &main_tooltips, views: &plan.view_links, labels: &plan.view_labels },
        );
        let sub_region_groups: Vec<(usize, Vec<GameWindowRegion>)> = plan
            .sub_windows
            .iter()
            .map(|sub| {
                let sub_roots: Vec<&Element> = cached
                    .guis
                    .template(sub.root_window.as_bytes())
                    .into_iter()
                    .collect();
                let sub_close: Vec<&str> =
                    sub.close_paths.iter().map(String::as_str).collect();
                let mut sub_regions = regions_from_layout(
                    &sub_roots,
                    &sub.regions,
                    extent_origin,
                    &assets,
                    cached.localisation.as_ref(),
                    &RegionActions { close_paths: &sub_close, tooltips: &sub.tooltip_overrides, views: &sub.views, labels: &sub.labels },
                );
                if !sub.path_prefix.is_empty() {
                    for region in &mut sub_regions {
                        region.path = format!("{}{}", sub.path_prefix, region.path);
                    }
                }
                (sub.before_part, sub_regions)
            })
            .collect();
        let part_paths: Vec<&str> = layout.parts.iter().map(|part| part.path.as_str()).collect();
        let covers: Vec<(usize, [f32; 4])> = plan.covers.iter().map(|&(above, [x, y, w, h])| (above, [x - extent_origin[0], y - extent_origin[1], w, h])).collect();
        let mut regions = paint_ordered_regions(&part_paths, main_regions, sub_region_groups, &covers);
        for region in &mut regions {
            region.preview = plan.previews.get(&region.path).cloned();
            if region.view.is_some() {
                region.modified_views = plan.modified_views.get(&region.path).cloned().unwrap_or_default();
            }
        }
        for mut region in std::mem::take(&mut plan.extra_regions) {
            shift_region(&mut region, extent_origin);
            regions.push(region);
        }
        let texts: Vec<&str> = regions
            .iter()
            .filter_map(|region| region.tooltip.as_ref())
            .flat_map(|tip| [Some(tip.title.as_str()), tip.body.as_deref(), tip.detail.as_deref()])
            .flatten()
            .collect();
        let before = (cached.bytes(), cached.textures.identity());
        if self.with_gpu(|gpu| cached.ensure_tooltip_icons(gpu, layers, &extra_assets, texts))? {
            let after = (cached.bytes(), cached.textures.identity());
            if after != before {
                self.reweigh_window(&key, &window_entry, after);
            }
            if after.1 != before.1 {
                let draw_assets = cached.gui_assets(physical_viewport);
                batch = if plan.sub_windows.is_empty() {
                    compose_batch(&layout, &draw_assets)?.0
                } else {
                    compose_batch(&merge_composed_layout(&layout, &plan.sub_windows), &draw_assets)?.0
                };
            }
        }
        plan.title = plan.title.take().map(|title| strip_markup(&title));
        let withheld = withheld(&regions, &plan.text, &plan.art, plan.title.as_deref().unwrap_or(window_name));
        for placeholder in &mut placeholders {
            placeholder.rect[0] -= extent_origin[0];
            placeholder.rect[1] -= extent_origin[1];
        }
        let mut warnings = extra_warnings;
        warnings.extend(cached.warnings.iter().cloned());
        warnings.extend(std::mem::take(&mut plan.warnings));
        for diagnostic in &layout.diagnostics {
            warnings.push(format!(
                "{window_name} ({}): {}",
                diagnostic.path, diagnostic.detail
            ));
        }
        for sub in &plan.sub_windows {
            for diagnostic in &sub.diagnostics {
                warnings.push(format!(
                    "{} ({}): {}",
                    sub.root_window, diagnostic.path, diagnostic.detail
                ));
            }
        }
        let art_label = plan.art_label.take().or_else(|| {
            art_from_current_install.then(|| ART_FROM_CURRENT_INSTALL.to_owned())
        });
        let composition = Composition {
            batch,
            logical_size,
            extent_origin: [min_x, min_y],
            textures: cached.textures.clone(),
            lazy: Arc::clone(&cached.lazy),
            effects: cached.gui.effects().into_iter().collect(),
            title: plan.title.take(),
            read_hour: plan.read_hour.or(read_hour),
            art_from_current_install,
            art_label,
            regions,
            warnings,
            text: std::mem::take(&mut plan.text),
            placeholders,
            withheld,
            tooltip: cached.tooltip.clone(),
            tooltip_defines: cached.tooltip_defines.clone(),
        };
        if cancel.load(Ordering::SeqCst) {
            return Err(GameWindowError::Cancelled);
        }
        let composed = match wanted {
            Wanted::Panel => Composed::Panel(composition),
            Wanted::Bitmap => {
                let output = self.with_gpu(|gpu| {
                    render_batch_offscreen(gpu, &mut cached.pass, &composition.batch, logical_size, [min_x, min_y], scale)
                })?;
                let trimmed = [output.origin[0] - extent_origin[0], output.origin[1] - extent_origin[1]];
                let Composition { mut regions, mut placeholders, title, read_hour, art_label, warnings, text, .. } = composition;
                for region in &mut regions {
                    shift_region(region, trimmed);
                }
                for placeholder in &mut placeholders {
                    placeholder.rect[0] -= trimmed[0];
                    placeholder.rect[1] -= trimmed[1];
                }
                if !self.is_fresh(&key.source_id, expected_gen) {
                    return Err(GameWindowError::Cancelled);
                }
                Composed::Drawn(
                    GameWindowRender {
                        title,
                        png_base64: encode_base64(&output.png),
                        logical_size: output.logical_size,
                        pixel_size: output.pixel_size,
                        scale,
                        read_hour,
                        art_from_current_install,
                        art_label,
                        regions,
                        warnings,
                        text,
                        placeholders,
                    },
                    frame_key,
                )
            }
        };
        Ok((composed, expected_gen))
    }

    pub fn in_frame(device: wgpu::Device, queue: wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        Self {
            cache: Mutex::new(CacheState::default()),
            gpu: Mutex::new(Some(GpuContext::in_frame(device, queue, format))),
        }
    }

    pub fn budgeted(self, window_bytes: u64) -> Self {
        {
            let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
            cache.windows = WindowCache::new(window_bytes);
        }
        self
    }

    pub fn census(&self) -> ServiceCensus {
        let cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        ServiceCensus {
            windows: cache.windows.len(),
            window_bytes: cache.windows.bytes(),
            render_bytes: cache.renders.bytes(),
            art: cache
                .windows
                .entries
                .keys()
                .filter_map(|key| cache.art.get(key).copied())
                .collect(),
        }
    }
}

fn withheld(regions: &[GameWindowRegion], text: &[GameWindowText], art: &BTreeSet<String>, window: &str) -> Vec<(String, String)> {
    let named = |title: &str| if title.is_empty() || title == BLANK_VALUE { window.to_owned() } else { title.to_owned() };
    let mut out: Vec<(String, String)> = regions
        .iter()
        .filter_map(|region| region.tooltip.as_ref())
        .flat_map(|tip| tip.missing.iter().map(|why| (named(&tip.title), why.clone())))
        .chain(text.iter().filter(|entry| !art.contains(&entry.path)).filter_map(|entry| Some((named(&entry.label), entry.missing.clone()?))))
        .collect();
    out.sort();
    out.dedup();
    out
}

pub fn load_native_guis_from_bytes(name: &str, bytes: &[u8]) -> io::Result<native::Guis> {
    Ok(native::Guis::new(vec![(
        name.to_owned(),
        native::read_at(bytes, DEFAULT_VIEWPORT.map(|value| value as i32)),
    )]))
}

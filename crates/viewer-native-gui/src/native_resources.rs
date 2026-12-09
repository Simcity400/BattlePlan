
use crate::native_windows::NativeWindows;
use std::sync::{Arc, OnceLock};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io,
};

use content_reader_layers::content::diagnostics::{self, Diagnostics};
use content_reader_layers::ResolvedLayers;
use content_reader_gui::gui::native::{fonts::{self, TextColors}, resources::{self, Lookup, NoTexture, Registry}, sprites::{Plain, SpriteFacts, SpriteKind as Declared}};
use content_reader_image::{dds, native::Decode};
use viewer_gpu::textures::GuiSource;

use super::{
    native_effects::Effect,
    native_gui::{
        AlphaMask, AnimationRecord, Assets, FALLBACK_SPRITE, Hit, RefusalKind, Sheets, SpriteInfo,
        SpriteKind, Texture, TextureFile, lossy,
    },
    native_text::{self, Page},
    sprites::{NO_TEXTURE, SpriteSheet},
};

pub const TEXT_EFFECT: &str = "gfx/FX/text.lua";

pub const CIRCULAR_EFFECT: &str = "gfx/FX/circularprogressbar.shader";

pub use content_reader_gui::gui::native::resources::SHIELD_OVERLAY_EFFECT;

pub const DEFAULT_SPRITE_EFFECT: &str = "gfx/FX/buttonstate.lua";

fn load_cached_gui_effect(
    layers: &Arc<ResolvedLayers>,
    globals: &[String],
    file: &[u8],
    masked: bool,
) -> (Result<Effect, String>, Diagnostics) {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("gui_effect/v1");
    hasher.update_bytes(file);
    hasher.update_u8(u8::from(masked));
    hasher.update_u64(globals.len() as u64);
    for g in globals {
        hasher.update_str(g);
    }
    let key = hasher.finish();
    match layers.retained_product("gui-compiled-effect-v1", 1, &key.0, |_| {
        let mut library = shader_pipeline::library::Library::new(Arc::clone(layers))
            .with_globals(globals.to_vec());
        let c_file = content_reader_parser::parser::c_string(file);
        let defines = if masked {
            vec!["MASKING".into()]
        } else {
            Vec::new()
        };
        Ok(diagnostics::observe(|| Effect::load(&mut library, c_file, &defines)))
    }) {
        Ok(arc) => (*arc).clone(),
        Err(error) => (Err(error.to_string()), Diagnostics::default()),
    }
}

#[derive(Clone)]
struct CachedTransientEntry {
    size: [u32; 2],
    meta: viewer_gpu::textures::GuiMeta,
    alpha: Option<AlphaMask>,
    uncovered: bool,
}

fn encode_transient_batch(
    entries: &[Option<CachedTransientEntry>],
    out: &mut content_reader_layers::disk_cache::BinWriter,
) {
    out.usize(entries.len());
    for entry in entries {
        match entry {
            Some(e) => {
                out.bool(true);
                out.u32(e.size[0]);
                out.u32(e.size[1]);
                super::text::encode_gui_meta(&e.meta, out);
                match &e.alpha {
                    Some(a) => {
                        out.bool(true);
                        out.i32(a.width);
                        out.bytes(&a.transparent);
                    }
                    None => out.bool(false),
                }
                out.bool(e.uncovered);
            }
            None => out.bool(false),
        }
    }
}

fn decode_transient_batch(
    input: &mut content_reader_layers::disk_cache::BinReader<'_>,
) -> Option<Vec<Option<CachedTransientEntry>>> {
    let len = input.usize()?;
    let mut entries = Vec::with_capacity(len);
    for _ in 0..len {
        if input.bool()? {
            let size = [input.u32()?, input.u32()?];
            let meta = super::text::decode_gui_meta(input)?;
            let alpha = if input.bool()? {
                let width = input.i32()?;
                let transparent = input.bytes()?.to_vec().into();
                Some(AlphaMask { width, transparent })
            } else {
                None
            };
            let uncovered = input.bool()?;
            entries.push(Some(CachedTransientEntry {
                size,
                meta,
                alpha,
                uncovered,
            }));
        } else {
            entries.push(None);
        }
    }
    Some(entries)
}

fn load_transient_textures_cached(
    layers: &ResolvedLayers,
    shared_layers: &Arc<ResolvedLayers>,
    recorded: Option<&Arc<ResolvedLayers>>,
    recorded_shared: Option<&Arc<ResolvedLayers>>,
    decode: Decode,
    textures_vec: &[((Stack, Vec<u8>), bool)],
) -> Vec<((Stack, Vec<u8>), PrefetchedTexture)> {
    let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
    hasher.update_str("gui_transient_batch/v1");
    hasher.update_fixed(&layers.context_digest());
    hasher.update_u8(u8::from(decode.force_pow2_textures));
    hasher.update_u8(u8::from(recorded.is_some()));
    hasher.update_u64(textures_vec.len() as u64);
    for ((s, name), need_alpha) in textures_vec {
        let tag = match s {
            Stack::Shown => 0u8,
            Stack::Retried => 1,
            Stack::Recorded => 2,
        };
        hasher.update_u8(tag);
        hasher.update_u8(u8::from(*need_alpha));
        hasher.update_bytes(name);
    }
    let key = hasher.finish();
    let cached = layers
        .peek_retained_product::<Vec<Option<CachedTransientEntry>>>(
            "gui-transient-batch-v1",
            1,
            &key.0,
        )
        .map(|arc| (*arc).clone())
        .or_else(|| {
            let dir = layers.cache_dir()?;
            let path = content_reader_layers::disk_cache::entry_path(
                &dir,
                "gui-prefetch-v1",
                key,
                "meta",
            );
            let entries = content_reader_layers::disk_cache::read_verified_with(
                &path,
                1,
                key,
                |payload| {
                    let mut reader = content_reader_layers::disk_cache::BinReader::new(payload);
                    let value = decode_transient_batch(&mut reader)?;
                    reader.is_empty().then_some(value)
                },
            )?;
            if entries.len() == textures_vec.len() {
                let _ = layers.retained_product("gui-transient-batch-v1", 1, &key.0, |_| {
                    Ok(entries.clone())
                });
                Some(entries)
            } else {
                None
            }
        });
    let decode_one = |s: Stack, name: &Vec<u8>, need_alpha: bool| {
        let rec = match s {
            Stack::Retried => recorded.cloned(),
            Stack::Shown | Stack::Recorded => None,
        };
        let (loaded, diagnostics) = diagnostics::capture(|| {
            resources::stack_texture_or_recorded_transient(
                layers,
                rec.as_deref(),
                name,
                decode,
            )
        });
        let mut cache_entry = None;
        let prefetched = loaded.map(|res| {
            res.map(|texture| {
                let uncovered = !layers.covered_path(name);
                let source_layers = match s {
                    Stack::Recorded => recorded_shared
                        .map(Arc::clone)
                        .unwrap_or_else(|| Arc::clone(shared_layers)),
                    Stack::Retried | Stack::Shown => Arc::clone(shared_layers),
                };
                let alpha = (need_alpha
                    && texture.image.format == dds::TextureFormat::Rgba8)
                    .then(|| AlphaMask {
                        width: texture.image.width as i32,
                        transparent: texture
                            .image
                            .base()
                            .data
                            .chunks_exact(4)
                            .map(|texel| u8::from(texel[3] == 0))
                            .collect(),
                    });
                let meta = viewer_gpu::textures::GuiMeta::of(&texture.image);
                if diagnostics.is_empty() {
                    cache_entry = Some(CachedTransientEntry {
                        size: [texture.width, texture.height],
                        meta,
                        alpha: alpha.clone(),
                        uncovered,
                    });
                }
                let source = GuiSource::deferred_stack_meta(
                    source_layers,
                    rec,
                    name.clone(),
                    decode,
                    meta,
                );
                PrefetchedImage::Transient {
                    size: [texture.width, texture.height],
                    source,
                    alpha,
                    uncovered,
                }
            })
        });
        (
            (s, name.clone()),
            PrefetchedTexture {
                loaded: prefetched,
                diagnostics,
            },
            cache_entry,
        )
    };
    if let Some(entries) = cached
        && entries.len() == textures_vec.len()
    {
        return textures_vec
            .iter()
            .zip(entries)
            .map(|(((s, name), need_alpha), entry)| {
                if let Some(entry) = entry {
                    let rec = match s {
                        Stack::Retried => recorded.cloned(),
                        Stack::Shown | Stack::Recorded => None,
                    };
                    let source_layers = match s {
                        Stack::Recorded => recorded_shared
                            .map(Arc::clone)
                            .unwrap_or_else(|| Arc::clone(shared_layers)),
                        Stack::Retried | Stack::Shown => Arc::clone(shared_layers),
                    };
                    let source = GuiSource::deferred_stack_meta(
                        source_layers,
                        rec,
                        name.clone(),
                        decode,
                        entry.meta,
                    );
                    (
                        (*s, name.clone()),
                        PrefetchedTexture {
                            loaded: Ok(Ok(PrefetchedImage::Transient {
                                size: entry.size,
                                source,
                                alpha: entry.alpha,
                                uncovered: entry.uncovered,
                            })),
                            diagnostics: Diagnostics::default(),
                        },
                    )
                } else {
                    let (key, tex, _) = decode_one(*s, name, *need_alpha);
                    (key, tex)
                }
            })
            .collect();
    }
    let decoded_all: Vec<((Stack, Vec<u8>), PrefetchedTexture, Option<CachedTransientEntry>)> =
        content_reader_layers::parallel::map(textures_vec, |((s, name), need_alpha)| {
            decode_one(*s, name, *need_alpha)
        });
    let mut cache_vec = Vec::with_capacity(decoded_all.len());
    let mut out = Vec::with_capacity(decoded_all.len());
    let mut any_cached = false;
    for (k, tex, entry) in decoded_all {
        if entry.is_some() {
            any_cached = true;
        }
        cache_vec.push(entry);
        out.push((k, tex));
    }
    if any_cached && !cache_vec.is_empty() {
        if let Some(dir) = layers.cache_dir() {
            let path = content_reader_layers::disk_cache::entry_path(
                &dir,
                "gui-prefetch-v1",
                key,
                "meta",
            );
            let mut writer = content_reader_layers::disk_cache::BinWriter::new();
            encode_transient_batch(&cache_vec, &mut writer);
            let frame = content_reader_layers::disk_cache::encode_frame(
                1,
                key,
                &writer.into_bytes(),
            );
            content_reader_layers::disk_cache::write_async(path, frame);
        }
        let _ = layers.retained_product("gui-transient-batch-v1", 1, &key.0, |_| Ok(cache_vec));
    }
    out
}

fn record_alpha_mask(
    alpha: &mut BTreeMap<usize, AlphaMask>,
    texture: usize,
    image: &dds::Texture,
) {
    if image.format == dds::TextureFormat::Rgba8 {
        alpha.insert(
            texture,
            AlphaMask {
                width: image.width as i32,
                transparent: image
                    .base()
                    .data
                    .chunks_exact(4)
                    .map(|texel| u8::from(texel[3] == 0))
                    .collect(),
            },
        );
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Loaded {
    texture: usize,
    size: [u32; 2],
    missing: Option<String>,
    refused: Option<(RefusalKind, String)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Stack {
    Retried,
    Shown,
    Recorded,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum FontKey {
    Registered(usize),
    Named(Vec<u8>),
}

#[derive(Default)]
struct FontNotes {
    refused: Vec<String>,
    missing: Vec<(String, String)>,
    uncovered: Vec<Vec<u8>>,
}

#[derive(Clone, Debug)]
struct Prepared {
    info: SpriteInfo,
    sheet: SpriteSheet,
    second: Option<SpriteSheet>,
    masking: Option<SpriteSheet>,
    animations: Vec<AnimationRecord>,
}

struct LazyPlain {
    prepared: OnceLock<Box<Prepared>>,
    diagnostics: Diagnostics,
}

enum PrefetchedImage {
    Transient {
        size: [u32; 2],
        source: GuiSource,
        alpha: Option<AlphaMask>,
        uncovered: bool,
    },
    Uploaded {
        size: [u32; 2],
        image: dds::Texture,
        uncovered: bool,
    },
}

struct PrefetchedTexture {
    loaded: io::Result<Result<PrefetchedImage, NoTexture>>,
    diagnostics: Diagnostics,
}

fn plain_info(
    plain: &Plain,
    main: &Loaded,
    masked: bool,
    animated: bool,
    kind: SpriteKind,
    effect: Result<Effect, String>,
    refusals: Vec<(RefusalKind, String)>,
) -> SpriteInfo {
    SpriteInfo {
        texture: main.size.map(|value| value as i32),
        frames: plain.frames,
        vertical: plain.frame_direction_y(),
        masked,
        animated,
        kind,
        anchor: plain.anchor,
        effect,
        hit: if plain.always_transparent || main.missing.is_some() {
            Hit::Through
        } else if plain.transparence_check {
            Hit::Alpha
        } else {
            Hit::Frame
        },
        missing: main.missing.clone(),
        refusals,
    }
}

mod window_art;
pub use window_art::SynchronousWindowArt;
pub(crate) use window_art::window_art_misses;
use window_art::WindowArt;
use crate::lazy_icons::LazyTextures;

pub struct GuiResources {
    window: Option<Arc<WindowArt>>,
    uploads: Option<Arc<LazyTextures>>,
    registry: Arc<Registry>,
    language: Vec<u8>,
    textures: BTreeMap<(Stack, Vec<u8>), Loaded>,
    texture_diagnostics: BTreeMap<(Stack, Vec<u8>), Diagnostics>,
    touched: Vec<(Stack, Vec<u8>)>,
    decode: Decode,
    sprites: HashMap<Vec<u8>, Prepared>,
    lazy_plain: HashMap<Vec<u8>, LazyPlain>,
    sprite_diagnostics: HashMap<Vec<u8>, Diagnostics>,
    alpha: BTreeMap<usize, AlphaMask>,
    fonts: BTreeMap<FontKey, native_text::Font>,
    font_diagnostics: BTreeMap<FontKey, Diagnostics>,
    font_names: BTreeMap<Vec<u8>, FontKey>,
    effects: [BTreeMap<Vec<u8>, (Result<Effect, String>, Diagnostics)>; 2],
    compiler: Option<shader_pipeline::library::Library>,
    globals: Vec<String>,
    uncovered: BTreeSet<Vec<u8>>,
    shared_layers: Option<Arc<ResolvedLayers>>,
    recorded: Option<Arc<ResolvedLayers>>,
    missing_fonts: BTreeMap<String, String>,
    recorded_registry: Option<Arc<Registry>>,
    prefetched: BTreeMap<(Stack, Vec<u8>), PrefetchedTexture>,
    prefetched_glyphs: BTreeMap<(Stack, Vec<Vec<u8>>), (fonts::GlyphSet, Vec<String>, Diagnostics)>,
}

pub struct Context<'a, R> {
    pub resources: &'a R,
    pub windows: &'a NativeWindows,
    pub viewport: [i32; 2],
    pub time: Option<f32>,
}

impl GuiResources {
    pub fn new(
        registry: impl Into<Arc<Registry>>,
        language: &[u8],
        map_size: [u32; 2],
        decode: Decode,
    ) -> Self {
        Self::unloaded(registry.into(), language, shader_pipeline::library::globals(map_size, decode), decode)
    }

    fn unloaded(registry: Arc<Registry>, language: &[u8], globals: Vec<String>, decode: Decode) -> Self {
        Self {
            window: None,
            uploads: None,
            registry,
            language: language.to_vec(),
            textures: BTreeMap::new(),
            texture_diagnostics: BTreeMap::new(),
            touched: Vec::new(),
            decode,
            sprites: HashMap::new(),
            lazy_plain: HashMap::new(),
            sprite_diagnostics: HashMap::new(),
            alpha: BTreeMap::new(),
            fonts: BTreeMap::new(),
            font_diagnostics: BTreeMap::new(),
            font_names: BTreeMap::new(),
            effects: std::array::from_fn(|_| BTreeMap::new()),
            compiler: None,
            globals,
            uncovered: BTreeSet::new(),
            shared_layers: None,
            recorded: None,
            missing_fonts: BTreeMap::new(),
            recorded_registry: None,
            prefetched: BTreeMap::new(),
            prefetched_glyphs: BTreeMap::new(),
        }
    }

    pub fn with_recorded_registry(mut self, recorded: impl Into<Arc<Registry>>) -> Self {
        self.recorded_registry = Some(recorded.into());
        self
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn defer_window_art(&mut self, layers: &ResolvedLayers, assets: &Assets, textures: &Arc<LazyTextures>) {
        let mut reader = Self::unloaded(Arc::clone(&self.registry), &self.language, self.globals.clone(), self.decode);
        reader.recorded_registry.clone_from(&self.recorded_registry);
        reader.effects.clone_from(&self.effects);
        reader.compiler = self.compiler.take();
        reader.uploads = Some(Arc::clone(textures));
        self.window = Some(WindowArt::new(reader, layers.clone(), assets, textures));
    }

    pub fn warm_window_art(&self, assets: &Assets) {
        if let Some(art) = &self.window {
            art.warm(assets);
        }
    }

    pub fn window_warnings(&self) -> Vec<String> {
        self.window.as_ref().map(|art| art.warnings()).unwrap_or_default()
    }

    pub fn loaded_font_warnings(&self, names: &BTreeSet<Vec<u8>>) -> Vec<String> {
        let mut warnings = Vec::new();
        for name in names {
            if let Some(font) = self.loaded_font(name) { font_warnings(name, Some(font), &mut warnings); }
        }
        warnings
    }

    pub fn window_art_misses(&self) -> u64 {
        self.window.as_ref().map_or(0, |_| window_art_misses())
    }

    pub fn loaded_sheet(&self, name: &[u8]) -> Option<&SpriteSheet> {
        self.prepared_local(name).map(|sprite| &sprite.sheet)
            .or_else(|| self.window.as_ref()?.sprite(name, false).map(|(sprite, _)| &sprite.sheet))
    }

    pub fn loaded_font(&self, name: &[u8]) -> Option<&native_text::Font> {
        self.font_names.get(name).and_then(|key| self.fonts.get(key))
            .or_else(|| self.window.as_ref()?.font(name, false))
    }

    pub fn loading_window_art(&self) -> bool {
        self.window.as_ref().is_some_and(|art| art.loading())
    }

    pub fn load_lazy_plains_prechecked(
        &mut self,
        layers: &ResolvedLayers,
        names: &[String],
        effects: &[Vec<u8>],
    ) -> Result<(), String> {
        let mut any_diagnostics = false;
        for effect_key in effects {
            if let Some((_, fallbacks)) = self.effects[0].get(effect_key.as_slice()) {
                if !fallbacks.is_empty() {
                    any_diagnostics = true;
                }
                fallbacks.credit();
            } else {
                let (_, diagnostics) = diagnostics::capture(|| {
                    let _ = self.effect_result(layers, effect_key, false);
                });
                if !diagnostics.is_empty() {
                    any_diagnostics = true;
                }
                diagnostics.credit();
            }
        }
        if any_diagnostics {
            for name in names {
                self.load_lazy_plain(layers, name.as_bytes())?;
            }
            return Ok(());
        }
        self.lazy_plain.reserve(names.len());
        for name in names {
            let key = name.as_bytes();
            self.sprites.remove(key);
            self.sprite_diagnostics.remove(key);
            self.lazy_plain.insert(
                key.to_vec(),
                LazyPlain {
                    prepared: OnceLock::new(),
                    diagnostics: Diagnostics::default(),
                },
            );
        }
        Ok(())
    }

    pub fn load_lazy_plain(&mut self, layers: &ResolvedLayers, name: &[u8]) -> Result<(), String> {
        let effect_key = {
            let Some(facts) = self.registry.sprite(name) else {
                return Err(format!("undeclared lazy sprite {}", lossy(name)));
            };
            let Declared::Plain(plain) = &facts.kind else {
                return Err(format!("lazy sprite {} is not plain", lossy(name)));
            };
            if !plain.masking_texture.is_empty()
                || (!plain.legacy_lazy_load && !plain.animations.is_empty())
                || !facts.refusals.is_empty()
            {
                return Err(format!(
                    "lazy sprite {} requires eager resources",
                    lossy(name)
                ));
            }
            if let Some((_, fallbacks)) = self.effects[0].get(plain.effect()) {
                fallbacks.credit();
                None
            } else {
                Some(plain.effect().to_vec())
            }
        };
        let diagnostics = if let Some(effect_key) = effect_key {
            let (_, diagnostics) = diagnostics::capture(|| {
                let _ = self.effect_result(layers, &effect_key, false);
            });
            diagnostics.credit();
            diagnostics
        } else {
            Diagnostics::default()
        };
        self.sprites.remove(name);
        self.sprite_diagnostics.remove(name);
        self.lazy_plain.insert(
            name.to_vec(),
            LazyPlain { prepared: OnceLock::new(), diagnostics },
        );
        Ok(())
    }

    pub fn has_lazy_plain(&self, name: &[u8]) -> bool {
        self.lazy_plain.contains_key(name)
    }

    pub fn lazy_plain(&self, name: &[u8]) -> Option<&Plain> {
        self.lazy_plain.get(name)?;
        self.registry.sprite(name)?.kind.plain()
    }

    fn prepared_plain(&self, name: &[u8]) -> Option<&Prepared> {
        let slot = &self.lazy_plain.get(name)?.prepared;
        if let Some(prepared) = slot.get() {
            return Some(prepared);
        }
        let plain = self.registry.sprite(name)?.kind.plain()?;
        let (effect, _) = self.effects[0].get(plain.effect())?;
        Some(slot.get_or_init(|| {
            let main = Loaded {
                texture: NO_TEXTURE,
                size: [0; 2],
                missing: None,
                refused: None,
            };
            Box::new(Prepared {
                info: plain_info(plain, &main, false, false, SpriteKind::Plain, effect.clone(), Vec::new()),
                sheet: SpriteSheet {
                    name: lossy(name),
                    texture: NO_TEXTURE,
                    frames: plain.frames.max(1) as u32,
                    size: [0; 2],
                },
                second: None,
                masking: None,
                animations: Vec::new(),
            })
        }))
    }

    pub fn effects(&self) -> Vec<Arc<shader_pipeline::library::Effect>> {
        let loaded = self
            .effects
            .iter()
            .flat_map(BTreeMap::values)
            .filter_map(|(effect, _)| effect.as_ref().ok()?.compiled.clone());
        let animated = self.sprites.values().filter_map(|prepared| {
            if prepared.animations.is_empty() {
                return None;
            }
            let effect = prepared.info.effect.as_ref().ok()?.compiled.as_ref()?;
            let mut defines: Vec<String> = effect
                .caller()
                .iter()
                .filter(|d| {
                    *d != "MASKING" && *d != "ANIMATED" && !d.starts_with("NUM_ANIMATIONS_")
                })
                .cloned()
                .collect();
            defines.extend([
                "ANIMATED".into(),
                format!("NUM_ANIMATIONS_{}", prepared.animations.len()),
            ]);
            Some(effect.variant(defines))
        });
        let mut effects: Vec<_> = loaded.chain(animated).collect();
        effects.sort_by_key(|effect| Arc::as_ptr(effect));
        effects.dedup_by_key(|effect| Arc::as_ptr(effect));
        effects
    }

    pub fn prefetch(&mut self, layers: &ResolvedLayers, assets: &Assets) {
        self.shared_layers = Some(Arc::new(layers.clone()));
        self.prefetch_batch(layers, assets);
        self.shared_layers = None;
    }

    fn prefetch_batch(&mut self, layers: &ResolvedLayers, assets: &Assets) {
        let stack = if self.recorded_registry.is_some() {
            Stack::Shown
        } else {
            Stack::Retried
        };
        let recorded = match stack {
            Stack::Retried => self.recorded_layers(layers),
            Stack::Shown | Stack::Recorded => None,
        };
        let mut effects_to_load: BTreeSet<(Vec<u8>, bool)> = BTreeSet::new();
        for effect in [TEXT_EFFECT, SHIELD_OVERLAY_EFFECT, DEFAULT_SPRITE_EFFECT] {
            let key = effect.as_bytes().to_vec();
            if !self.effects[0].contains_key(&key) {
                effects_to_load.insert((key, false));
            }
        }
        let mut textures_to_load: BTreeMap<(Stack, Vec<u8>), bool> = BTreeMap::new();
        let mut note_tex = |s: Stack, path: &[u8], need_alpha: bool| {
            let key = (s, path.to_vec());
            if !self.textures.contains_key(&key) {
                let entry = textures_to_load.entry(key).or_insert(false);
                *entry |= need_alpha;
            }
        };
        for name in assets
            .sprites
            .iter()
            .map(Vec::as_slice)
            .chain([FALLBACK_SPRITE])
        {
            if self.sprites.contains_key(name) || self.has_lazy_plain(name) {
                continue;
            }
            let Lookup::Defined(facts) = self.registry.create(name) else {
                continue;
            };
            match &facts.kind {
                Declared::Plain(plain)
                | Declared::FrameAnimated { plain, .. }
                | Declared::Tile { plain, .. }
                | Declared::MaskedShield { plain, .. } => {
                    match &facts.kind {
                        Declared::MaskedShield { shield, .. } => {
                            note_tex(stack, &shield.texture1, plain.transparence_check);
                            note_tex(stack, &shield.texture2, false);
                            if !self.effects[0].contains_key(&shield.effect_file) {
                                effects_to_load.insert((shield.effect_file.clone(), false));
                            }
                        }
                        _ => {
                            note_tex(stack, &plain.texture, plain.transparence_check);
                            let eff = plain.effect();
                            let masked = !plain.masking_texture.is_empty();
                            if !self.effects[usize::from(masked)].contains_key(eff) {
                                effects_to_load.insert((eff.to_vec(), masked));
                            }
                            if !plain.legacy_lazy_load && !plain.animations.is_empty() {
                                if !self.effects[0].contains_key(eff) {
                                    effects_to_load.insert((eff.to_vec(), false));
                                }
                                for record in &plain.animations {
                                    note_tex(stack, &record.mask_file, false);
                                    note_tex(stack, &record.texture_file, false);
                                }
                            }
                        }
                    }
                    if !plain.masking_texture.is_empty() {
                        note_tex(stack, &plain.masking_texture, false);
                    }
                }
                Declared::CorneredTile(tile) => {
                    note_tex(stack, &tile.texture, false);
                    let eff = tile.effect();
                    if !self.effects[0].contains_key(eff) {
                        effects_to_load.insert((eff.to_vec(), false));
                    }
                }
                Declared::Progress(progress) => {
                    note_tex(stack, &progress.texture1, false);
                    note_tex(stack, &progress.texture2, false);
                    if !self.effects[0].contains_key(&progress.effect_file) {
                        effects_to_load.insert((progress.effect_file.clone(), false));
                    }
                }
                Declared::Resizeable(resizeable) => {
                    note_tex(stack, &resizeable.texture, false);
                }
                Declared::CircularProgress(circular) => {
                    note_tex(stack, &circular.texture1, false);
                    note_tex(stack, &circular.texture2, false);
                    if !self.effects[0].contains_key(CIRCULAR_EFFECT.as_bytes()) {
                        effects_to_load.insert((CIRCULAR_EFFECT.as_bytes().to_vec(), false));
                    }
                }
                Declared::PieChart(_) => {
                    note_tex(stack, b"", false);
                }
                Declared::LineChart(line) => {
                    note_tex(stack, b"", false);
                    if !self.effects[0].contains_key(&line.effect_file) {
                        effects_to_load.insert((line.effect_file.clone(), false));
                    }
                }
                Declared::Text(text) => {
                    note_tex(stack, &text.texture, false);
                    let eff: &[u8] = if text.effect_file.is_empty() {
                        DEFAULT_SPRITE_EFFECT.as_bytes()
                    } else {
                        &text.effect_file
                    };
                    if !self.effects[0].contains_key(eff) {
                        effects_to_load.insert((eff.to_vec(), false));
                    }
                }
            }
        }
        for path in &assets.textures {
            note_tex(Stack::Retried, path, false);
        }
        let mut fonts_to_load: Vec<(Stack, fonts::FontFamily)> = Vec::new();
        let mut seen_font_files: BTreeSet<Vec<Vec<u8>>> = BTreeSet::new();
        for name in &assets.fonts {
            let Some(found) = self.registry.fonts.get_or_fallback(name) else {
                continue;
            };
            let index = self
                .registry
                .fonts
                .fonts()
                .iter()
                .position(|font| std::ptr::eq(font, found))
                .expect("a registered font");
            let key = if self.recorded_registry.is_some() {
                FontKey::Named(name.clone())
            } else {
                FontKey::Registered(index)
            };
            if self.fonts.contains_key(&key) {
                continue;
            }
            let family = found.family(&self.language).clone();
            if !self.prefetched_glyphs.contains_key(&(stack, family.files.clone()))
                && seen_font_files.insert(family.files.clone())
            {
                fonts_to_load.push((stack, family));
            }
        }
        if !fonts_to_load.is_empty() {
            let loaded_fonts = content_reader_layers::parallel::map(&fonts_to_load, |(s, family)| {
                let rec = match s {
                    Stack::Retried => recorded.as_deref(),
                    Stack::Shown | Stack::Recorded => None,
                };
                let result = super::text::load_cached_glyphs(layers, rec, family);
                ((*s, family.files.clone()), result)
            });
            for (key, (glyphs, unreadable, diagnostics)) in loaded_fonts {
                for page in &glyphs.pages {
                    note_tex(key.0, page, false);
                }
                self.prefetched_glyphs.insert(key, (glyphs, unreadable, diagnostics));
            }
        }
        if effects_to_load.is_empty() && textures_to_load.len() < 2 {
            return;
        }
        let effects_vec: Vec<(Vec<u8>, bool)> = effects_to_load.into_iter().collect();
        let textures_vec: Vec<((Stack, Vec<u8>), bool)> = textures_to_load.into_iter().collect();
        let transient = self.uploads.is_none();
        let decode = self.decode;
        let globals = &self.globals;
        let shared_layers = self
            .shared_layers
            .clone()
            .unwrap_or_else(|| Arc::new(layers.clone()));
        let recorded_shared = self.recorded.clone();
        let (loaded_effects, loaded_textures) = std::thread::scope(|scope| {
            let sl_eff = Arc::clone(&shared_layers);
            let h_eff = content_reader_layers::parallel::spawn(scope, move || {
                content_reader_layers::parallel::map(&effects_vec, |(file, masked)| {
                    let (effect, fallbacks) =
                        load_cached_gui_effect(&sl_eff, globals, file, *masked);
                    (file.clone(), *masked, effect, fallbacks)
                })
            });
            let loaded_textures = if transient {
                load_transient_textures_cached(
                    layers,
                    &shared_layers,
                    recorded.as_ref(),
                    recorded_shared.as_ref(),
                    decode,
                    &textures_vec,
                )
            } else {
                content_reader_layers::parallel::map(&textures_vec, |((s, name), _need_alpha)| {
                    let rec = match s {
                        Stack::Retried => recorded.clone(),
                        Stack::Shown | Stack::Recorded => None,
                    };
                    let (loaded, diagnostics) = diagnostics::capture(|| {
                        resources::stack_texture_or_recorded(
                            layers,
                            rec.as_deref(),
                            name,
                            decode,
                        )
                    });
                    let prefetched = loaded.map(|res| {
                        res.map(|texture| {
                            let uncovered = !layers.covered_path(name);
                            PrefetchedImage::Uploaded {
                                size: [texture.width, texture.height],
                                image: texture.image,
                                uncovered,
                            }
                        })
                    });
                    (
                        (*s, name.clone()),
                        PrefetchedTexture {
                            loaded: prefetched,
                            diagnostics,
                        },
                    )
                })
            };
            let loaded_effects = content_reader_layers::parallel::join(h_eff);
            (loaded_effects, loaded_textures)
        });
        for (file, masked, effect, fallbacks) in loaded_effects {
            self.effects[usize::from(masked)]
                .entry(file)
                .or_insert((effect, fallbacks));
        }
        for (key, value) in loaded_textures {
            self.prefetched.insert(key, value);
        }
    }

    pub fn load(
        &mut self,
        layers: &ResolvedLayers,
        assets: &Assets,
        images: &mut Vec<GuiSource>,
    ) -> io::Result<()> {
        self.shared_layers = Some(Arc::new(layers.clone()));
        let result = (|| {
            self.prefetch_batch(layers, assets);
            for effect in [TEXT_EFFECT, SHIELD_OVERLAY_EFFECT, DEFAULT_SPRITE_EFFECT] {
                let _ = self.effect_result(layers, effect.as_bytes(), false);
            }
            for name in assets
                .sprites
                .iter()
                .map(Vec::as_slice)
                .chain([FALLBACK_SPRITE])
            {
                if !self.sprites.contains_key(name) && !self.has_lazy_plain(name) {
                    self.prepare(layers, name, images)?;
                }
                self.credit_sprite(name);
            }
            for name in &assets.fonts {
                self.load_font(layers, name, images)?;
            }
            for path in &assets.textures {
                self.texture(Stack::Retried, layers, path, images)?;
            }
            Ok(())
        })();
        self.prefetched.clear();
        self.shared_layers = None;
        result
    }

    fn effect_result(
        &mut self,
        layers: &ResolvedLayers,
        file: &[u8],
        masked: bool,
    ) -> Result<Effect, String> {
        let globals = &self.globals;
        let shared = self.shared_layers.clone();
        let (effect, fallbacks) = self.effects[usize::from(masked)]
            .entry(file.to_vec())
            .or_insert_with(|| {
                let sl = shared.unwrap_or_else(|| Arc::new(layers.clone()));
                load_cached_gui_effect(&sl, globals, file, masked)
            });
        fallbacks.credit();
        effect.clone()
    }

    fn texture(
        &mut self,
        stack: Stack,
        layers: &ResolvedLayers,
        name: &[u8],
        images: &mut Vec<GuiSource>,
    ) -> io::Result<Loaded> {
        self.texture_with_alpha(stack, layers, name, images, false)
    }

    fn texture_with_alpha(
        &mut self,
        stack: Stack,
        layers: &ResolvedLayers,
        name: &[u8],
        images: &mut Vec<GuiSource>,
        need_alpha: bool,
    ) -> io::Result<Loaded> {
        let key = (stack, name.to_vec());
        self.touched.push(key.clone());
        if let Some(loaded) = self.textures.get(&key) {
            if let Some(diagnostics) = self.texture_diagnostics.get(&key) {
                diagnostics.credit();
            }
            if need_alpha
                && loaded.missing.is_none()
                && !self.alpha.contains_key(&loaded.texture)
            {
                let uploaded = self
                    .uploads
                    .as_ref()
                    .and_then(|uploads| uploads.image(loaded.texture));
                let decoded = if uploaded.is_none() {
                    images
                        .get(loaded.texture)
                        .map(GuiSource::decode)
                        .transpose()?
                } else {
                    None
                };
                if let Some(image) = uploaded.as_deref().or(decoded.as_ref()) {
                    record_alpha_mask(&mut self.alpha, loaded.texture, image);
                }
            }
            return Ok(loaded.clone());
        }
        if let Some(prefetched) = self.prefetched.remove(&key) {
            prefetched.diagnostics.credit();
            let loaded = match prefetched.loaded? {
                Ok(PrefetchedImage::Transient {
                    size,
                    source,
                    alpha,
                    uncovered,
                }) => {
                    if uncovered {
                        self.uncovered.insert(name.to_vec());
                    }
                    let id = images.len();
                    if need_alpha {
                        if let Some(mask) = alpha {
                            self.alpha.insert(id, mask);
                        } else if let Ok(image) = source.decode() {
                            record_alpha_mask(&mut self.alpha, id, &image);
                        }
                    }
                    images.push(source);
                    Loaded {
                        texture: id,
                        size,
                        missing: None,
                        refused: None,
                    }
                }
                Ok(PrefetchedImage::Uploaded {
                    size,
                    image,
                    uncovered,
                }) => {
                    if uncovered {
                        self.uncovered.insert(name.to_vec());
                    }
                    let uploads = self.uploads.as_ref().expect("uploaded prefetch has uploads");
                    let id = if need_alpha {
                        let id = uploads.insert(image);
                        if let Some(image) = uploads.image(id) {
                            record_alpha_mask(&mut self.alpha, id, &image);
                        }
                        id
                    } else {
                        uploads.insert(image)
                    };
                    Loaded {
                        texture: id,
                        size,
                        missing: None,
                        refused: None,
                    }
                }
                Err(why) => Loaded {
                    texture: NO_TEXTURE,
                    size: [0; 2],
                    missing: Some(why.to_string()),
                    refused: match &why {
                        _ if why.native_failure() => None,
                        NoTexture::Device { .. } | NoTexture::OverBudget { .. } => {
                            Some((RefusalKind::MissingInput, why.to_string()))
                        }
                        _ => Some((RefusalKind::UndefinedRead, why.to_string())),
                    },
                },
            };
            self.texture_diagnostics.insert(key.clone(), prefetched.diagnostics);
            self.textures.insert(key, loaded.clone());
            return Ok(loaded);
        }
        let recorded = match stack {
            Stack::Retried => self.recorded_layers(layers),
            Stack::Shown | Stack::Recorded => None,
        };
        let transient = self.uploads.is_none();
        let (loaded, diagnostics) = diagnostics::capture(|| {
            if transient {
                resources::stack_texture_or_recorded_transient(
                    layers,
                    recorded.as_deref(),
                    name,
                    self.decode,
                )
            } else {
                resources::stack_texture_or_recorded(layers, recorded.as_deref(), name, self.decode)
            }
        });
        diagnostics.credit();
        let loaded = match loaded? {
            Ok(texture) => {
                if !layers.covered_path(name) {
                    self.uncovered.insert(name.to_vec());
                }
                let id = if let Some(uploads) = &self.uploads {
                    if need_alpha {
                        let id = uploads.insert(texture.image);
                        if let Some(image) = uploads.image(id) {
                            record_alpha_mask(&mut self.alpha, id, &image);
                        }
                        id
                    } else {
                        uploads.insert(texture.image)
                    }
                } else {
                    let source_layers = match stack {
                        Stack::Recorded => self
                            .recorded
                            .as_ref()
                            .map(Arc::clone)
                            .unwrap_or_else(|| Arc::new(layers.clone())),
                        Stack::Retried | Stack::Shown => self
                            .shared_layers
                            .as_ref()
                            .map(Arc::clone)
                            .unwrap_or_else(|| Arc::new(layers.clone())),
                    };
                    let id = images.len();
                    if need_alpha {
                        record_alpha_mask(&mut self.alpha, id, &texture.image);
                    }
                    images.push(GuiSource::deferred_stack(
                        source_layers,
                        recorded,
                        name.to_vec(),
                        self.decode,
                        &texture.image,
                    ));
                    id
                };
                Loaded {
                    texture: id,
                    size: [texture.width, texture.height],
                    missing: None,
                    refused: None,
                }
            }
            Err(why) => Loaded {
                texture: NO_TEXTURE,
                size: [0; 2],
                missing: Some(why.to_string()),
                refused: match &why {
                    _ if why.native_failure() => None,
                    NoTexture::Device { .. } | NoTexture::OverBudget { .. } => {
                        Some((RefusalKind::MissingInput, why.to_string()))
                    }
                    _ => Some((RefusalKind::UndefinedRead, why.to_string())),
                },
            },
        };
        self.texture_diagnostics.insert(key.clone(), diagnostics);
        self.textures.insert(key, loaded.clone());
        Ok(loaded)
    }

    fn recorded_layers(&mut self, layers: &ResolvedLayers) -> Option<Arc<ResolvedLayers>> {
        if !layers.shows_visual_mods() {
            return None;
        }
        if self.recorded.is_none() {
            self.recorded = layers.without_overlays().map(Arc::new);
        }
        self.recorded.clone()
    }

    fn touched_failure(&self) -> Option<String> {
        self.touched.iter().find_map(|key| {
            let why = self.textures[key].missing.as_ref()?;
            (!key.1.is_empty()).then(|| format!("texture {} ({why})", lossy(&key.1)))
        })
    }

    pub fn uncovered_note(&self, owner: &str) -> Option<String> {
        let diagnostics = diagnostics::current();
        let paths: Vec<_> = if diagnostics::is_active() {
            diagnostics
                .uncovered_paths()
                .filter(|path| self.uncovered.contains(*path))
                .collect::<BTreeSet<_>>()
                .into_iter()
                .collect()
        } else {
            self.uncovered.iter().collect()
        };
        (!paths.is_empty()).then(|| {
            let paths: Vec<_> = paths.into_iter().map(|path| String::from_utf8_lossy(path)).collect();
            format!(
                "{owner}: {} font/texture file(s) are outside the content coverage policy and are not hash-verified: {}.",
                paths.len(),
                paths.join(", ")
            )
        })
    }

    fn touched_refusals(&mut self) -> Vec<(RefusalKind, String)> {
        let mut refusals = Vec::new();
        for texture in std::mem::take(&mut self.touched) {
            if let Some(refused) = self.textures[&texture].refused.clone()
                && !refusals.contains(&refused)
            {
                refusals.push(refused);
            }
        }
        refusals
    }

    fn prepare(
        &mut self,
        layers: &ResolvedLayers,
        name: &[u8],
        images: &mut Vec<GuiSource>,
    ) -> io::Result<()> {
        let (result, diagnostics) =
            diagnostics::capture(|| self.prepare_inner(layers, name, images));
        diagnostics.credit();
        if result.is_ok() {
            self.sprite_diagnostics.insert(name.to_vec(), diagnostics);
        }
        result
    }

    fn prepare_inner(
        &mut self,
        layers: &ResolvedLayers,
        name: &[u8],
        images: &mut Vec<GuiSource>,
    ) -> io::Result<()> {
        if self.recorded_registry.is_none() {
            if let Some((prepared, _)) = self.prepare_from(Stack::Retried, layers, name, images)? {
                self.sprites.insert(name.to_vec(), prepared);
            }
            return Ok(());
        }
        let (shown, noted) =
            diagnostics::capture(|| self.prepare_from(Stack::Shown, layers, name, images));
        let why = match &shown {
            Ok(Some((_, broken))) => broken.clone(),
            Ok(None) => None,
            Err(error) => Some(error.to_string()),
        };
        if let Some(why) = why
            && let Some(recorded) = self.recorded_layers(layers)
        {
            let (own, own_noted) = diagnostics::capture(|| {
                self.prepare_from(Stack::Recorded, &recorded, name, images)
            });
            if let Ok(Some((own, None))) = own {
                own_noted.credit();
                layers.note_overlay_refusal(format!("sprite {} ({why})", lossy(name)));
                self.sprites.insert(name.to_vec(), own);
                return Ok(());
            }
        }
        noted.credit();
        if let Some((prepared, _)) = shown? {
            self.sprites.insert(name.to_vec(), prepared);
        }
        Ok(())
    }

    fn prepare_from(
        &mut self,
        stack: Stack,
        layers: &ResolvedLayers,
        name: &[u8],
        images: &mut Vec<GuiSource>,
    ) -> io::Result<Option<(Prepared, Option<String>)>> {
        self.touched.clear();
        let registry: &Registry = match stack {
            Stack::Recorded => self
                .recorded_registry
                .as_deref()
                .expect("a recorded draw has the recording's registry"),
            Stack::Retried | Stack::Shown => &self.registry,
        };
        let facts: SpriteFacts = match registry.create(name) {
            Lookup::Defined(facts) => facts.clone(),
            Lookup::Fallback(_) | Lookup::Nothing => return Ok(None),
        };
        let refusals: Vec<(RefusalKind, String)> = facts
            .refusals
            .iter()
            .map(|refusal| (RefusalKind::Reader, refusal.to_string()))
            .collect();
        let label = lossy(name);
        let sheet = |loaded: &Loaded, frames: i32| SpriteSheet {
            name: label.clone(),
            texture: loaded.texture,
            frames: frames.max(1) as u32,
            size: loaded.size,
        };
        let extent = |loaded: &Loaded| loaded.size.map(|value| value as i32);
        let chart = |kind: SpriteKind| SpriteInfo {
            texture: [0; 2],
            frames: 1,
            vertical: false,
            masked: false,
            animated: false,
            kind,
            anchor: [0.0; 2],
            effect: Ok(Effect {
                compiled: None,
                file: String::new(),
                techniques: Vec::new(),
                samplers: [None; 6],
            }),
            hit: Hit::Frame,
            missing: None,
            refusals: refusals.clone(),
        };
        let prepared = match &facts.kind {
            Declared::Plain(plain)
            | Declared::FrameAnimated { plain, .. }
            | Declared::Tile { plain, .. }
            | Declared::MaskedShield { plain, .. } => {
                let (main, second) = match &facts.kind {
                    Declared::MaskedShield { shield, .. } => (
                        self.texture_with_alpha(
                            stack,
                            layers,
                            &shield.texture1,
                            images,
                            plain.transparence_check,
                        )?,
                        Some(self.texture(stack, layers, &shield.texture2, images)?),
                    ),
                    _ => (
                        self.texture_with_alpha(
                            stack,
                            layers,
                            &plain.texture,
                            images,
                            plain.transparence_check,
                        )?,
                        None,
                    ),
                };
                let masking = if plain.masking_texture.is_empty() {
                    None
                } else {
                    Some(self.texture(stack, layers, &plain.masking_texture, images)?)
                        .filter(|loaded| loaded.missing.is_none())
                };
                let masked = masking.is_some();
                let effect = match &facts.kind {
                    Declared::MaskedShield { shield, .. } => {
                        self.effect_result(layers, &shield.effect_file, false)
                    }
                    _ => self.effect_result(layers, plain.effect(), masked),
                };
                let animates = matches!(facts.kind, Declared::Plain(_) | Declared::Tile { .. })
                    && !plain.legacy_lazy_load
                    && !plain.animations.is_empty()
                    && self
                        .effect_result(layers, plain.effect(), false)
                        .is_ok_and(|effect| {
                            effect.compiled.as_ref().is_some_and(|asset| {
                                asset.source.technique("Up").is_some()
                                    && asset
                                        .source
                                        .common
                                        .samplers
                                        .iter()
                                        .chain(&asset.source.pixel.samplers)
                                        .any(|sampler| sampler.index >= 4)
                            })
                        });
                let mut animations = Vec::new();
                if animates {
                    for record in &plain.animations {
                        let mask = self.texture(stack, layers, &record.mask_file, images)?;
                        let texture = self.texture(stack, layers, &record.texture_file, images)?;
                        animations.push(AnimationRecord {
                            data: record.clone(),
                            mask: mask.texture,
                            texture: texture.texture,
                            texture_size: extent(&texture),
                        });
                    }
                }
                let kind = match &facts.kind {
                    Declared::FrameAnimated { animation, .. } => SpriteKind::FrameAnimated {
                        seconds_per_frame: animation.seconds_per_frame,
                        looping: animation.looping,
                        play_on_show: animation.play_on_show,
                        pause: animation.pause_on_loop,
                    },
                    Declared::Tile { size, .. } => SpriteKind::Tile { size: *size },
                    Declared::MaskedShield { shield, .. } => SpriteKind::MaskedShield {
                        mask: second.as_ref().map_or([0; 2], extent),
                        small: shield.small,
                    },
                    _ => SpriteKind::Plain,
                };
                Prepared {
                    info: plain_info(
                        plain,
                        &main,
                        masked,
                        animates,
                        kind,
                        effect,
                        refusals.clone(),
                    ),
                    sheet: sheet(&main, plain.frames),
                    second: second.as_ref().map(|loaded| sheet(loaded, 1)),
                    masking: masking.as_ref().map(|loaded| sheet(loaded, 1)),
                    animations,
                }
            }
            Declared::CorneredTile(tile) => {
                let main = self.texture(stack, layers, &tile.texture, images)?;
                let effect = self.effect_result(layers, tile.effect(), false);
                Prepared {
                    info: SpriteInfo {
                        texture: extent(&main),
                        frames: tile.frames as i32,
                        vertical: false,
                        masked: false,
                        animated: false,
                        kind: SpriteKind::CorneredTile {
                            size: tile.size,
                            border: tile.border,
                            tiling_center: tile.tiling_center,
                            looping: tile.looping,
                            rate: tile.animation_rate,
                        },
                        anchor: [0.0; 2],
                        effect,
                        hit: if tile.always_transparent {
                            Hit::Through
                        } else {
                            Hit::Frame
                        },
                        missing: None,
                        refusals: refusals.clone(),
                    },
                    sheet: sheet(&main, tile.frames as i32),
                    second: None,
                    masking: None,
                    animations: Vec::new(),
                }
            }
            Declared::Progress(progress) => {
                let one = self.texture(stack, layers, &progress.texture1, images)?;
                let two = self.texture(stack, layers, &progress.texture2, images)?;
                let effect = self.effect_result(layers, &progress.effect_file, false);
                Prepared {
                    info: SpriteInfo {
                        texture: extent(&one),
                        frames: 1,
                        vertical: false,
                        masked: false,
                        animated: false,
                        kind: SpriteKind::Progress {
                            size: progress.size,
                            steps: progress.steps,
                            colors: [progress.color, progress.color_two],
                            horizontal: progress.horizontal,
                            textured: !progress.texture1.is_empty()
                                && !progress.texture2.is_empty(),
                        },
                        anchor: [0.0; 2],
                        effect,
                        hit: if progress.always_transparent {
                            Hit::Through
                        } else {
                            Hit::Frame
                        },
                        missing: None,
                        refusals: refusals.clone(),
                    },
                    sheet: sheet(&one, 1),
                    second: Some(sheet(&two, 1)),
                    masking: None,
                    animations: Vec::new(),
                }
            }
            Declared::Resizeable(resizeable) => {
                let main = self.texture(stack, layers, &resizeable.texture, images)?;
                Prepared {
                    info: SpriteInfo {
                        texture: extent(&main),
                        frames: resizeable.frames as i32,
                        vertical: false,
                        masked: false,
                        animated: false,
                        kind: SpriteKind::Resizeable,
                        anchor: [0.0; 2],
                        effect: Ok(Effect {
                            file: String::new(),
                            techniques: Vec::new(),
                            samplers: [None; 6],
                            compiled: None,
                        }),
                        hit: Hit::Frame,
                        missing: main.missing.clone(),
                        refusals: refusals.clone(),
                    },
                    sheet: sheet(&main, resizeable.frames as i32),
                    second: None,
                    masking: None,
                    animations: Vec::new(),
                }
            }
            Declared::CircularProgress(circular) => {
                let one = self.texture(stack, layers, &circular.texture1, images)?;
                let two = self.texture(stack, layers, &circular.texture2, images)?;
                let effect = self.effect_result(layers, CIRCULAR_EFFECT.as_bytes(), false);
                Prepared {
                    info: SpriteInfo {
                        effect,
                        ..chart(SpriteKind::CircularProgress {
                            size: circular.size,
                            rotation: circular.rotation,
                            amount: circular.amount,
                        })
                    },
                    sheet: sheet(&one, 1),
                    second: Some(sheet(&two, 1)),
                    masking: None,
                    animations: Vec::new(),
                }
            }
            Declared::PieChart(pie) => Prepared {
                info: chart(SpriteKind::PieChart { size: pie.size }),
                sheet: sheet(&self.texture(stack, layers, b"", images)?, 1),
                second: None,
                masking: None,
                animations: Vec::new(),
            },
            Declared::LineChart(line) => Prepared {
                info: {
                    let mut info = chart(SpriteKind::LineChart { size: line.size });
                    info.effect = self.effect_result(layers, &line.effect_file, false);
                    info
                },
                sheet: sheet(&self.texture(stack, layers, b"", images)?, 1),
                second: None,
                masking: None,
                animations: Vec::new(),
            },
            Declared::Text(text) => {
                let main = self.texture(stack, layers, &text.texture, images)?;
                let file: &[u8] = if text.effect_file.is_empty() {
                    DEFAULT_SPRITE_EFFECT.as_bytes()
                } else {
                    &text.effect_file
                };
                let effect = self.effect_result(layers, file, false);
                Prepared {
                    info: SpriteInfo {
                        texture: extent(&main),
                        frames: text.frames as i32,
                        vertical: false,
                        masked: false,
                        animated: false,
                        kind: SpriteKind::Text {
                            textured: !text.texture.is_empty(),
                        },
                        anchor: [0.0; 2],
                        effect,
                        hit: Hit::Frame,
                        missing: main.missing.clone(),
                        refusals: refusals.clone(),
                    },
                    sheet: sheet(&main, text.frames as i32),
                    second: None,
                    masking: None,
                    animations: Vec::new(),
                }
            }
        };
        let mut prepared = prepared;
        let broken = self.touched_failure();
        for refused in self.touched_refusals() {
            if !prepared.info.refusals.contains(&refused) {
                prepared.info.refusals.push(refused);
            }
        }
        Ok(Some((prepared, broken)))
    }

    fn load_font(
        &mut self,
        layers: &ResolvedLayers,
        name: &[u8],
        images: &mut Vec<GuiSource>,
    ) -> io::Result<()> {
        let (result, diagnostics) =
            diagnostics::capture(|| self.load_font_inner(layers, name, images));
        diagnostics.credit();
        if result.is_ok()
            && let Some(key) = self.font_names.get(name)
        {
            self.font_diagnostics.insert(key.clone(), diagnostics);
        }
        result
    }

    fn load_font_inner(
        &mut self,
        layers: &ResolvedLayers,
        name: &[u8],
        images: &mut Vec<GuiSource>,
    ) -> io::Result<()> {
        let Some(found) = self.registry.fonts.get_or_fallback(name) else {
            return Ok(());
        };
        let index = self
            .registry
            .fonts
            .fonts()
            .iter()
            .position(|font| std::ptr::eq(font, found))
            .expect("a registered font");
        let key = if self.recorded_registry.is_some() {
            FontKey::Named(name.to_vec())
        } else {
            FontKey::Registered(index)
        };
        self.font_names.insert(name.to_vec(), key.clone());
        if self.fonts.contains_key(&key) {
            if let Some(diagnostics) = self.font_diagnostics.get(&key) {
                diagnostics.credit();
            }
            return Ok(());
        }
        let declared = (found.family(&self.language).clone(), found.facts.clone());
        if self.recorded_registry.is_none() {
            let (font, notes, _) = self.font_from(Stack::Retried, layers, declared, images)?;
            self.keep_font(layers, key, font, notes);
            return Ok(());
        }
        let (shown, noted) =
            diagnostics::capture(|| self.font_from(Stack::Shown, layers, declared, images));
        let why = match &shown {
            Ok((_, _, broken)) => broken.clone(),
            Err(error) => Some(error.to_string()),
        };
        if let Some(why) = why
            && let Some(own) = self
                .recorded_registry
                .as_ref()
                .and_then(|registry| registry.fonts.get(name))
                .map(|own| (own.family(&self.language).clone(), own.facts.clone()))
            && let Some(recorded) = self.recorded_layers(layers)
        {
            let (own, own_noted) =
                diagnostics::capture(|| self.font_from(Stack::Recorded, &recorded, own, images));
            if let Ok((own, own_notes, None)) = own {
                own_noted.credit();
                layers.note_overlay_refusal(format!("font {} ({why})", lossy(name)));
                self.keep_font(layers, key, own, own_notes);
                return Ok(());
            }
        }
        noted.credit();
        let (font, notes, _) = shown?;
        self.keep_font(layers, key, font, notes);
        Ok(())
    }

    fn keep_font(
        &mut self,
        layers: &ResolvedLayers,
        key: FontKey,
        font: native_text::Font,
        notes: FontNotes,
    ) {
        for refused in notes.refused {
            layers.note_refused(refused);
        }
        self.missing_fonts.extend(notes.missing);
        self.uncovered.extend(notes.uncovered);
        self.fonts.insert(key, font);
    }

    fn font_from(
        &mut self,
        stack: Stack,
        layers: &ResolvedLayers,
        (family, facts): (fonts::FontFamily, fonts::FontFacts),
        images: &mut Vec<GuiSource>,
    ) -> io::Result<(native_text::Font, FontNotes, Option<String>)> {
        let recorded = match stack {
            Stack::Retried => self.recorded_layers(layers),
            Stack::Shown | Stack::Recorded => None,
        };
        let (glyphs, unreadable) = if let Some((glyphs, unreadable, diagnostics)) =
            self.prefetched_glyphs.remove(&(stack, family.files.clone()))
        {
            diagnostics.credit();
            (glyphs, unreadable)
        } else {
            let unreadable = std::cell::RefCell::new(Vec::new());
            let glyphs = fonts::load_glyphs(&family, &|path| match layers.read_uncovered_path(path) {
                Ok(bytes) => Some(bytes),
                Err(error) => {
                    if let Some(bytes) = recorded
                        .as_ref()
                        .and_then(|recorded| recorded.read_uncovered_path(path).ok())
                    {
                        layers.note_overlay_refusal(format!("font file {} ({error})", lossy(path)));
                        return Some(bytes);
                    }
                    if error.kind() != io::ErrorKind::NotFound {
                        unreadable
                            .borrow_mut()
                            .push(format!("{}: {error}", lossy(path)));
                    }
                    None
                }
            });
            (glyphs, unreadable.into_inner())
        };
        let mut notes = FontNotes::default();
        let mut broken = glyphs
            .missing
            .first()
            .map(|file| format!("font file {file} (no stack gives it)"))
            .or_else(|| unreadable.first().map(|why| format!("font file {why}")));
        for file in &glyphs.missing {
            notes.refused.push(format!("font file {file}"));
            notes.missing.push((
                file.clone(),
                "no font file of that path reads; its glyphs draw nothing".into(),
            ));
        }
        notes.uncovered.extend(
            family
                .files
                .iter()
                .map(|file| [file.as_slice(), b".fnt"].concat())
                .filter(|file| {
                    !layers.covered_path(file)
                        && !glyphs
                            .missing
                            .contains(&String::from_utf8_lossy(file).into_owned())
                }),
        );
        let mut refusals: Vec<(RefusalKind, String)> = facts
            .refusals
            .iter()
            .map(|refusal| (RefusalKind::Reader, refusal.to_string()))
            .chain(
                unreadable
                    .into_iter()
                    .map(|why| (RefusalKind::MissingResource, why)),
            )
            .collect();
        let mut pages = Vec::with_capacity(glyphs.pages.len());
        self.touched.clear();
        for page in &glyphs.pages {
            let loaded = self.texture(stack, layers, page, images)?;
            if loaded.missing.is_some() {
                notes.refused.push(format!("font page {}", lossy(page)));
            }
            pages.push(loaded.missing.is_none().then_some(Page {
                texture: loaded.texture,
                size: loaded.size.map(|value| value as i32),
            }));
        }
        broken = broken.or_else(|| self.touched_failure());
        for refused in self.touched_refusals() {
            if !refusals.contains(&refused) {
                refusals.push(refused);
            }
        }
        Ok((
            native_text::Font {
                facts,
                glyphs,
                pages,
                refusals,
            },
            notes,
            broken,
        ))
    }

    pub fn sprite(&self, name: &[u8]) -> Option<SpriteInfo> {
        self.sprite_info(name).cloned()
    }

    fn credit_sprite(&self, name: &[u8]) {
        if let Some(diagnostics) = self.sprite_diagnostics.get(name) {
            diagnostics.credit();
        } else if let Some(lazy) = self.lazy_plain.get(name) {
            lazy.diagnostics.credit();
        }
    }

    fn prepared_local(&self, name: &[u8]) -> Option<&Prepared> {
        self.sprites.get(name).or_else(|| self.prepared_plain(name))
    }

    fn prepared(&self, name: &[u8]) -> Option<&Prepared> {
        self.credit_sprite(name);
        self.prepared_local(name).or_else(|| self.window.as_ref()?.sprite(name, true).map(|(sprite, _)| sprite))
    }

    pub fn sprite_info(&self, name: &[u8]) -> Option<&SpriteInfo> {
        self.prepared(name).map(|prepared| &prepared.info)
    }

    pub fn sprite_alpha(&self, name: &[u8]) -> Option<AlphaMask> {
        self.credit_sprite(name);
        if let Some(sprite) = self.sprites.get(name) {
            return self.alpha.get(&sprite.sheet.texture).cloned();
        }
        if self.has_lazy_plain(name) {
            return None;
        }
        self.window.as_ref()?.sprite(name, true)?.1.cloned()
    }

    pub fn sprite_animations(&self, name: &[u8]) -> Option<Vec<AnimationRecord>> {
        self.prepared(name)
            .map(|prepared| prepared.animations.clone())
    }

    pub fn texture_file(&self, path: &[u8]) -> Option<TextureFile> {
        let loaded = [Stack::Retried, Stack::Shown]
            .into_iter()
            .find_map(|stack| {
                let key = (stack, path.to_vec());
                if let Some(diagnostics) = self.texture_diagnostics.get(&key) {
                    diagnostics.credit();
                }
                self.textures.get(&key)
            });
        let Some(loaded) = loaded else {
            return self.window.as_ref()?.texture(path).cloned();
        };
        Some(match (&loaded.refused, &loaded.missing) {
            (Some((kind, why)), _) => TextureFile::Refused(*kind, why.clone()),
            (None, Some(why)) => TextureFile::Failed(why.clone()),
            (None, None) => TextureFile::Loaded(Texture {
                texture: loaded.texture,
                uv: [0.0, 0.0, 1.0, 1.0],
                size: loaded.size.map(|value| value as i32),
            }),
        })
    }

    pub fn font(&self, name: &[u8]) -> Option<&native_text::Font> {
        if let Some(key) = self.font_names.get(name)
            && let Some(diagnostics) = self.font_diagnostics.get(key)
        {
            diagnostics.credit();
        }
        self.font_names.get(name).and_then(|key| self.fonts.get(key))
            .or_else(|| self.window.as_ref()?.font(name, true))
    }

    pub fn text_colors(&self) -> &TextColors {
        &self.registry.text_colors
    }

    pub fn effect(&self, file: &str) -> Result<Effect, String> {
        self.effects[0]
            .get(file.as_bytes())
            .map(|(effect, diagnostics)| {
                diagnostics.credit();
                effect.clone()
            })
            .unwrap_or_else(|| Err(format!("effect {file} was not loaded")))
    }

    pub fn text_effect(&self) -> Result<Effect, String> {
        self.effect(TEXT_EFFECT)
    }

    pub fn missing_textures(&self) -> Vec<(String, String)> {
        self.textures
            .iter()
            .filter_map(|((_, name), loaded)| Some((lossy(name), loaded.missing.clone()?)))
            .chain(
                self.missing_fonts
                    .iter()
                    .map(|(file, why)| (file.clone(), why.clone())),
            )
            .collect()
    }
}

fn font_warnings(name: &[u8], font: Option<&native_text::Font>, warnings: &mut Vec<String>) {
    let name = lossy(name);
    let Some(font) = font else {
        warnings.push(format!("Map window art: font {name} is unavailable (1 missing_font)."));
        return;
    };
    for file in &font.glyphs.missing {
        warnings.push(format!("Map window art: font {name}: missing font file {file} (1 missing_font_file)."));
    }
    for (file, page) in font.glyphs.pages.iter().zip(&font.pages) {
        if page.is_none() {
            warnings.push(format!("Map window art: font {name}: page {} did not load (1 missing_font_page).", lossy(file)));
        }
    }
    if font.glyphs.glyphs.is_empty() {
        warnings.push(format!("Map window art: font {name} loads no characters (1 empty_font)."));
    }
    if font.glyphs.line_height.is_none() || font.glyphs.base.is_none() {
        warnings.push(format!("Map window art: font {name} has no first-file lineHeight or base (1 missing_font_metrics)."));
    }
    warnings.extend(font.refusals.iter().map(|(kind, why)| format!("Map window art: font {name}: {why} (1 {}).", kind.name())));
}

impl Sheets for GuiResources {
    fn sheet(&self, sprite: &[u8]) -> Option<&SpriteSheet> {
        self.prepared(sprite).map(|prepared| &prepared.sheet)
    }

    fn progress(&self, sprite: &[u8]) -> Option<[&SpriteSheet; 2]> {
        let prepared = self.prepared(sprite)?;
        Some([&prepared.sheet, prepared.second.as_ref()?])
    }

    fn masking(&self, sprite: &[u8]) -> Option<&SpriteSheet> {
        self.prepared(sprite)?.masking.as_ref()
    }

    fn mask(&self, sprite: &[u8]) -> Option<&SpriteSheet> {
        self.prepared(sprite)?.second.as_ref()
    }
}

#[cfg(test)]
mod tests;

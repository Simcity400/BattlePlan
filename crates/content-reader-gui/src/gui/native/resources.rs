use std::{collections::BTreeMap, io, sync::{Arc, OnceLock}};

use super::{
    bytes_serde,
    fonts::{FontEvent, Fonts, TextColors},
    sprites::{self, ObjectFacts, Plain, SpriteFacts, SpriteFile, Sprites},
};
use content_reader_image::native;
use content_reader_layers::{ResolvedLayers, content::ArtFileRead};
use content_reader_layers::textures::{texture_within, texture_within_transient};
pub use content_reader_layers::textures::{NoTexture, Texture, texture, texture_transient};
use content_reader_parser::crt::truncate_f32;

pub const FALLBACK_SPRITE: &[u8] = b"GFX_default_fallback_texture";

pub const SHIELD_OVERLAY_EFFECT: &str = "gfx/FX/buttonstate.shader";

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lookup<'a> {
    Defined(&'a SpriteFacts),
    Fallback(&'a SpriteFacts),
    Nothing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpriteSummary<'a> {
    pub leader_portrait: bool,
    pub lazy_plain_base: bool,
    pub has_texture: bool,
    pub lazy_effect: Option<&'a [u8]>,
}

const FLAG_LEADER_PORTRAIT: u8 = 1 << 0;
const FLAG_LAZY_PLAIN_BASE: u8 = 1 << 1;
const FLAG_HAS_TEXTURE: u8 = 1 << 2;
const EFFECT_SHIFT: u8 = 3;
const EFFECT_OVERFLOW: u8 = 31;
const MAX_INDEXED_EFFECTS: usize = 30;
const KEPT_REGISTRY_VERSION: u32 = 4;

fn sprite_summary_of(facts: &SpriteFacts) -> SpriteSummary<'_> {
    match &facts.kind {
        sprites::SpriteKind::Plain(plain) => {
            let leader_portrait = plain.texture.starts_with(b"gfx/leaders/");
            let lazy_ok = facts.refusals.is_empty()
                && plain.masking_texture.is_empty()
                && (plain.legacy_lazy_load || plain.animations.is_empty());
            let lazy_effect = lazy_ok.then(|| plain.effect());
            let lazy_plain_base = lazy_ok
                && !plain.transparence_check
                && plain.frames >= 0
                && std::str::from_utf8(&plain.texture).is_ok();
            let has_texture = !plain.texture.is_empty();
            SpriteSummary {
                leader_portrait,
                lazy_plain_base,
                has_texture,
                lazy_effect,
            }
        }
        _ => SpriteSummary {
            leader_portrait: false,
            lazy_plain_base: false,
            has_texture: false,
            lazy_effect: None,
        },
    }
}

struct KeptRegistry {
    table: content_reader_layers::kept::CompressedIndexedTable,
    decoded: Arc<[OnceLock<Option<Box<(String, SpriteFacts)>>>]>,
    lazy_effects: Vec<Vec<u8>>,
    sprite_flags: Vec<u8>,
    objects: Vec<ObjectFacts>,
    file_refusals: Vec<String>,
    overlay_fallbacks: Vec<String>,
    refused: Arc<sprites::Refused>,
}

impl KeptRegistry {
    fn read(&self, index: usize) -> Option<(String, SpriteFacts)> {
        unpacked(&self.table, index)
    }
}

fn unpacked(table: &content_reader_layers::kept::CompressedIndexedTable, index: usize) -> Option<(String, SpriteFacts)> {
    rmp_serde::from_slice(table.value(index)?).ok()
}

#[derive(Clone)]
pub struct KeptSprites {
    table: content_reader_layers::kept::CompressedIndexedTable,
    refused: Arc<sprites::Refused>,
}

impl KeptSprites {
    pub fn count(&self) -> usize {
        self.table.len()
    }

    pub fn name(&self, index: usize) -> Option<&[u8]> {
        self.table.key(index)
    }

    pub fn find(&self, name: &[u8]) -> Option<usize> {
        self.table.find(name)
    }

    pub fn read(&self, index: usize) -> Option<(String, SpriteFacts)> {
        unpacked(&self.table, index)
    }

    pub fn refused(&self) -> &sprites::Refused {
        &self.refused
    }
}

impl std::fmt::Debug for KeptRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KeptRegistry")
            .field("sprites", &self.table.len())
            .finish_non_exhaustive()
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct KeptRegistryMeta {
    font_events: Vec<FontEvent>,
    text_colors: TextColors,
    cursor_offset: [i32; 2],
    selection_offset: [i32; 2],
    #[serde(with = "bytes_serde::vec")]
    lazy_effects: Vec<Vec<u8>>,
    #[serde(with = "bytes_serde")]
    sprite_flags: Vec<u8>,
    objects: Vec<ObjectFacts>,
    file_refusals: Vec<String>,
    overlay_fallbacks: Vec<String>,
    refused: sprites::Refused,
}

#[derive(Clone, Debug, Default)]
pub struct Registry {
    base: Option<Arc<Self>>,
    pub files: Vec<SpriteFile>,
    sprites: Arc<BTreeMap<Vec<u8>, (usize, usize)>>,
    kept: Option<Arc<KeptRegistry>>,
    pub fonts: Arc<Fonts>,
    pub text_colors: Arc<TextColors>,
    pub cursor_offset: [i32; 2],
    pub selection_offset: [i32; 2],
}

impl Registry {
    pub fn load_shared(layers: &ResolvedLayers) -> io::Result<Arc<Self>> {
        layers.product("interface registry", 1, &[], |layers| {
            Ok(Self::from_files(sprites::read_layers(layers)?))
        })
    }

    pub fn load(layers: &ResolvedLayers) -> io::Result<Self> {
        Self::load_shared(layers).map(|registry| registry.as_ref().clone())
    }

    pub fn load_layers_kept(layers: &ResolvedLayers) -> io::Result<Arc<Self>> {
        layers.product("interface registry kept", KEPT_REGISTRY_VERSION, &[], |layers| {
            Self::load_kept_with(
                layers,
                "gui_registry_layers_kept/v3",
                "registry_layers",
                sprites::read_layers,
            )
        })
    }

    pub fn load_object_layers_kept(layers: &ResolvedLayers) -> io::Result<Arc<Self>> {
        layers.product("object registry kept", KEPT_REGISTRY_VERSION, &[], |layers| {
            Self::load_kept_with(
                layers,
                "gui_registry_kept/v3",
                "registry",
                sprites::read_object_layers,
            )
        })
    }

    pub fn kept_sprites(&self) -> Option<KeptSprites> {
        self.kept.as_ref().map(|kept| KeptSprites { table: kept.table.clone(), refused: Arc::clone(&kept.refused) })
    }

    fn load_kept_with(
        layers: &ResolvedLayers,
        salt: &str,
        cache_name: &str,
        read_files: fn(&ResolvedLayers) -> io::Result<Vec<SpriteFile>>,
    ) -> io::Result<Self> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str(salt);
        hasher.update_fixed(&layers.context_digest());
        hasher.update_fixed(&layers.art_stack_key());
        hasher.update_bytes(&content_reader_script::availability());
        let key = hasher.finish();
        if let Some(registry) = layers.cached_entry("gui", cache_name, KEPT_REGISTRY_VERSION, key, |bytes, at| {
            Self::from_kept_bytes(&bytes[at..])
        }) {
            if let Some(kept) = &registry.kept {
                for refusal in &kept.overlay_fallbacks {
                    layers.note_overlay_refusal(refusal.clone());
                }
            }
            return Ok(registry);
        }
        content_reader_layers::stop::check()?;
        let (files, witnesses) = layers.witnessed(read_files);
        let files = files?;
        content_reader_layers::stop::check()?;
        let registry = Self::from_files(files);
        content_reader_layers::stop::check()?;
        if let Some(payload) = registry.to_kept_bytes().map(Arc::new) {
            if !content_reader_layers::stop::requested()
                && let Some(path) = layers.cache_entry_path("gui", cache_name)
            {
                let to_write = Arc::clone(&payload);
                let _ = std::thread::Builder::new()
                    .name("gui registry cache encode".into())
                    .spawn(move || {
                        content_reader_layers::disk_cache::write_witnessed(
                            path,
                            KEPT_REGISTRY_VERSION,
                            key,
                            &witnesses,
                            &to_write,
                        );
                    });
            }
            if let Some(compact) = Self::from_kept_bytes(&payload) {
                return Ok(compact);
            }
        }
        Ok(registry)
    }

    fn to_kept_bytes(&self) -> Option<Vec<u8>> {
        let font_events: Vec<FontEvent> = self
            .files
            .iter()
            .flat_map(|(_, read)| read.fonts.iter().cloned())
            .collect();
        let mut lazy_effects: Vec<Vec<u8>> = Vec::new();
        let mut effect_ids: BTreeMap<Vec<u8>, u8> = BTreeMap::new();
        let mut sprite_flags = Vec::with_capacity(self.sprites.len());
        let mut encoded = Vec::with_capacity(self.sprites.len());
        for (name, &(file, index)) in self.sprites.iter() {
            let (path, read) = &self.files[file];
            let sprite = &read.sprites[index];
            let summary = sprite_summary_of(sprite);
            let mut flags = 0u8;
            if summary.leader_portrait {
                flags |= FLAG_LEADER_PORTRAIT;
            }
            if summary.lazy_plain_base {
                flags |= FLAG_LAZY_PLAIN_BASE;
            }
            if summary.has_texture {
                flags |= FLAG_HAS_TEXTURE;
            }
            if let Some(effect) = summary.lazy_effect {
                let code = if let Some(&existing) = effect_ids.get(effect) {
                    existing
                } else if lazy_effects.len() < MAX_INDEXED_EFFECTS {
                    let id = (lazy_effects.len() + 1) as u8;
                    lazy_effects.push(effect.to_vec());
                    effect_ids.insert(effect.to_vec(), id);
                    id
                } else {
                    EFFECT_OVERFLOW
                };
                flags |= code << EFFECT_SHIFT;
            }
            sprite_flags.push(flags);
            let entry = rmp_serde::to_vec(&(path.as_str(), sprite)).ok()?;
            encoded.push((name.as_slice(), entry));
        }
        let mut objects = Vec::new();
        let mut file_refusals = Vec::new();
        let mut overlay_fallbacks = Vec::new();
        for (_, read) in &self.files {
            for refusal in &read.refusals {
                file_refusals.push(refusal.to_string());
            }
            if let Some(fallback) = &read.overlay_fallback {
                overlay_fallbacks.push(fallback.clone());
            }
            objects.extend(read.objects.iter().cloned());
        }
        let meta = KeptRegistryMeta {
            font_events,
            text_colors: (*self.text_colors).clone(),
            cursor_offset: self.cursor_offset,
            selection_offset: self.selection_offset,
            lazy_effects,
            sprite_flags,
            objects,
            file_refusals,
            overlay_fallbacks,
            refused: sprites::Refused::of(&self.files),
        };
        let meta_bytes = rmp_serde::to_vec(&meta).ok()?;
        let mut out = Vec::with_capacity(meta_bytes.len() + encoded.len() * 128);
        content_reader_layers::kept::put_bytes(&mut out, &meta_bytes);
        let table = content_reader_layers::kept::CompressedIndexedTable::pack(encoded.into_iter()).ok()?;
        table.write(&mut out);
        Some(out)
    }

    fn from_kept_bytes(bytes: &[u8]) -> Option<Self> {
        let shared = Arc::new(bytes.to_vec());
        let mut input = content_reader_layers::kept::Input::new(&shared, 0);
        let meta_bytes = input.bytes().ok()?;
        let meta: KeptRegistryMeta = rmp_serde::from_slice(meta_bytes).ok()?;
        let (table, end) = content_reader_layers::kept::CompressedIndexedTable::read(&shared, input.at()).ok()?;
        if end != shared.len() || meta.sprite_flags.len() != table.len() {
            return None;
        }
        let fonts = Fonts::new(meta.font_events.iter().collect::<Vec<&FontEvent>>());
        let decoded: Arc<[OnceLock<Option<Box<(String, SpriteFacts)>>>]> =
            (0..table.len()).map(|_| OnceLock::new()).collect();
        Some(Self {
            base: None,
            files: Vec::new(),
            sprites: Arc::default(),
            kept: Some(Arc::new(KeptRegistry {
                table,
                decoded,
                lazy_effects: meta.lazy_effects,
                sprite_flags: meta.sprite_flags,
                objects: meta.objects,
                file_refusals: meta.file_refusals,
                overlay_fallbacks: meta.overlay_fallbacks,
                refused: Arc::new(meta.refused),
            })),
            fonts: Arc::new(fonts),
            text_colors: Arc::new(meta.text_colors),
            cursor_offset: meta.cursor_offset,
            selection_offset: meta.selection_offset,
        })
    }

    pub fn from_files(files: Vec<(String, impl Into<Arc<Sprites>>)>) -> Self {
        let files: Vec<SpriteFile> = files.into_iter().map(|(path, file)| (path, file.into())).collect();
        let mut sprites = BTreeMap::new();
        let mut text_colors = TextColors::new();
        let mut cursor_offset = [0; 2];
        let mut selection_offset = [0; 2];
        for (file, (_, read)) in files.iter().enumerate() {
            for (index, sprite) in read.sprites.iter().enumerate() {
                sprites.insert(sprite.name.clone(), (file, index));
            }
            if let Some(table) = &read.text_colors {
                text_colors.clone_from(table);
            }
            if let Some(offset) = read.cursor_offset {
                cursor_offset = offset;
            }
            if let Some(offset) = read.selection_offset {
                selection_offset = offset;
            }
        }
        let fonts = Fonts::new(
            files
                .iter()
                .flat_map(|(_, read)| read.fonts.iter())
                .collect::<Vec<&FontEvent>>(),
        );
        Self {
            base: None,
            files,
            sprites: Arc::new(sprites),
            kept: None,
            fonts: Arc::new(fonts),
            text_colors: Arc::new(text_colors),
            cursor_offset,
            selection_offset,
        }
    }

    pub fn with_sprites(base: Arc<Self>, file: String, sprites: Vec<SpriteFacts>) -> Self {
        let mut overlay = Self::from_files(vec![(file, Sprites { sprites, ..Sprites::default() })]);
        overlay.fonts = Arc::clone(&base.fonts);
        overlay.text_colors = Arc::clone(&base.text_colors);
        overlay.cursor_offset = base.cursor_offset;
        overlay.selection_offset = base.selection_offset;
        overlay.base = Some(base);
        overlay
    }

    pub fn visible_sprites(&self) -> BTreeMap<&[u8], &SpriteFacts> {
        let mut visible = self.base.as_deref().map_or_else(BTreeMap::new, Self::visible_sprites);
        if let Some(kept) = &self.kept {
            for index in 0..kept.table.len() {
                if let Some(key) = kept.table.key(index)
                    && let Some((_, sprite)) = self.kept_entry(kept, index)
                {
                    visible.insert(key, sprite);
                }
            }
        }
        visible.extend(self.sprites.iter().map(|(name, &(file, index))| {
            (name.as_slice(), &self.files[file].1.sprites[index])
        }));
        visible
    }

    fn kept_summary<'a>(&'a self, kept: &'a KeptRegistry, index: usize) -> SpriteSummary<'a> {
        let flags = kept.sprite_flags[index];
        let effect_code = flags >> EFFECT_SHIFT;
        let lazy_effect = match effect_code {
            0 => None,
            EFFECT_OVERFLOW => self
                .kept_entry(kept, index)
                .and_then(|(_, sprite)| sprite_summary_of(sprite).lazy_effect),
            code => kept.lazy_effects.get((code - 1) as usize).map(Vec::as_slice),
        };
        SpriteSummary {
            leader_portrait: flags & FLAG_LEADER_PORTRAIT != 0,
            lazy_plain_base: flags & FLAG_LAZY_PLAIN_BASE != 0,
            has_texture: flags & FLAG_HAS_TEXTURE != 0,
            lazy_effect,
        }
    }

    pub fn sprite_summary(&self, name: &[u8]) -> Option<SpriteSummary<'_>> {
        if let Some(&(file, index)) = self.sprites.get(name) {
            return Some(sprite_summary_of(&self.files[file].1.sprites[index]));
        }
        if let Some(kept) = &self.kept
            && let Some(index) = kept.table.find(name)
        {
            return Some(self.kept_summary(kept, index));
        }
        self.base.as_deref().and_then(|base| base.sprite_summary(name))
    }

    pub fn for_each_visible_sprite_summary<'a>(&'a self, mut visit: impl FnMut(&'a [u8], SpriteSummary<'a>)) {
        self.visit_visible_sprite_summaries(&mut visit);
    }

    fn visit_visible_sprite_summaries<'a>(&'a self, visit: &mut dyn FnMut(&'a [u8], SpriteSummary<'a>)) {
        if let Some(base) = &self.base {
            let shadowed_by_kept = |key: &[u8]| {
                self.kept.as_ref().is_some_and(|kept| kept.table.find(key).is_some())
            };
            base.visit_visible_sprite_summaries(&mut |key, summary| {
                if !self.sprites.contains_key(key) && !shadowed_by_kept(key) {
                    visit(key, summary);
                }
            });
        }
        if let Some(kept) = &self.kept {
            for index in 0..kept.table.len() {
                if let Some(key) = kept.table.key(index)
                    && !self.sprites.contains_key(key)
                {
                    visit(key, self.kept_summary(kept, index));
                }
            }
        }
        for (name, &(file, index)) in self.sprites.iter() {
            visit(name.as_slice(), sprite_summary_of(&self.files[file].1.sprites[index]));
        }
    }


    pub fn objects_and_refusals(&self) -> (Vec<&ObjectFacts>, Vec<String>) {
        if let Some(kept) = &self.kept {
            return (kept.objects.iter().collect(), kept.file_refusals.clone());
        }
        let refusals = self
            .files
            .iter()
            .flat_map(|(_, read)| &read.refusals)
            .map(ToString::to_string)
            .collect();
        let objects = self
            .files
            .iter()
            .flat_map(|(_, read)| &read.objects)
            .collect();
        (objects, refusals)
    }

    fn kept_entry<'a>(&self, kept: &'a KeptRegistry, index: usize) -> Option<&'a (String, SpriteFacts)> {
        kept.decoded[index]
            .get_or_init(|| kept.read(index).map(Box::new))
            .as_deref()
    }

    pub fn sprite_file(&self, name: &[u8]) -> Option<&str> {
        let key = content_reader_parser::parser::c_string(name);
        if let Some((file, _)) = self.sprites.get(key) {
            return Some(self.files[*file].0.as_str());
        }
        if let Some(kept) = &self.kept
            && let Some(index) = kept.table.find(key)
            && let Some((path, _)) = self.kept_entry(kept, index)
        {
            return Some(path.as_str());
        }
        self.base.as_ref()?.sprite_file(name)
    }

    pub fn sprite(&self, name: &[u8]) -> Option<&SpriteFacts> {
        let key = content_reader_parser::parser::c_string(name);
        if let Some(&(file, index)) = self.sprites.get(key) {
            return Some(&self.files[file].1.sprites[index]);
        }
        if let Some(kept) = &self.kept
            && let Some(index) = kept.table.find(key)
            && let Some((_, sprite)) = self.kept_entry(kept, index)
        {
            return Some(sprite);
        }
        self.base.as_ref()?.sprite(name)
    }

    pub fn create(&self, name: &[u8]) -> Lookup<'_> {
        match (self.sprite(name), self.sprite(FALLBACK_SPRITE)) {
            (Some(sprite), _) => Lookup::Defined(sprite),
            (None, Some(fallback)) => Lookup::Fallback(fallback),
            (None, None) => Lookup::Nothing,
        }
    }

    pub fn refusals(&self) -> Vec<&super::Refusal> {
        let mut refusals = self.sprite_refusals();
        refusals.extend(
            self.fonts
                .fonts()
                .iter()
                .flat_map(|font| &font.facts.refusals),
        );
        refusals
    }

    fn sprite_refusals(&self) -> Vec<&super::Refusal> {
        let mut refusals = self.base.as_deref().map_or_else(Vec::new, Self::sprite_refusals);
        refusals.extend(sprites::refusals(&self.files));
        refusals
    }
}

pub fn stack_texture_or_recorded(
    layers: &ResolvedLayers,
    recorded: Option<&ResolvedLayers>,
    name: &[u8],
    decode: native::Decode,
) -> io::Result<Result<Texture, NoTexture>> {
    stack_texture_or_recorded_mode(layers, recorded, name, decode, false)
}

pub fn stack_texture_or_recorded_transient(
    layers: &ResolvedLayers,
    recorded: Option<&ResolvedLayers>,
    name: &[u8],
    decode: native::Decode,
) -> io::Result<Result<Texture, NoTexture>> {
    stack_texture_or_recorded_mode(layers, recorded, name, decode, true)
}

fn stack_texture_or_recorded_mode(
    layers: &ResolvedLayers,
    recorded: Option<&ResolvedLayers>,
    name: &[u8],
    decode: native::Decode,
    transient: bool,
) -> io::Result<Result<Texture, NoTexture>> {
    let shown = stack_texture_within_mode(layers, name, decode, None, transient);
    let why = match &shown {
        Ok(Ok(_)) => None,
        Ok(Err(why)) => Some(why.to_string()),
        Err(error) => Some(error.to_string()),
    };
    if let Some(why) = why
        && !content_reader_layers::content::is_strict()
        && let Some(recorded) = recorded
        && let Ok(Ok(texture)) = stack_texture_within_mode(recorded, name, decode, None, transient)
    {
        layers.note_overlay_refusal(format!("texture {} ({why})", String::from_utf8_lossy(name)));
        return Ok(Ok(texture));
    }
    shown
}

pub fn stack_texture(
    layers: &ResolvedLayers,
    name: &[u8],
    decode: native::Decode,
) -> io::Result<Result<Texture, NoTexture>> {
    stack_texture_within(layers, name, decode, None)
}

pub(crate) fn stack_texture_within(
    layers: &ResolvedLayers,
    name: &[u8],
    decode: native::Decode,
    max_texels: Option<u64>,
) -> io::Result<Result<Texture, NoTexture>> {
    stack_texture_within_mode(layers, name, decode, max_texels, false)
}

fn stack_texture_within_mode(
    layers: &ResolvedLayers,
    name: &[u8],
    decode: native::Decode,
    max_texels: Option<u64>,
    transient: bool,
) -> io::Result<Result<Texture, NoTexture>> {
    let read_error = std::cell::RefCell::new(None);
    let unmounted = std::cell::RefCell::new(None);
    let read = |path: &[u8]| {
        if read_error.borrow().is_some() || unmounted.borrow().is_some() {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        match layers.read_art_file(path) {
            Ok(ArtFileRead::Mounted { bytes, .. }) => Ok(bytes),
            Ok(ArtFileRead::Unmounted { layer, reason }) => {
                let layer = layers.layers[layer]
                    .display_name()
                    .map_or_else(|| layers.layers[layer].id.clone(), str::to_owned);
                *unmounted.borrow_mut() = Some(NoTexture::Undefined {
                    path: String::from_utf8_lossy(path).into_owned(),
                    reason: format!("the art of layer '{layer}' is not mounted ({reason})"),
                });
                Err(io::Error::from(io::ErrorKind::NotFound))
            }
            Ok(ArtFileRead::Missing) => Err(io::Error::from(io::ErrorKind::NotFound)),
            Err(error) => {
                *read_error.borrow_mut() = Some(error);
                Err(io::Error::from(io::ErrorKind::NotFound))
            }
        }
    };
    let found = if transient {
        texture_within_transient(name, &read, decode, max_texels)?
    } else {
        texture_within(name, &read, decode, max_texels)?
    };
    if let Some(error) = read_error.into_inner() {
        return Err(error);
    }
    if let Some(refusal) = unmounted.into_inner() {
        return Ok(Err(refusal));
    }
    Ok(
        found.and_then(|texture| {
            if texture.image.faces == 1 {
                return Ok(texture);
            }
            Err(NoTexture::Undefined {
                path: texture.path,
                reason:
                    "a cube-map DDS: texture creation makes it a cube texture, which a GUI draw \
                 samples through a two-dimensional binding"
                        .to_owned(),
            })
        }),
    )
}

pub fn frame_extent(plain: &Plain, texture: [u32; 2]) -> [i32; 2] {
    let grid = plain.grid();
    [0, 1].map(|axis| truncate_f32((1.0 / grid[axis] as f32) * texture[axis] as f32))
}

pub fn frame_geometry(plain: &Plain, texture: [u32; 2]) -> [f32; 2] {
    let grid = plain.grid();
    [
        (1.0 / grid[0] as f32) * texture[0] as f32,
        (1.0 / grid[1] as f32) * texture[1] as f32,
    ]
}

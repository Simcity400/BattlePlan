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
const KEPT_REGISTRY_VERSION: u32 = 3;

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

    pub fn load_object_layers_kept(layers: &ResolvedLayers) -> io::Result<Self> {
        Self::load_kept_with(
            layers,
            "gui_registry_kept/v3",
            "registry",
            sprites::read_object_layers,
        )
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

    pub fn visible_sprite_names_and_portraits(&self) -> BTreeMap<&[u8], bool> {
        let mut visible = BTreeMap::new();
        self.for_each_visible_sprite_summary(|key, summary| {
            visible.insert(key, summary.leader_portrait);
        });
        visible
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
            .get_or_init(|| {
                let slice = kept.table.value(index)?;
                rmp_serde::from_slice::<(String, SpriteFacts)>(slice)
                    .ok()
                    .map(Box::new)
            })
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

pub fn stack_texture_within(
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::native::sprites::{SpriteKind, read_sprites};

    fn registry(files: &[(&str, &[u8])]) -> Registry {
        Registry::from_files(
            files
                .iter()
                .map(|(path, bytes)| ((*path).to_owned(), read_sprites(bytes)))
                .collect(),
        )
    }

    #[test]
    fn lookups_distinguish_undefined_from_textureless() {
        content_reader_script::test_game::enter();
        let registry = registry(&[
            (
                "interface/a.gfx",
                b"spriteTypes = { spriteType = { name = \"GFX_a\" noOfFrames = 2 } \
                  spriteType = { name = \"GFX_default_fallback_texture\" textureFile = \"x.dds\" } }",
            ),
            (
                "interface/b.gfx",
                b"spriteTypes = { spriteType = { name = \"GFX_a\" noOfFrames = 0x3 } }",
            ),
        ]);
        let Lookup::Defined(a) = registry.create(b"GFX_a") else {
            panic!();
        };
        assert_eq!(a.kind.plain().unwrap().frames, 3);
        assert!(a.kind.plain().unwrap().texture.is_empty());
        assert!(matches!(registry.create(b"GFX_b"), Lookup::Fallback(_)));
        let missing = |_: &[u8]| Err(io::Error::from(io::ErrorKind::NotFound));
        let texture = |name: &[u8], read: &dyn Fn(&[u8]) -> io::Result<Vec<u8>>| {
            texture(name, read, native::Decode::default())
        };
        assert_eq!(texture(b"", &missing).unwrap(), Err(NoTexture::Empty));
        assert_eq!(
            texture(b"gfx//interface//x", &missing).unwrap(),
            Err(NoTexture::NoExtension(b"gfx//interface//x".to_vec()))
        );
        assert!(matches!(
            texture(b"gfx\\x.png", &missing).unwrap(),
            Err(NoTexture::Missing(tried)) if tried == ["gfx/x.dds", "gfx/x.tga", "gfx/x.png"]
        ));
        let png = content_reader_image::native::tests_support::png_rgba(1, 1, &[9, 8, 7, 255]);
        let read = |path: &[u8]| match path {
            b"gfx/\x80.dds" => Ok(png.clone()),
            _ => Err(io::Error::from(io::ErrorKind::NotFound)),
        };
        let loaded = texture(b"gfx/\x80.png", &read).unwrap().unwrap();
        assert_eq!(loaded.image.base().data, [9, 8, 7, 255]);
        assert!(matches!(
            texture("gfx/\u{FFFD}.png".as_bytes(), &read).unwrap(),
            Err(NoTexture::Missing(_))
        ));
    }

    #[test]
    fn runtime_sprites_match_an_appended_file_and_borrow_its_base() {
        content_reader_script::test_game::enter();
        let mut base = registry(&[(
            "fixture.gfx",
            br#"spriteTypes = {
                spriteType = { name = fixture_overridden textureFile = "gfx/base.tga" }
                spriteType = { name = fixture_kept textureFile = "gfx/kept.tga" }
                spriteType = { name = GFX_default_fallback_texture textureFile = "gfx/fallback.tga" }
            }"#,
        )]);
        let refusal = super::super::Refusal {
            path: "fixture_overridden".to_owned(),
            key: "fixture_field".to_owned(),
            reason: "unsupported sprite field".to_owned(),
            cause: super::super::Cause::Unread,
            node: 0,
        };
        Arc::make_mut(&mut base.files[0].1).sprites[0].refusals.push(refusal.clone());
        let base = Arc::new(base);
        let runtime = read_sprites(br#"spriteTypes = {
            spriteType = { name = fixture_overridden textureFile = "gfx/runtime.tga" }
            spriteType = { name = fixture_new textureFile = "gfx/new.tga" }
        }"#);
        let mut files = base.files.clone();
        files.push(("runtime sprites".into(), Arc::new(runtime.clone())));
        let appended = Registry::from_files(files);
        let overlay = Registry::with_sprites(Arc::clone(&base), "runtime sprites".into(), runtime.sprites);
        assert_eq!(overlay.visible_sprites(), appended.visible_sprites());
        assert_eq!(overlay.refusals(), appended.refusals());
        assert_eq!(overlay.refusals(), [&refusal]);
        for name in [b"fixture_overridden".as_slice(), b"fixture_kept", b"fixture_new", b"fixture_missing"] {
            assert_eq!(overlay.create(name), appended.create(name));
            assert_eq!(overlay.sprite_file(name), appended.sprite_file(name));
        }
        assert_eq!(overlay.sprite_file(b"fixture_overridden"), Some("runtime sprites"));
        assert!(std::ptr::eq(overlay.sprite(b"fixture_kept").unwrap(), base.sprite(b"fixture_kept").unwrap()));
        assert!(Arc::ptr_eq(&overlay.fonts, &base.fonts));
    }

    #[test]
    fn a_texture_under_an_unmounted_mod_layer_is_refused_not_taken_from_below() {
        content_reader_script::test_game::enter();
        let root = std::env::temp_dir().join(format!(
            "battleplan-unmounted-art-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let base = root.join("base");
        let addon = root.join("mod");
        std::fs::create_dir_all(base.join("gfx")).unwrap();
        std::fs::create_dir_all(&addon).unwrap();
        let png = content_reader_image::native::tests_support::png_rgba(1, 1, &[9, 8, 7, 255]);
        std::fs::write(base.join("gfx/plate.png"), &png).unwrap();
        let mounted = ResolvedLayers::from_folders(&[(&base, &[][..]), (&addon, &[][..])]).unwrap();
        let decode = native::Decode::default();
        assert!(stack_texture(&mounted, b"gfx/plate.png", decode).unwrap().is_ok());
        let mut layers = mounted.layers;
        layers[1].art_unmounted = Some("its art folder is missing".to_owned());
        let unmounted = ResolvedLayers::from_test_layers(layers).unwrap();
        let refused = stack_texture(&unmounted, b"gfx/plate.png", decode)
            .unwrap()
            .unwrap_err();
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            matches!(&refused, NoTexture::Undefined { reason, .. } if reason.contains("its art folder is missing")),
            "{refused:?}"
        );
    }

    #[test]
    fn refusals_include_the_fonts() {
        content_reader_script::test_game::enter();
        let registry = registry(&[(
            "interface/fonts.gfx",
            b"bitmapfonts = { bitmapfont = { name = \"f\" path = \"gfx/fonts/f\" \
              textcolors = { \xC0 = { 1 2 3 } } } }",
        )]);
        let refusals = registry.refusals();
        assert_eq!(refusals.len(), 1, "{refusals:?}");
        assert!(refusals[0].reason.contains("text color reader"));
    }

    #[test]
    fn mod_textures_decode_in_the_native_order() {
        content_reader_script::test_game::enter();
        let rgba = [1, 2, 3, 4, 5, 6, 7, 8];
        let png = content_reader_image::native::tests_support::png_rgba(2, 1, &rgba);
        let jpeg =
            include_bytes!("../../../../content-reader-image/src/native/testdata/baseline_420.jpg")
                .to_vec();
        let undefined = b"DDS ".to_vec();
        let short = vec![0, 0, 1];
        let garbage = vec![
            0x13, 7, 0x55, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15,
        ];
        let files: BTreeMap<&[u8], Vec<u8>> = [
            (&b"gfx/mod/icon.png"[..], png.clone()),
            (b"gfx/mod/renamed.tga", png),
            (b"gfx/mod/photo.dds", jpeg),
            (b"gfx/mod/tiny.dds", undefined),
            (b"gfx/mod/short.dds", short),
            (b"gfx/mod/noise.dds", garbage),
            (
                b"gfx/mod/huge.dds",
                vec![0; content_reader_layers::textures::TEXTURE_FILE_LIMIT + 1],
            ),
        ]
        .into_iter()
        .collect();
        let texture = |name: &[u8], read: &dyn Fn(&[u8]) -> io::Result<Vec<u8>>| {
            texture(name, read, native::Decode::default())
        };
        let read = |path: &[u8]| {
            files
                .get(path)
                .cloned()
                .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))
        };
        let registry = registry(&[(
            "interface/mod.gfx",
            b"spriteTypes = { spriteType = { name = \"GFX_mod\" textureFile = \"gfx/mod/icon.png\" } }",
        )]);
        let Lookup::Defined(sprite) = registry.create(b"GFX_mod") else {
            panic!();
        };
        let loaded = texture(&sprite.kind.plain().unwrap().texture, &read)
            .unwrap()
            .unwrap();
        assert_eq!(
            (loaded.path.as_str(), loaded.width, loaded.height),
            ("gfx/mod/icon.png", 2, 1)
        );
        assert_eq!(loaded.image.base().data, rgba);
        let renamed = texture(b"gfx/mod/renamed.tga", &read).unwrap().unwrap();
        assert_eq!(renamed.image.base().data, rgba);
        let photo = texture(b"gfx/mod/photo.png", &read).unwrap().unwrap();
        assert_eq!(
            (photo.path.as_str(), photo.width, photo.height),
            ("gfx/mod/photo.dds", 13, 11)
        );
        let tiny = texture(b"gfx/mod/tiny.png", &read).unwrap().unwrap_err();
        assert!(matches!(&tiny, NoTexture::Undefined { path, .. } if path == "gfx/mod/tiny.dds"));
        assert!(!tiny.native_failure());
        let short = texture(b"gfx/mod/short.png", &read).unwrap().unwrap_err();
        assert!(
            matches!(&short, NoTexture::Undecodable { path, .. } if path == "gfx/mod/short.dds")
        );
        assert!(short.native_failure());
        for (name, native) in [
            (&b"gfx/mod/noise.dds"[..], "Undecodable"),
            (b"gfx/mod/absent.png", "Missing"),
            (b"gfx/mod/huge.dds", "TooLarge"),
        ] {
            let why = texture(name, &read).unwrap().unwrap_err();
            assert!(why.native_failure(), "{why}");
            assert!(format!("{why:?}").starts_with(native), "{why:?}");
        }
    }

    #[test]
    fn frames_have_an_integer_extent_and_a_floating_geometry() {
        content_reader_script::test_game::enter();
        let read = read_sprites(
            b"spriteTypes = { spriteType = { name = \"h\" noOfFrames = 3 } \
              spriteType = { name = \"v\" noOfFrames = 3 framedirectiony = yes } \
              spriteType = { name = \"z\" noOfFrames = 0 } }",
        );
        let plain = |index: usize| match &read.sprites[index].kind {
            SpriteKind::Plain(plain) => plain.clone(),
            other => panic!("{other:?}"),
        };
        assert_eq!(frame_extent(&plain(0), [10, 8]), [3, 8]);
        assert_eq!(
            frame_geometry(&plain(0), [10, 8]),
            [(1.0f32 / 3.0) * 10.0, 8.0]
        );
        assert_eq!(frame_extent(&plain(1), [10, 9]), [10, 3]);
        assert_eq!(frame_extent(&plain(2), [10, 8]), [i32::MIN, 8]);
        assert_eq!(frame_extent(&plain(0), [0, 0]), [0, 0]);
    }

    #[test]
    fn bc7_force_pow2_refuses_a_zero_padded_mip_side_by_file_name() {
        use crate::gui::native::resources::{NoTexture, texture};
        use content_reader_image::native::{Decode, decode_texture_image, tests_support::dx10};

        for dxgi in [98, 99] {
            let mut file = dx10(10, 2, 4, dxgi);
            for (level, size) in [48, 32, 16, 16].into_iter().enumerate() {
                file.extend(std::iter::repeat_n(level as u8 + 1, size));
            }
            let name = b"gfx/thin-bc7.dds";
            let unpadded = decode_texture_image(name, &file, Decode::default()).unwrap();
            let sides: Vec<_> = unpadded.mips[0]
                .iter()
                .map(|m| (m.width, m.height))
                .collect();
            assert_eq!(sides, [(10, 2), (5, 1), (2, 1), (1, 1)]);
            let padded = texture(
                name,
                &|path| {
                    assert_eq!(path, name);
                    Ok(file.clone())
                },
                Decode {
                    force_pow2_textures: true,
                },
            )
            .unwrap();
            assert!(matches!(padded, Err(NoTexture::Undefined { path, reason })
                if path == "gfx/thin-bc7.dds"
                    && reason.contains("pads a 10x2 image to 16x2")
                    && reason.contains("level 2 is 4x0")
                    && reason.contains("power-of-two padding")
                    && reason.contains("texture creation")));
        }
    }

    #[test]
    fn removed_archive_error_is_not_swallowed_by_texture_fallback() {
        use content_reader_layers::{ResolveOptions, content::visual};
        use std::sync::atomic::AtomicBool;

        let root = std::env::temp_dir().join(format!(
            "stack-texture-removed-archive-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let base = root.join("base");
        let user = root.join("user");
        let cache = root.join("cache");
        let top = user.join("top");
        std::fs::create_dir_all(&base).unwrap();
        std::fs::create_dir_all(user.join("mod")).unwrap();
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(top.join("gfx/models")).unwrap();
        let mut tga = vec![0_u8; 18 + 4];
        tga[2] = 2;
        tga[12] = 1;
        tga[14] = 1;
        tga[16] = 32;
        std::fs::write(top.join("gfx/models/icon.tga"), &tga).unwrap();
        let zip_path = user.join("mod/overlay.zip");
        let entry_name = b"gfx/models/other.dds";
        let mut zip = Vec::new();
        zip.extend_from_slice(&0x0403_4B50_u32.to_le_bytes());
        zip.extend_from_slice(&20_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&(entry_name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(entry_name);
        let cd_offset = zip.len() as u32;
        zip.extend_from_slice(&0x0201_4B50_u32.to_le_bytes());
        zip.extend_from_slice(&20_u16.to_le_bytes());
        zip.extend_from_slice(&20_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&(entry_name.len() as u16).to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(&0_u32.to_le_bytes());
        zip.extend_from_slice(entry_name);
        let cd_size = zip.len() as u32 - cd_offset;
        zip.extend_from_slice(&0x0605_4B50_u32.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        zip.extend_from_slice(&1_u16.to_le_bytes());
        zip.extend_from_slice(&1_u16.to_le_bytes());
        zip.extend_from_slice(&cd_size.to_le_bytes());
        zip.extend_from_slice(&cd_offset.to_le_bytes());
        zip.extend_from_slice(&0_u16.to_le_bytes());
        std::fs::write(&zip_path, &zip).unwrap();
        std::fs::write(
            user.join("mod/overlay.mod"),
            format!(
                "name=\"Overlay\"\narchive=\"{}\"\n",
                zip_path.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();
        std::fs::write(
            user.join("mod/top.mod"),
            format!(
                "name=\"Top\"\npath=\"{}\"\n",
                top.to_string_lossy().replace('\\', "/")
            ),
        )
        .unwrap();

        let mut layers = ResolvedLayers::from_folders(&[(&base, &[][..])]).unwrap();
        let options = ResolveOptions {
            game_dir: base,
            user_dir: user,
            cache_dir: cache,
        };
        let choices = [
            visual::Choice {
                id: "mod/overlay.mod".into(),
                name: "Overlay".into(),
            },
            visual::Choice {
                id: "mod/top.mod".into(),
                name: "Top".into(),
            },
        ];
        let plan =
            visual::apply(&mut layers, &options, &choices, &[], &AtomicBool::new(false)).unwrap();
        assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
        std::fs::remove_file(&zip_path).unwrap();

        let error = stack_texture(
            layers.presentation(),
            b"gfx/models/icon.tga",
            native::Decode::default(),
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn kept_registry_v2_sprite_summary_matches_full_registry_including_overlays() {
        let mk = |name: &[u8], texture: &[u8], effect_file: Option<&[u8]>| SpriteFacts {
            name: name.to_vec(),
            load_type: 0,
            kind: sprites::SpriteKind::Plain(Plain {
                texture: texture.to_vec(),
                effect_file: effect_file.map(Vec::from).unwrap_or_else(|| Plain::default().effect_file),
                ..Plain::default()
            }),
            refusals: Vec::new(),
        };
        let full = Registry::from_files(vec![(
            "interface/test.gfx".to_owned(),
            Sprites {
                sprites: vec![
                    mk(b"GFX_plain", b"gfx/interface/plain.dds", None),
                    mk(b"GFX_leader_a", b"gfx/leaders/a.dds", None),
                    mk(b"GFX_fx", b"gfx/interface/fx.dds", Some(b"gfx/FX/buttonstate.lua")),
                ],
                ..Sprites::default()
            },
        )]);
        let bytes = Arc::new(full.to_kept_bytes().expect("encode kept registry"));
        let kept = Arc::new(Registry::from_kept_bytes(&bytes).expect("decode kept registry"));

        for name in [&b"GFX_plain"[..], &b"GFX_leader_a"[..], &b"GFX_fx"[..]] {
            assert_eq!(kept.sprite_summary(name), full.sprite_summary(name), "summary mismatch for {name:?}");
        }

        let overlay = vec![mk(b"GFX_plain", b"gfx/interface/plain_override.dds", Some(b"gfx/FX/override.lua"))];
        let with_overlay = Registry::with_sprites(kept, "interface/overlay.gfx".to_owned(), overlay);

        let mut seen = BTreeMap::new();
        with_overlay.for_each_visible_sprite_summary(|k, s| {
            let prev = seen.insert(k.to_vec(), (s.leader_portrait, s.lazy_plain_base, s.has_texture, s.lazy_effect.map(Vec::from)));
            assert!(prev.is_none(), "overlay must shadow base entry without duplicate visits for {k:?}");
        });
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[b"GFX_plain".as_slice()].3.as_deref(), Some(b"gfx/FX/override.lua".as_slice()));
        assert!(seen[b"GFX_leader_a".as_slice()].0);
        assert_eq!(seen[b"GFX_fx".as_slice()].3.as_deref(), Some(b"gfx/FX/buttonstate.lua".as_slice()));
    }
}

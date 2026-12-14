
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, OnceLock},
};

use content_reader_layers::kept::{Input, Table, put_bytes, put_texts};

use crate::{
    ResolvedLayers,
    gui::native::sprites::{self, SpriteFacts, SpriteKind, Sprites},
};

pub fn content_path(raw: &str) -> String {
    let mut path = String::with_capacity(raw.len());
    for part in raw.split(['/', '\\']).filter(|part| !part.is_empty()) {
        if !path.is_empty() {
            path.push('/');
        }
        path.push_str(part);
    }
    path
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpriteType {
    pub name: String,
    pub texture: Option<String>,
    pub frames: u32,
    pub source_file: Arc<str>,
    pub facts: SpriteFacts,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpriteSet {
    sprites: Declared,
    refused_names: BTreeMap<String, String>,
    pub refused: Vec<String>,
}

pub type Decode = fn(&str, &[u8]) -> Result<SpriteType, String>;

#[derive(Clone)]
enum Declared {
    Read(Arc<[SpriteType]>),
    Compact(Compact),
    Kept(Kept),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct CompactEntry {
    name_off: u32,
    name_len: u32,
    tex_off: u32,
    tex_len: u32,
    frames: u32,
    source: u16,
    load_type: u8,
    flags: u8,
    special: u32,
}

const DECODE_CHUNK: usize = 256;

struct CompactInner {
    text: Box<[u8]>,
    sources: Box<[Arc<str>]>,
    entries: Box<[CompactEntry]>,
    special: Box<[SpriteType]>,
    decoded: Box<[OnceLock<Box<[OnceLock<Box<SpriteType>>]>>]>,
}

#[derive(Clone)]
struct Compact(Arc<CompactInner>);

static SHARED_COMPACT: std::sync::Mutex<Vec<std::sync::Weak<CompactInner>>> = std::sync::Mutex::new(Vec::new());

const FLAG_LAZY_LOAD: u8 = 1 << 0;
const FLAG_TRANSPARENCE_CHECK: u8 = 1 << 1;
const FLAG_TRANSPARENCE_CHECK_SET: u8 = 1 << 2;
const FLAG_ALWAYS_TRANSPARENT: u8 = 1 << 3;
const FLAG_CAN_BE_LOWRES: u8 = 1 << 4;
const FLAG_GENERATE_MIP_MAPS: u8 = 1 << 5;
const FLAG_DEFAULT_EFFECT: u8 = 1 << 6;

fn is_compact_plain_facts(facts: &SpriteFacts, name: &str, texture: Option<&str>, frames: u32) -> Option<u8> {
    let SpriteKind::Plain(plain) = &facts.kind else {
        return None;
    };
    if !facts.refusals.is_empty()
        || facts.name != name.as_bytes()
        || !plain.animations.is_empty()
        || plain.default_animation_time.to_bits() != 1.0f32.to_bits()
        || !plain.click_sound.is_empty()
        || plain.frame_direction != 0
        || plain.frame_step[0].to_bits() != 0.0f32.to_bits()
        || plain.frame_step[1].to_bits() != 0.0f32.to_bits()
        || plain.flip_u
        || plain.texture_id != -1
        || !plain.masking_texture.is_empty()
        || plain.dx_offset[0].to_bits() != (-0.5f32).to_bits()
        || plain.dx_offset[1].to_bits() != 0.5f32.to_bits()
        || plain.anchor[0].to_bits() != 0.0f32.to_bits()
        || plain.anchor[1].to_bits() != 0.0f32.to_bits()
        || plain.stretch.to_bits() != 1.0f32.to_bits()
        || plain.v_scale.to_bits() != 1.0f32.to_bits()
    {
        return None;
    }
    let default_effect = if plain.effect_file == sprites::DEFAULT_EFFECT {
        true
    } else if plain.effect_file.is_empty() {
        false
    } else {
        return None;
    };
    let expected_raw_tex: &[u8] = texture.map_or(b"", str::as_bytes);
    if plain.texture != expected_raw_tex || u32::try_from(plain.frames).ok() != Some(frames) {
        return None;
    }
    let mut flags = 0u8;
    if plain.legacy_lazy_load {
        flags |= FLAG_LAZY_LOAD;
    }
    if plain.transparence_check {
        flags |= FLAG_TRANSPARENCE_CHECK;
    }
    if plain.transparence_check_set {
        flags |= FLAG_TRANSPARENCE_CHECK_SET;
    }
    if plain.always_transparent {
        flags |= FLAG_ALWAYS_TRANSPARENT;
    }
    if plain.can_be_lowres {
        flags |= FLAG_CAN_BE_LOWRES;
    }
    if plain.generate_mip_maps {
        flags |= FLAG_GENERATE_MIP_MAPS;
    }
    if default_effect {
        flags |= FLAG_DEFAULT_EFFECT;
    }
    Some(flags)
}

fn validate_sprite_facts(facts: &SpriteFacts) -> Result<(&str, Option<std::borrow::Cow<'_, str>>, u32), String> {
    if !facts.refusals.is_empty() {
        return Err(facts
            .refusals
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("; "));
    }
    let name = std::str::from_utf8(&facts.name)
        .map_err(|_| "its name is not UTF-8".to_owned())?;
    let (texture, frames) = match &facts.kind {
        SpriteKind::Plain(plain)
        | SpriteKind::FrameAnimated { plain, .. }
        | SpriteKind::Tile { plain, .. }
        | SpriteKind::MaskedShield { plain, .. } => (
            Some(&plain.texture),
            u32::try_from(plain.frames)
                .map_err(|_| format!("its noOfFrames is {}", plain.frames))?,
        ),
        SpriteKind::CorneredTile(tile) => (Some(&tile.texture), tile.frames),
        SpriteKind::Text(text) => (Some(&text.texture), text.frames),
        SpriteKind::Resizeable(resizeable) => (Some(&resizeable.texture), resizeable.frames),
        SpriteKind::Progress(_)
        | SpriteKind::CircularProgress(_)
        | SpriteKind::PieChart(_)
        | SpriteKind::LineChart(_) => (None, 1),
    };
    let texture = match texture.filter(|texture| !texture.is_empty()) {
        Some(texture) => {
            let raw = std::str::from_utf8(texture)
                .map_err(|_| "its textureFile is not UTF-8".to_owned())?;
            if !raw.contains('\\') && !raw.starts_with('/') && !raw.ends_with('/') && !raw.contains("//") {
                Some(std::borrow::Cow::Borrowed(raw))
            } else {
                Some(std::borrow::Cow::Owned(content_path(raw)))
            }
        }
        None => None,
    };
    Ok((name, texture, frames))
}

impl Compact {
    fn from_winners<'a>(
        files: &'a [(String, impl std::borrow::Borrow<Sprites>)],
        mut winners: Vec<(&'a str, usize, usize, Option<std::borrow::Cow<'a, str>>, u32)>,
    ) -> Declared {
        winners.sort_unstable_by(|a, b| a.0.cmp(b.0));
        let mut text = Vec::with_capacity(winners.len() * 48);
        let mut sources: Vec<Arc<str>> = Vec::new();
        let mut file_source: Vec<Option<u16>> = vec![None; files.len()];
        let mut entries = Vec::with_capacity(winners.len());
        let mut special = Vec::new();
        for (name, file_idx, sprite_idx, texture, frames) in winners {
            let Some(name_off) = u32::try_from(text.len()).ok() else {
                return Declared::Read(Arc::default());
            };
            let Some(name_len) = u32::try_from(name.len()).ok() else {
                return Declared::Read(Arc::default());
            };
            text.extend_from_slice(name.as_bytes());
            let facts = &files[file_idx].1.borrow().sprites[sprite_idx];
            let source = match file_source[file_idx] {
                Some(idx) => idx,
                None => match u16::try_from(sources.len()) {
                    Ok(idx) => {
                        sources.push(Arc::from(files[file_idx].0.as_str()));
                        file_source[file_idx] = Some(idx);
                        idx
                    }
                    Err(_) => {
                        let source_file = Arc::from(files[file_idx].0.as_str());
                        let sprite = SpriteType {
                            name: name.to_owned(),
                            texture: texture.map(std::borrow::Cow::into_owned),
                            frames,
                            source_file,
                            facts: facts.clone(),
                        };
                        let special_idx = special.len() as u32;
                        special.push(sprite);
                        entries.push(CompactEntry {
                            name_off,
                            name_len,
                            tex_off: 0,
                            tex_len: u32::MAX,
                            frames: 0,
                            source: 0,
                            load_type: 0,
                            flags: 0,
                            special: special_idx,
                        });
                        continue;
                    }
                },
            };
            if let Some(flags) = is_compact_plain_facts(facts, name, texture.as_deref(), frames)
                && let Ok(tex_off) = u32::try_from(text.len())
            {
                let tex_len = match &texture {
                    Some(tex) => {
                        text.extend_from_slice(tex.as_bytes());
                        tex.len() as u32
                    }
                    None => u32::MAX,
                };
                entries.push(CompactEntry {
                    name_off,
                    name_len,
                    tex_off,
                    tex_len,
                    frames,
                    source,
                    load_type: facts.load_type,
                    flags,
                    special: u32::MAX,
                });
            } else {
                let sprite = SpriteType {
                    name: name.to_owned(),
                    texture: texture.map(std::borrow::Cow::into_owned),
                    frames,
                    source_file: Arc::clone(&sources[source as usize]),
                    facts: facts.clone(),
                };
                let special_idx = special.len() as u32;
                special.push(sprite);
                entries.push(CompactEntry {
                    name_off,
                    name_len,
                    tex_off: 0,
                    tex_len: u32::MAX,
                    frames: 0,
                    source,
                    load_type: 0,
                    flags: 0,
                    special: special_idx,
                });
            }
        }
        let chunks = entries.len().div_ceil(DECODE_CHUNK);
        let decoded: Box<[OnceLock<Box<[OnceLock<Box<SpriteType>>]>>]> = (0..chunks).map(|_| OnceLock::new()).collect();
        let text = text.into_boxed_slice();
        let sources = sources.into_boxed_slice();
        let entries = entries.into_boxed_slice();
        let special = special.into_boxed_slice();
        let mut shared = SHARED_COMPACT.lock().unwrap_or_else(|e| e.into_inner());
        shared.retain(|w| w.strong_count() > 0);
        for weak in shared.iter() {
            if let Some(existing) = weak.upgrade()
                && existing.text == text
                && existing.entries == entries
                && existing.sources == sources
                && existing.special == special
            {
                return Declared::Compact(Compact(existing));
            }
        }
        let inner = Arc::new(CompactInner { text, sources, entries, special, decoded });
        shared.push(Arc::downgrade(&inner));
        Declared::Compact(Compact(inner))
    }

    fn name_bytes(&self, index: usize) -> &[u8] {
        let e = self.0.entries[index];
        let start = e.name_off as usize;
        &self.0.text[start..start + e.name_len as usize]
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.0
            .entries
            .binary_search_by(|e| {
                let start = e.name_off as usize;
                self.0.text[start..start + e.name_len as usize].cmp(name.as_bytes())
            })
            .ok()
    }

    fn get_index(&self, index: usize) -> &SpriteType {
        let e = self.0.entries[index];
        if e.special != u32::MAX {
            return &self.0.special[e.special as usize];
        }
        let chunk_idx = index / DECODE_CHUNK;
        let local = index % DECODE_CHUNK;
        let chunk_len = (self.0.entries.len() - chunk_idx * DECODE_CHUNK).min(DECODE_CHUNK);
        let chunk = self.0.decoded[chunk_idx].get_or_init(|| (0..chunk_len).map(|_| OnceLock::new()).collect());
        chunk[local].get_or_init(|| {
            let name_bytes = self.name_bytes(index);
            let name = String::from_utf8_lossy(name_bytes).into_owned();
            let (texture, raw_tex) = if e.tex_len == u32::MAX {
                (None, Vec::new())
            } else {
                let start = e.tex_off as usize;
                let slice = &self.0.text[start..start + e.tex_len as usize];
                (Some(String::from_utf8_lossy(slice).into_owned()), slice.to_vec())
            };
            let plain = sprites::Plain {
                texture: raw_tex,
                frames: e.frames as i32,
                effect_file: if e.flags & FLAG_DEFAULT_EFFECT != 0 {
                    sprites::DEFAULT_EFFECT.to_vec()
                } else {
                    Vec::new()
                },
                legacy_lazy_load: e.flags & FLAG_LAZY_LOAD != 0,
                transparence_check: e.flags & FLAG_TRANSPARENCE_CHECK != 0,
                transparence_check_set: e.flags & FLAG_TRANSPARENCE_CHECK_SET != 0,
                always_transparent: e.flags & FLAG_ALWAYS_TRANSPARENT != 0,
                can_be_lowres: e.flags & FLAG_CAN_BE_LOWRES != 0,
                generate_mip_maps: e.flags & FLAG_GENERATE_MIP_MAPS != 0,
                ..sprites::Plain::default()
            };
            Box::new(SpriteType {
                name,
                texture,
                frames: e.frames,
                source_file: Arc::clone(&self.0.sources[e.source as usize]),
                facts: SpriteFacts {
                    name: name_bytes.to_vec(),
                    load_type: e.load_type,
                    kind: SpriteKind::Plain(plain),
                    refusals: Vec::new(),
                },
            })
        })
    }
}

#[derive(Clone)]
struct Kept {
    table: Table,
    decode: Decode,
    decoded: Arc<[OnceLock<Box<Result<SpriteType, String>>>]>,
}

struct Packed {
    table: Table,
    refused_names: BTreeMap<String, String>,
    refused: Vec<String>,
}

impl Packed {
    fn read(bytes: &Arc<Vec<u8>>, at: usize) -> std::io::Result<(Self, usize)> {
        let mut input = Input::new(bytes, at);
        let names = input.u64()?;
        let mut refused_names = BTreeMap::new();
        for _ in 0..names {
            let name = input.text()?;
            refused_names.insert(name, input.text()?);
        }
        let refused = input.texts()?;
        let (table, end) = Table::read(bytes, input.at())?;
        Ok((
            Self {
                table,
                refused_names,
                refused,
            },
            end,
        ))
    }
}

fn read_record(table: &Table, index: usize, decode: Decode) -> Result<SpriteType, String> {
    let name = table
        .key(index)
        .and_then(|name| std::str::from_utf8(name).ok())
        .ok_or_else(Kept::damaged)?;
    let body = table.value(index).ok_or_else(Kept::damaged)?;
    decode(name, body)
}

impl Kept {
    fn damaged() -> String {
        "the kept sprites are damaged".to_owned()
    }

    fn decoded(&self, index: usize) -> Result<&SpriteType, String> {
        let cell = self.decoded.get(index).ok_or_else(Self::damaged)?;
        cell.get_or_init(|| Box::new(read_record(&self.table, index, self.decode)))
            .as_ref()
            .as_ref()
            .map_err(|why| format!("its kept declaration cannot be read: {why}"))
    }
}

impl Default for Declared {
    fn default() -> Self {
        Self::Read(Arc::default())
    }
}

impl PartialEq for Declared {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().eq(other.iter())
    }
}

impl std::fmt::Debug for Declared {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_map().entries(self.iter()).finish()
    }
}

fn find_sprite<'a>(sprites: &'a [SpriteType], name: &str) -> Option<&'a SpriteType> {
    let index = sprites.binary_search_by(|sprite| sprite.name.as_str().cmp(name)).ok()?;
    sprites.get(index)
}

impl Declared {
    fn len(&self) -> usize {
        match self {
            Self::Read(sprites) => sprites.len(),
            Self::Compact(compact) => compact.0.entries.len(),
            Self::Kept(kept) => kept.table.len(),
        }
    }

    fn contains(&self, name: &str) -> bool {
        match self {
            Self::Read(sprites) => find_sprite(sprites, name).is_some(),
            Self::Compact(compact) => compact.find(name).is_some(),
            Self::Kept(kept) => kept.table.find(name.as_bytes()).is_some(),
        }
    }

    fn get(&self, name: &str) -> Option<Result<&SpriteType, String>> {
        match self {
            Self::Read(sprites) => find_sprite(sprites, name).map(Ok),
            Self::Compact(compact) => compact.find(name).map(|idx| Ok(compact.get_index(idx))),
            Self::Kept(kept) => Some(kept.decoded(kept.table.find(name.as_bytes())?)),
        }
    }

    fn iter(&self) -> Box<dyn Iterator<Item = (&String, &SpriteType)> + '_> {
        match self {
            Self::Read(sprites) => Box::new(sprites.iter().map(|sprite| (&sprite.name, sprite))),
            Self::Compact(compact) => Box::new(
                (0..compact.0.entries.len()).map(move |index| {
                    let sprite = compact.get_index(index);
                    (&sprite.name, sprite)
                }),
            ),
            Self::Kept(kept) => Box::new(
                (0..kept.table.len())
                    .filter_map(move |index| kept.decoded(index).ok())
                    .map(|sprite| (&sprite.name, sprite)),
            ),
        }
    }
}

impl SpriteSet {
    pub fn new(files: &[(String, impl std::borrow::Borrow<Sprites>)]) -> Self {
        let total_hint: usize = files.iter().map(|(_, f)| f.borrow().sprites.len()).sum();
        let mut winners: HashMap<&str, (usize, usize, Option<std::borrow::Cow<'_, str>>, u32)> =
            HashMap::with_capacity(total_hint);
        let mut refused_names = BTreeMap::new();
        let mut refused = Vec::new();
        for (file_idx, (path, file)) in files.iter().enumerate() {
            let file = file.borrow();
            refused.extend(
                file.refusals
                    .iter()
                    .map(|refusal| format!("{path}: {refusal}")),
            );
            for (sprite_idx, facts) in file.sprites.iter().enumerate() {
                match validate_sprite_facts(facts) {
                    Ok((name, texture, frames)) => {
                        if !refused_names.is_empty() {
                            refused_names.remove(name);
                        }
                        winners.insert(name, (file_idx, sprite_idx, texture, frames));
                    }
                    Err(reason) => {
                        let name = String::from_utf8_lossy(&facts.name);
                        refused.push(format!("{path}: sprite {name:?} is refused: {reason}"));
                        if let Ok(name) = std::str::from_utf8(&facts.name) {
                            winners.remove(name);
                            refused_names.insert(name.to_owned(), format!("{path}: {reason}"));
                        }
                    }
                }
            }
        }
        let winner_list: Vec<_> = winners
            .into_iter()
            .map(|(name, (fi, si, tex, frames))| (name, fi, si, tex, frames))
            .collect();
        Self {
            sprites: Compact::from_winners(files, winner_list),
            refused_names,
            refused,
        }
    }

    pub fn keep(
        &self,
        out: &mut Vec<u8>,
        encode: impl Fn(&SpriteType) -> Result<Vec<u8>, String>,
    ) -> Result<(), String> {
        out.extend((self.refused_names.len() as u64).to_le_bytes());
        for (name, reason) in &self.refused_names {
            put_bytes(out, name.as_bytes());
            put_bytes(out, reason.as_bytes());
        }
        put_texts(out, &self.refused);
        let declared = self
            .iter()
            .map(|(name, sprite)| Ok((name.as_bytes(), encode(sprite)?)))
            .collect::<Result<Vec<_>, String>>()?;
        Table::write(out, declared.into_iter());
        Ok(())
    }

    pub fn from_kept(
        bytes: &Arc<Vec<u8>>,
        at: usize,
        decode: Decode,
    ) -> std::io::Result<(Self, usize)> {
        let (Packed { table, refused_names, refused }, end) = Packed::read(bytes, at)?;
        let decoded = (0..table.len()).map(|_| OnceLock::new()).collect();
        Ok((
            Self {
                sprites: Declared::Kept(Kept {
                    table,
                    decode,
                    decoded,
                }),
                refused_names,
                refused,
            },
            end,
        ))
    }

    pub fn validates_kept(&self, bytes: &Arc<Vec<u8>>, at: usize, decode: Decode) -> bool {
        let Ok((packed, end)) = Packed::read(bytes, at) else {
            return false;
        };
        if end != bytes.len()
            || packed.refused_names != self.refused_names
            || packed.refused != self.refused
            || packed.table.len() != self.sprites.len()
        {
            return false;
        }
        let mut expected = self.iter();
        (0..packed.table.len()).all(|index| {
            expected.next().is_some_and(|(name, sprite)| {
                packed.table.key(index) == Some(name.as_bytes())
                    && read_record(&packed.table, index, decode).is_ok_and(|read| read == *sprite)
            })
        })
    }

    pub fn lookup(&self, name: &str) -> Result<&SpriteType, String> {
        match self.sprites.get(name) {
            Some(Ok(sprite)) => Ok(sprite),
            Some(Err(why)) => Err(format!("sprite {name} is unavailable: {why}")),
            None => Err(self
                .refusal(name)
                .unwrap_or_else(|| format!("interface/*.gfx declares no sprite {name}"))),
        }
    }

    pub fn find(&self, name: &str) -> Result<Option<&SpriteType>, String> {
        if let Some(why) = self.refusal(name) {
            return Err(why);
        }
        match self.sprites.get(name) {
            Some(Ok(sprite)) => Ok(Some(sprite)),
            Some(Err(why)) => Err(format!("sprite {name} is unavailable: {why}")),
            None => Ok(None),
        }
    }

    pub fn refusal(&self, name: &str) -> Option<String> {
        self.refused_names
            .get(name)
            .map(|reason| format!("sprite {name} is refused: {reason}"))
    }

    pub fn contains(&self, name: &str) -> bool {
        self.sprites.contains(name)
    }

    pub fn refused_names(&self) -> impl Iterator<Item = (&String, &String)> {
        self.refused_names.iter()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &SpriteType)> {
        self.sprites.iter()
    }
}

fn encode_compact_sprite_set(set: &SpriteSet) -> Option<Vec<u8>> {
    let Declared::Compact(compact) = &set.sprites else {
        return None;
    };
    let inner = &compact.0;
    let mut out = Vec::with_capacity(inner.text.len() + inner.entries.len() * 28 + 1024);
    out.extend((set.refused_names.len() as u64).to_le_bytes());
    for (name, reason) in &set.refused_names {
        put_bytes(&mut out, name.as_bytes());
        put_bytes(&mut out, reason.as_bytes());
    }
    put_texts(&mut out, &set.refused);
    put_bytes(&mut out, &inner.text);
    out.extend((inner.sources.len() as u64).to_le_bytes());
    for src in &inner.sources {
        put_bytes(&mut out, src.as_bytes());
    }
    out.extend((inner.entries.len() as u64).to_le_bytes());
    for e in &inner.entries {
        out.extend(e.name_off.to_le_bytes());
        out.extend(e.name_len.to_le_bytes());
        out.extend(e.tex_off.to_le_bytes());
        out.extend(e.tex_len.to_le_bytes());
        out.extend(e.frames.to_le_bytes());
        out.extend(e.source.to_le_bytes());
        out.push(e.load_type);
        out.push(e.flags);
        out.extend(e.special.to_le_bytes());
    }
    out.extend((inner.special.len() as u64).to_le_bytes());
    for sp in &inner.special {
        put_bytes(&mut out, sp.name.as_bytes());
        match &sp.texture {
            Some(tex) => {
                out.push(1);
                put_bytes(&mut out, tex.as_bytes());
            }
            None => out.push(0),
        }
        out.extend(sp.frames.to_le_bytes());
        put_bytes(&mut out, sp.source_file.as_bytes());
        let facts = sprites::encode_facts(&sp.facts).ok()?;
        put_bytes(&mut out, &facts);
    }
    Some(out)
}

fn decode_compact_sprite_set(bytes: &[u8]) -> Option<SpriteSet> {
    let mut input = Input::new(bytes, 0);
    let refused_names_len = usize::try_from(input.u64().ok()?).ok()?;
    let mut refused_names = BTreeMap::new();
    for _ in 0..refused_names_len {
        let name = input.text().ok()?;
        let reason = input.text().ok()?;
        refused_names.insert(name, reason);
    }
    let refused = input.texts().ok()?;
    let text: Box<[u8]> = input.bytes().ok()?.to_vec().into_boxed_slice();
    let sources_len = usize::try_from(input.u64().ok()?).ok()?;
    let mut sources = Vec::with_capacity(sources_len);
    for _ in 0..sources_len {
        sources.push(Arc::from(input.text().ok()?));
    }
    let entries_len = usize::try_from(input.u64().ok()?).ok()?;
    let raw_entries = input.take(entries_len.checked_mul(28)?).ok()?;
    let mut entries = Vec::with_capacity(entries_len);
    for chunk in raw_entries.chunks_exact(28) {
        entries.push(CompactEntry {
            name_off: u32::from_le_bytes(chunk[0..4].try_into().ok()?),
            name_len: u32::from_le_bytes(chunk[4..8].try_into().ok()?),
            tex_off: u32::from_le_bytes(chunk[8..12].try_into().ok()?),
            tex_len: u32::from_le_bytes(chunk[12..16].try_into().ok()?),
            frames: u32::from_le_bytes(chunk[16..20].try_into().ok()?),
            source: u16::from_le_bytes(chunk[20..22].try_into().ok()?),
            load_type: chunk[22],
            flags: chunk[23],
            special: u32::from_le_bytes(chunk[24..28].try_into().ok()?),
        });
    }
    let special_len = usize::try_from(input.u64().ok()?).ok()?;
    let mut special = Vec::with_capacity(special_len);
    for _ in 0..special_len {
        let name = input.text().ok()?;
        let has_tex = input.take(1).ok()?[0];
        let texture = if has_tex != 0 { Some(input.text().ok()?) } else { None };
        let frames = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        let source_file: Arc<str> = Arc::from(input.text().ok()?);
        let facts = sprites::decode_facts(input.bytes().ok()?).ok()?;
        special.push(SpriteType { name, texture, frames, source_file, facts });
    }
    if input.at() != bytes.len() {
        return None;
    }
    let chunks = entries.len().div_ceil(DECODE_CHUNK);
    let decoded: Box<[OnceLock<Box<[OnceLock<Box<SpriteType>>]>>]> = (0..chunks).map(|_| OnceLock::new()).collect();
    let sources = sources.into_boxed_slice();
    let entries = entries.into_boxed_slice();
    let special = special.into_boxed_slice();
    let mut shared = SHARED_COMPACT.lock().unwrap_or_else(|e| e.into_inner());
    shared.retain(|w| w.strong_count() > 0);
    for weak in shared.iter() {
        if let Some(existing) = weak.upgrade()
            && existing.text == text
            && existing.entries == entries
            && existing.sources == sources
            && existing.special == special
        {
            return Some(SpriteSet {
                sprites: Declared::Compact(Compact(existing)),
                refused_names,
                refused,
            });
        }
    }
    let inner = Arc::new(CompactInner { text, sources, entries, special, decoded });
    shared.push(Arc::downgrade(&inner));
    Some(SpriteSet {
        sprites: Declared::Compact(Compact(inner)),
        refused_names,
        refused,
    })
}

pub fn read(layers: &ResolvedLayers) -> std::io::Result<SpriteSet> {
    let cached = layers.product("sprite set", 1, &[], |layers| {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("compact_sprite_set/v1");
        hasher.update_fixed(&layers.context_digest());
        let key = hasher.finish();
        layers.cached_bytes(
            "gfx",
            "compact_sprites",
            1,
            key,
            |layers| Ok(SpriteSet::new(&sprites::read_layers_direct(layers)?)),
            encode_compact_sprite_set,
            decode_compact_sprite_set,
        )
    })?;
    Ok((*cached).clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::native::sprites::read_sprites;

    fn set(files: &[(&str, &[u8])]) -> SpriteSet {
        SpriteSet::new(
            &files
                .iter()
                .map(|(path, bytes)| ((*path).to_owned(), read_sprites(bytes)))
                .collect::<Vec<_>>(),
        )
    }

    #[test]
    fn a_packed_sprite_slot_is_smaller_than_a_sprite() {
        let mut bytes = 0u64.to_le_bytes().to_vec();
        put_texts(&mut bytes, &[]);
        Table::write(&mut bytes, std::iter::once((b"GFX_a", b"")));
        let (packed, _) = SpriteSet::from_kept(&Arc::new(bytes), 0, |_, _| unreachable!()).unwrap();
        let Declared::Kept(kept) = &packed.sprites else { unreachable!() };
        assert_eq!(kept.decoded.len(), 1);
        assert!(std::mem::size_of_val(kept.decoded.as_ref()) < std::mem::size_of::<SpriteType>());
    }

    #[test]
    fn authored_asset_paths_collapse_onto_resolvable_ones() {
        assert_eq!(
            content_path("gfx//interface//warning_11x24.dds"),
            "gfx/interface/warning_11x24.dds"
        );
        assert_eq!(content_path("gfx\\interface\\a.dds"), "gfx/interface/a.dds");
        assert_eq!(content_path("gfx/interface/a.dds"), "gfx/interface/a.dds");
        assert_eq!(content_path("/leading/"), "leading");
        assert_eq!(content_path(""), "");
    }

    #[test]
    fn each_kind_gives_its_texture_and_frames() {
        content_reader_script::test_game::enter();
        let set = set(&[(
            "interface/mapicons.gfx",
            br#"spriteTypes = {
                spriteType = { name = "GFX_a" texturefile = "gfx//interface//a.dds" }
                SpriteType = { name = "GFX_b" textureFile = "gfx/interface/b.dds"
                    NOOFFRAMES = 14 alwaysTransparent = yes }
                corneredTileSpriteType = { name = "GFX_tile" textureFile = "gfx/t.dds"
                    noOfFrames = 2 size = { x = 8 y = 8 } borderSize = { x = 2 y = 2 } }
                progressbartype = { name = "GFX_bar" textureFile1 = "gfx/p.dds"
                    color = { 1.0 0.0 0.0 } size = { x = 10 y = 4 } }
                frameAnimatedSpriteType = { name = "GFX_anim" texturefile = "gfx/f.dds"
                    noOfFrames = 3 }
            }"#,
        )]);
        let a = set.lookup("GFX_a").unwrap();
        assert_eq!(a.texture.as_deref(), Some("gfx/interface/a.dds"));
        assert_eq!(a.frames, 1);
        let b = set.lookup("GFX_b").unwrap();
        assert_eq!(b.frames, 14);
        let (key, sprite) = set.iter().next().unwrap();
        assert!(std::ptr::eq(key.as_ptr(), sprite.name.as_ptr()));
        assert!(std::ptr::eq(a.source_file.as_ptr(), b.source_file.as_ptr()));
        assert!(matches!(
            &b.facts.kind,
            SpriteKind::Plain(plain) if plain.always_transparent
        ));
        let tile = set.lookup("GFX_tile").unwrap();
        assert_eq!(
            (tile.texture.as_deref(), tile.frames),
            (Some("gfx/t.dds"), 2)
        );
        assert!(matches!(
            &tile.facts.kind,
            SpriteKind::CorneredTile(tile) if tile.border == [2, 2] && tile.size == [8, 8]
        ));
        let bar = set.lookup("GFX_bar").unwrap();
        assert_eq!((bar.texture.as_deref(), bar.frames), (None, 1));
        assert!(matches!(
            &bar.facts.kind,
            SpriteKind::Progress(progress) if progress.texture1 == b"gfx/p.dds"
        ));
        assert_eq!(set.lookup("GFX_anim").unwrap().frames, 3);
        assert!(set.refused.is_empty(), "{:?}", set.refused);
    }

    #[test]
    fn a_file_the_tree_could_not_parse_reads_as_the_game_reads_it() {
        content_reader_script::test_game::enter();
        let set = set(&[
            (
                "interface/a.gfx",
                br#"spriteTypes = { spriteType = { name = "GFX_closed" texturefile = "a.dds" } } }
                spriteTypes = { spriteType = { name = "GFX_unread" texturefile = "b.dds" } }"#,
            ),
            (
                "interface/b.gfx",
                br#"spriteTypes = { spriteType = { name = "GFX_partial" texturefile = "o.dds" }"#,
            ),
            (
                "interface/c.gfx",
                br#"bitmapfonts = { textcolors = { < = { 24 72 120 } } }
                spriteTypes = { spriteType = { name = "GFX_color_tail" texturefile = "c.dds" } }"#,
            ),
        ]);
        for name in ["GFX_closed", "GFX_partial", "GFX_color_tail"] {
            assert!(set.contains(name), "{name}: {set:?}");
        }
        assert!(!set.contains("GFX_unread"));
        assert!(set.refused.is_empty(), "{:?}", set.refused);
    }

    #[test]
    fn a_later_declaration_replaces_an_earlier_one_and_a_refused_one_hides_it() {
        content_reader_script::test_game::enter();
        let set = set(&[
            (
                "interface/a.gfx",
                br#"spriteTypes = {
                    spriteType = { name = "GFX_x" texturefile = "first.dds" }
                    spriteType = { name = "GFX_y" texturefile = "y.dds" }
                    spriteType = { name = "GFX_z" texturefile = "z.dds" } }"#,
            ),
            (
                "interface/b.gfx",
                b"spriteTypes = { spriteType = { name = \"GFX_x\" texturefile = \"second.dds\" }
                    spriteType = { name = \"GFX_y\" noOfFrames = -2 }
                    spriteType = { name = \"GFX_z\" texturefile = \"\x80.dds\" }
                    spriteType = { name = \"GFX_\x80\" texturefile = \"n.dds\" } }",
            ),
        ]);
        assert_eq!(set.lookup("GFX_x").unwrap().texture.as_deref(), Some("second.dds"));
        assert!(!set.contains("GFX_y"));
        assert!(!set.contains("GFX_z"));
        assert_eq!(set.iter().count(), 1);
        let why = set.lookup("GFX_y").unwrap_err();
        assert!(
            why.contains("GFX_y is refused") && why.contains("noOfFrames is -2"),
            "{why}"
        );
        assert!(
            set.lookup("GFX_none")
                .unwrap_err()
                .contains("declares no sprite GFX_none")
        );
        assert_eq!(set.refused.len(), 3, "{:?}", set.refused);
        assert!(set.refused[0].contains("GFX_y") && set.refused[0].contains("noOfFrames is -2"));
        assert!(set.refused[1].contains("textureFile is not UTF-8"));
        assert!(set.refused[2].contains("name is not UTF-8"));
    }

    #[test]
    fn a_declaration_the_game_does_not_define_is_refused_by_name() {
        content_reader_script::test_game::enter();
        let set = set(&[(
            "interface/a.gfx",
            br#"spriteTypes = {
                corneredTileSpriteType = { name = "GFX_ok" texturefile = "a.dds" }
                corneredTileSpriteType = { name = "GFX_bad" texturefile = "a.dds"
                    size = { x = y y = 1 } } }"#,
        )]);
        assert!(set.contains("GFX_ok"));
        assert!(!set.contains("GFX_bad"));
        assert_eq!(set.refused.len(), 1, "{:?}", set.refused);
        assert!(set.refused[0].starts_with("interface/a.gfx: sprite \"GFX_bad\" is refused"));
    }

    #[test]
    fn compact_sprite_set_deduplicates_identical_loads() {
        content_reader_script::test_game::enter();
        let files = [(
            "interface/shared.gfx",
            br#"spriteTypes = {
                spriteType = { name = "GFX_alpha" texturefile = "gfx/a.dds" noOfFrames = 2 }
                spriteType = { name = "GFX_beta" texturefile = "gfx/b.dds" } }"# as &[u8],
        )];
        let first = set(&files);
        let second = set(&files);
        match (&first.sprites, &second.sprites) {
            (Declared::Compact(a), Declared::Compact(b)) => {
                assert!(Arc::ptr_eq(&a.0, &b.0), "identical compact sprite sets share one backing store");
            }
            _ => panic!("expected compact sprite set representation"),
        }
        assert_eq!(first.lookup("GFX_alpha").unwrap().frames, 2);
        assert_eq!(second.lookup("GFX_beta").unwrap().texture.as_deref(), Some("gfx/b.dds"));
    }
}

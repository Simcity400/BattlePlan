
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
    Lazy(Lazy),
}

#[derive(Clone, Copy)]
struct LazyEntry {
    name_off: u32,
    name_len: u32,
    files_off: u32,
    files_len: u16,
}

#[derive(Clone, Copy)]
struct ParsedEntry {
    name_off: u32,
    name_len: u32,
    val_off: u32,
    val_len: u32,
    is_err: bool,
}

struct ParsedGfxFile {
    source_file: Arc<str>,
    blob: Box<[u8]>,
    entries: Box<[ParsedEntry]>,
}

impl ParsedGfxFile {
    fn declared(&self, name: &str) -> Option<Result<(), String>> {
        let target = name.as_bytes();
        let idx = self
            .entries
            .binary_search_by(|e| {
                let start = e.name_off as usize;
                let end = start + e.name_len as usize;
                self.blob[start..end].cmp(target)
            })
            .ok()?;
        let e = self.entries[idx];
        if e.is_err {
            let val = &self.blob[e.val_off as usize..(e.val_off + e.val_len) as usize];
            let why = std::str::from_utf8(val).ok()?.to_owned();
            return Some(Err(why));
        }
        Some(Ok(()))
    }

    fn get(&self, name: &str) -> Option<Result<SpriteType, String>> {
        let target = name.as_bytes();
        let idx = self
            .entries
            .binary_search_by(|e| {
                let start = e.name_off as usize;
                let end = start + e.name_len as usize;
                self.blob[start..end].cmp(target)
            })
            .ok()?;
        let e = self.entries[idx];
        let val = &self.blob[e.val_off as usize..(e.val_off + e.val_len) as usize];
        if e.is_err {
            let why = std::str::from_utf8(val).ok()?.to_owned();
            return Some(Err(why));
        }
        let mut input = Input::new(val, 0);
        let has_tex = input.take(1).ok()?[0];
        let texture = if has_tex != 0 { Some(input.text().ok()?) } else { None };
        let frames = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?);
        let facts = sprites::decode_facts(input.bytes().ok()?).ok()?;
        Some(Ok(SpriteType {
            name: name.to_owned(),
            texture,
            frames,
            source_file: Arc::clone(&self.source_file),
            facts,
        }))
    }
}

enum LazyData {
    Owned {
        text: Box<[u8]>,
        entries: Box<[LazyEntry]>,
        file_indices: Box<[u16]>,
    },
    Mapped {
        bytes: Arc<Vec<u8>>,
        text_start: usize,
        text_len: usize,
        entries_start: usize,
        entry_count: usize,
        fi_start: usize,
        fi_count: usize,
    },
}

impl LazyData {
    #[inline]
    fn text(&self) -> &[u8] {
        match self {
            Self::Owned { text, .. } => text,
            Self::Mapped { bytes, text_start, text_len, .. } => &bytes[*text_start..*text_start + *text_len],
        }
    }

    #[inline]
    fn entry_count(&self) -> usize {
        match self {
            Self::Owned { entries, .. } => entries.len(),
            Self::Mapped { entry_count, .. } => *entry_count,
        }
    }

    #[inline]
    fn entry(&self, index: usize) -> LazyEntry {
        match self {
            Self::Owned { entries, .. } => entries[index],
            Self::Mapped { bytes, entries_start, .. } => {
                let off = *entries_start + index * 14;
                let chunk = &bytes[off..off + 14];
                LazyEntry {
                    name_off: u32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]),
                    name_len: u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]),
                    files_off: u32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]),
                    files_len: u16::from_le_bytes([chunk[12], chunk[13]]),
                }
            }
        }
    }

    #[inline]
    fn file_index(&self, at: usize) -> u16 {
        match self {
            Self::Owned { file_indices, .. } => file_indices[at],
            Self::Mapped { bytes, fi_start, .. } => {
                let off = *fi_start + at * 2;
                u16::from_le_bytes([bytes[off], bytes[off + 1]])
            }
        }
    }

    #[inline]
    fn fi_count(&self) -> usize {
        match self {
            Self::Owned { file_indices, .. } => file_indices.len(),
            Self::Mapped { fi_count, .. } => *fi_count,
        }
    }
}

struct LazyInner {
    layers: ResolvedLayers,
    tables: Option<content_reader_script::ExecutableTables>,
    order: Box<[Vec<u8>]>,
    clean_files: Box<[bool]>,
    data: LazyData,
    dynamic: OnceLock<Result<crate::gui::native::keywords::DynamicTokens, String>>,
    parsed: Box<[OnceLock<Result<Arc<ParsedGfxFile>, String>>]>,
    decoded: Box<[OnceLock<Box<[OnceLock<Option<Result<Box<SpriteType>, String>>>]>>]>,
}

#[derive(Clone)]
struct Lazy(Arc<LazyInner>);

fn is_ident_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_gfx_clean_plain(bytes: &[u8]) -> Result<(Vec<u8>, Vec<(u32, u32)>), (Vec<u8>, Vec<(u32, u32)>, usize)> {
    let bom_len = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) { 3 } else { 0 };
    let body = &bytes[bom_len..];
    if !body.is_ascii() && std::str::from_utf8(body).is_err() {
        return Err((Vec::new(), Vec::new(), 0));
    }
    let len = body.len();
    let mut i = 0usize;
    let skip_ws = |i: &mut usize| {
        while *i < len {
            let b = body[*i];
            if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
                *i += 1;
            } else if b == b'#' {
                while *i < len && body[*i] != b'\n' {
                    *i += 1;
                }
            } else {
                break;
            }
        }
    };
    let read_word = |i: &mut usize| -> Option<&[u8]> {
        let start = *i;
        while *i < len && is_ident_byte(body[*i]) {
            *i += 1;
        }
        (*i > start).then_some(&body[start..*i])
    };
    let read_scalar = |i: &mut usize| -> Option<&[u8]> {
        if *i >= len {
            return None;
        }
        if body[*i] == b'"' {
            *i += 1;
            let start = *i;
            while *i < len {
                let c = body[*i];
                if c == b'\\' {
                    return None;
                }
                if c == b'"' {
                    let s = &body[start..*i];
                    *i += 1;
                    return Some(s);
                }
                *i += 1;
            }
            None
        } else {
            let start = *i;
            while *i < len && !matches!(body[*i], b' ' | b'\t' | b'\r' | b'\n' | b'#' | b'{' | b'}' | b'=') {
                if body[*i] == b'@' {
                    return None;
                }
                *i += 1;
            }
            (*i > start).then_some(&body[start..*i])
        }
    };
    let mut slab = Vec::with_capacity(body.len() / 8);
    let mut spans: Vec<(u32, u32)> = Vec::with_capacity(body.len() / 128);
    loop {
        skip_ws(&mut i);
        if i >= len {
            break;
        }
        let top_start = i;
        let Some(top) = read_word(&mut i) else {
            return Err((slab, spans, bom_len + top_start));
        };
        if !top.eq_ignore_ascii_case(b"spriteTypes") {
            return Err((slab, spans, bom_len + top_start));
        }
        skip_ws(&mut i);
        if i >= len || body[i] != b'=' {
            return Err((slab, spans, bom_len + top_start));
        }
        i += 1;
        skip_ws(&mut i);
        if i >= len || body[i] != b'{' {
            return Err((slab, spans, bom_len + top_start));
        }
        i += 1;
        loop {
            skip_ws(&mut i);
            if i >= len {
                return Err((slab, spans, bom_len + i));
            }
            if body[i] == b'}' {
                i += 1;
                break;
            }
            let entry_start = i;
            let Some(kind) = read_word(&mut i) else {
                return Err((slab, spans, bom_len + entry_start));
            };
            let is_animated = kind.len() == 23 && kind.eq_ignore_ascii_case(b"frameAnimatedSpriteType");
            if !is_animated && !(kind.len() == 10 && kind.eq_ignore_ascii_case(b"spriteType")) {
                return Err((slab, spans, bom_len + entry_start));
            }
            skip_ws(&mut i);
            if i >= len || body[i] != b'=' {
                return Err((slab, spans, bom_len + entry_start));
            }
            i += 1;
            skip_ws(&mut i);
            if i >= len || body[i] != b'{' {
                return Err((slab, spans, bom_len + entry_start));
            }
            i += 1;
            let mut sprite_name: Option<&[u8]> = None;
            loop {
                skip_ws(&mut i);
                if i >= len {
                    return Err((slab, spans, bom_len + entry_start));
                }
                if body[i] == b'}' {
                    i += 1;
                    break;
                }
                let Some(key) = read_word(&mut i) else {
                    return Err((slab, spans, bom_len + entry_start));
                };
                skip_ws(&mut i);
                if i >= len || body[i] != b'=' {
                    return Err((slab, spans, bom_len + entry_start));
                }
                i += 1;
                skip_ws(&mut i);
                if i >= len || body[i] == b'{' {
                    return Err((slab, spans, bom_len + entry_start));
                }
                let Some(val) = read_scalar(&mut i) else {
                    return Err((slab, spans, bom_len + entry_start));
                };
                match key.len() {
                    4 if key.eq_ignore_ascii_case(b"name") => {
                        sprite_name = Some(val);
                    }
                    6 if key.eq_ignore_ascii_case(b"flip_u") => {}
                    7 if is_animated && key.eq_ignore_ascii_case(b"looping") => {}
                    8 if key.eq_ignore_ascii_case(b"loadtype") => {}
                    10 if key.eq_ignore_ascii_case(b"noOfFrames") => {
                        let Ok(s) = std::str::from_utf8(val) else {
                            return Err((slab, spans, bom_len + entry_start));
                        };
                        let Ok(parsed) = s.parse::<i32>() else {
                            return Err((slab, spans, bom_len + entry_start));
                        };
                        if parsed < 0 {
                            return Err((slab, spans, bom_len + entry_start));
                        }
                    }
                    10 if key.eq_ignore_ascii_case(b"norefcount")
                        || key.eq_ignore_ascii_case(b"effectfile")
                        || key.eq_ignore_ascii_case(b"clicksound") => {}
                    11 if key.eq_ignore_ascii_case(b"texturefile") => {}
                    12 if is_animated && key.eq_ignore_ascii_case(b"play_on_show") => {}
                    13 if key.eq_ignore_ascii_case(b"can_be_lowres")
                        || (is_animated && key.eq_ignore_ascii_case(b"pause_on_loop")) => {}
                    16 if key.eq_ignore_ascii_case(b"legacy_lazy_load") => {}
                    17 if key.eq_ignore_ascii_case(b"transparencecheck")
                        || key.eq_ignore_ascii_case(b"alwaystransparent")
                        || key.eq_ignore_ascii_case(b"generate_mip_maps") => {}
                    18 if key.eq_ignore_ascii_case(b"allwaystransparent")
                        || (is_animated
                            && (key.eq_ignore_ascii_case(b"animation_rate_fps")
                                || key.eq_ignore_ascii_case(b"animation_rate_spf"))) => {}
                    20 if key.eq_ignore_ascii_case(b"defaultanimationtime") => {}
                    _ => return Err((slab, spans, bom_len + entry_start)),
                }
            }
            if let Some(name) = sprite_name
                && !name.is_empty()
            {
                let Ok(off) = u32::try_from(slab.len()) else {
                    return Err((slab, spans, bom_len + entry_start));
                };
                let Ok(nlen) = u32::try_from(name.len()) else {
                    return Err((slab, spans, bom_len + entry_start));
                };
                slab.extend_from_slice(name);
                spans.push((off, nlen));
            }
        }
    }
    Ok((slab, spans))
}

fn scan_gfx_file(bytes: &[u8]) -> (Vec<u8>, Vec<(u32, u32)>, bool) {
    if bytes.contains(&b'@') {
        let read = sprites::read_sprites_with(bytes, &Default::default());
        let mut slab = Vec::new();
        let mut spans = Vec::new();
        for facts in &read.sprites {
            if !facts.name.is_empty()
                && std::str::from_utf8(&facts.name).is_ok()
                && let (Ok(off), Ok(len)) =
                    (u32::try_from(slab.len()), u32::try_from(facts.name.len()))
            {
                slab.extend_from_slice(&facts.name);
                spans.push((off, len));
            }
        }
        return (slab, spans, false);
    }
    match scan_gfx_clean_plain(bytes) {
        Ok((slab, spans)) => (slab, spans, true),
        Err((slab, spans, resume_from)) => {
            let (slab, spans) = scan_gfx_candidate_names_flat_from(bytes, resume_from, slab, spans);
            (slab, spans, false)
        }
    }
}

fn scan_gfx_candidate_names_flat_from(
    bytes: &[u8],
    start_at: usize,
    mut slab: Vec<u8>,
    mut spans: Vec<(u32, u32)>,
) -> (Vec<u8>, Vec<(u32, u32)>) {
    if slab.capacity() == 0 {
        slab.reserve(bytes.len() / 8);
    }
    if spans.capacity() == 0 {
        spans.reserve(bytes.len() / 128);
    }
    let len = bytes.len();
    let mut i = start_at;
    while i < len {
        let b = bytes[i];
        if b == b'#' {
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'"' {
            i += 1;
            while i < len {
                let c = bytes[i];
                if c == b'\\' && i + 1 < len {
                    i += 2;
                    continue;
                }
                if c == b'"' {
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if (b == b'n' || b == b'N')
            && i + 4 <= len
            && (i == 0 || !is_ident_byte(bytes[i - 1]))
            && (bytes[i + 1] == b'a' || bytes[i + 1] == b'A')
            && (bytes[i + 2] == b'm' || bytes[i + 2] == b'M')
            && (bytes[i + 3] == b'e' || bytes[i + 3] == b'E')
            && (i + 4 == len || !is_ident_byte(bytes[i + 4]))
        {
            let mut j = i + 4;
            while j < len && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
                j += 1;
            }
            if j < len && bytes[j] == b'=' {
                j += 1;
                while j < len && matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n') {
                    j += 1;
                }
                if j < len {
                    if bytes[j] == b'"' {
                        let start = j + 1;
                        j = start;
                        let mut escaped = false;
                        while j < len {
                            let c = bytes[j];
                            if c == b'\\' && j + 1 < len {
                                escaped = true;
                                j += 2;
                                continue;
                            }
                            if c == b'"' {
                                break;
                            }
                            j += 1;
                        }
                        if j > start {
                            let off = slab.len();
                            if escaped {
                                let mut k = start;
                                while k < j {
                                    if bytes[k] == b'\\' && k + 1 < j {
                                        slab.push(bytes[k + 1]);
                                        k += 2;
                                    } else {
                                        slab.push(bytes[k]);
                                        k += 1;
                                    }
                                }
                            } else {
                                slab.extend_from_slice(&bytes[start..j]);
                            }
                            let nlen = slab.len() - off;
                            if std::str::from_utf8(&slab[off..off + nlen]).is_ok()
                                && let (Ok(o), Ok(l)) = (u32::try_from(off), u32::try_from(nlen))
                            {
                                spans.push((o, l));
                            } else {
                                slab.truncate(off);
                            }
                        }
                        if j < len && bytes[j] == b'"' {
                            j += 1;
                        }
                        i = j;
                        continue;
                    } else {
                        let start = j;
                        while j < len
                            && !matches!(bytes[j], b' ' | b'\t' | b'\r' | b'\n' | b'#' | b'{' | b'}' | b'=')
                        {
                            j += 1;
                        }
                        if j > start && std::str::from_utf8(&bytes[start..j]).is_ok() {
                            let off = slab.len();
                            slab.extend_from_slice(&bytes[start..j]);
                            if let (Ok(o), Ok(l)) = (u32::try_from(off), u32::try_from(j - start)) {
                                spans.push((o, l));
                            } else {
                                slab.truncate(off);
                            }
                        }
                        i = j;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    (slab, spans)
}

fn encode_parsed_gfx_file(file: &ParsedGfxFile) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(file.source_file.len() + file.entries.len() * 17 + file.blob.len() + 32);
    put_bytes(&mut out, file.source_file.as_bytes());
    out.extend((file.entries.len() as u64).to_le_bytes());
    for e in &file.entries {
        out.extend(e.name_off.to_le_bytes());
        out.extend(e.name_len.to_le_bytes());
        out.extend(e.val_off.to_le_bytes());
        out.extend(e.val_len.to_le_bytes());
        out.push(u8::from(e.is_err));
    }
    out.extend((file.blob.len() as u64).to_le_bytes());
    out.extend_from_slice(&file.blob);
    Some(out)
}

fn decode_parsed_gfx_file(bytes: &[u8]) -> Option<Arc<ParsedGfxFile>> {
    let mut input = Input::new(bytes, 0);
    let source_file: Arc<str> = Arc::from(input.text().ok()?);
    let count = usize::try_from(input.u64().ok()?).ok()?;
    let raw_entries = input.take(count.checked_mul(17)?).ok()?;
    let mut entries = Vec::with_capacity(count);
    for chunk in raw_entries.chunks_exact(17) {
        entries.push(ParsedEntry {
            name_off: u32::from_le_bytes(chunk[0..4].try_into().ok()?),
            name_len: u32::from_le_bytes(chunk[4..8].try_into().ok()?),
            val_off: u32::from_le_bytes(chunk[8..12].try_into().ok()?),
            val_len: u32::from_le_bytes(chunk[12..16].try_into().ok()?),
            is_err: chunk[16] != 0,
        });
    }
    let blob_len = usize::try_from(input.u64().ok()?).ok()?;
    let blob = input.take(blob_len).ok()?.to_vec().into_boxed_slice();
    if input.at() != bytes.len() {
        return None;
    }
    for e in &entries {
        let name_end = (e.name_off as usize).checked_add(e.name_len as usize)?;
        let val_end = (e.val_off as usize).checked_add(e.val_len as usize)?;
        if name_end > blob.len() || val_end > blob.len() {
            return None;
        }
    }
    Some(Arc::new(ParsedGfxFile {
        source_file,
        blob,
        entries: entries.into_boxed_slice(),
    }))
}

impl LazyInner {
    fn entry_name(&self, index: usize) -> &str {
        let e = self.data.entry(index);
        let start = e.name_off as usize;
        let end = start + e.name_len as usize;
        std::str::from_utf8(&self.data.text()[start..end]).unwrap_or_default()
    }

    fn find(&self, name: &str) -> Option<usize> {
        let target = name.as_bytes();
        let text = self.data.text();
        let mut lo = 0usize;
        let mut hi = self.data.entry_count();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let e = self.data.entry(mid);
            let start = e.name_off as usize;
            let end = start + e.name_len as usize;
            match text[start..end].cmp(target) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => return Some(mid),
            }
        }
        None
    }

    fn parse_file(&self, file_idx: usize) -> Result<Arc<ParsedGfxFile>, String> {
        let slot = self.parsed.get(file_idx).ok_or_else(|| "sprite file index out of bounds".to_owned())?;
        slot.get_or_init(|| {
            let file_path = &self.order[file_idx];
            let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
            hasher.update_str("lazy_gfx_file/v2");
            hasher.update_fixed(&self.layers.context_digest());
            hasher.update_bytes(file_path);
            let key = hasher.finish();
            let cache_name = format!("lazy_file_{file_idx:04}");
            if let Some(hit) = self.layers.cached_entry("gfx", &cache_name, 2, key, |bytes, at| {
                decode_parsed_gfx_file(&bytes[at..])
            }) {
                return Ok(hit);
            }
            let (built_res, witnesses) = self.layers.witnessed(|layers| -> Result<Arc<ParsedGfxFile>, String> {
                let (path, file) = content_reader_script::scope_tables(self.tables.clone(), || {
                    let dynamic = self
                        .dynamic
                        .get_or_init(|| sprites::read_dynamic_tokens(layers).map_err(|e| e.to_string()))
                        .as_ref()
                        .map_err(Clone::clone)?;
                    sprites::read_one_layer_direct(layers, file_path, dynamic)
                        .map_err(|e| e.to_string())
                })?;
                let source_file: Arc<str> = Arc::from(path.as_str());
                let mut winners: HashMap<String, usize> = HashMap::with_capacity(file.sprites.len());
                let mut validated: Vec<Option<(String, Result<(Option<String>, u32, sprites::SpriteFacts), String>)>> =
                    Vec::with_capacity(file.sprites.len());
                for facts in file.sprites {
                    match validate_sprite_facts(&facts) {
                        Ok((name, texture, frames)) => {
                            let name_owned = name.to_owned();
                            let tex_owned = texture.map(std::borrow::Cow::into_owned);
                            let idx = validated.len();
                            if let Some(prev) = winners.insert(name_owned.clone(), idx) {
                                validated[prev] = None;
                            }
                            validated.push(Some((name_owned, Ok((tex_owned, frames, facts)))));
                        }
                        Err(reason) => {
                            if let Ok(name) = std::str::from_utf8(&facts.name) {
                                let name_owned = name.to_owned();
                                let idx = validated.len();
                                if let Some(prev) = winners.insert(name_owned.clone(), idx) {
                                    validated[prev] = None;
                                }
                                validated.push(Some((name_owned, Err(format!("{path}: {reason}")))));
                            }
                        }
                    }
                }
                let mut kept: Vec<_> = validated.into_iter().flatten().collect();
                kept.sort_unstable_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
                let mut blob: Vec<u8> = Vec::with_capacity(kept.len() * 96);
                let mut entries: Vec<ParsedEntry> = Vec::with_capacity(kept.len());
                for (name, res) in kept {
                    let Ok(name_off) = u32::try_from(blob.len()) else { break };
                    let Ok(name_len) = u32::try_from(name.len()) else { continue };
                    blob.extend_from_slice(name.as_bytes());
                    let Ok(val_off) = u32::try_from(blob.len()) else { break };
                    let is_err = match res {
                        Ok((texture, frames, facts)) => {
                            match &texture {
                                Some(tex) => {
                                    blob.push(1);
                                    put_bytes(&mut blob, tex.as_bytes());
                                }
                                None => blob.push(0),
                            }
                            blob.extend(frames.to_le_bytes());
                            let encoded = sprites::encode_facts(&facts)?;
                            put_bytes(&mut blob, &encoded);
                            false
                        }
                        Err(why) => {
                            blob.extend_from_slice(why.as_bytes());
                            true
                        }
                    };
                    let Ok(val_len) = u32::try_from(blob.len() - val_off as usize) else { break };
                    entries.push(ParsedEntry { name_off, name_len, val_off, val_len, is_err });
                }
                Ok(Arc::new(ParsedGfxFile {
                    source_file,
                    blob: blob.into_boxed_slice(),
                    entries: entries.into_boxed_slice(),
                }))
            });
            let built = built_res?;
            if let Some(cache_path) = self.layers.cache_entry_path("gfx", &cache_name)
                && let Some(payload) = encode_parsed_gfx_file(&built)
            {
                content_reader_layers::disk_cache::write_witnessed(cache_path, 2, key, &witnesses, &payload);
            }
            Ok(built)
        })
        .clone()
    }

    fn resolve_index(&self, index: usize) -> &Option<Result<Box<SpriteType>, String>> {
        let chunk_idx = index / DECODE_CHUNK;
        let offset = index % DECODE_CHUNK;
        let chunk = self.decoded[chunk_idx].get_or_init(|| {
            let chunk_start = chunk_idx * DECODE_CHUNK;
            let len = (self.data.entry_count() - chunk_start).min(DECODE_CHUNK);
            (0..len).map(|_| OnceLock::new()).collect()
        });
        chunk[offset].get_or_init(|| {
            let e = self.data.entry(index);
            let name = self.entry_name(index);
            let f_start = e.files_off as usize;
            let f_end = f_start + e.files_len as usize;
            for fi in (f_start..f_end).rev() {
                let file_u16 = self.data.file_index(fi);
                let parsed = match self.parse_file(file_u16 as usize) {
                    Ok(p) => p,
                    Err(why) => return Some(Err(why)),
                };
                if let Some(res) = parsed.get(name) {
                    return Some(match res {
                        Ok(sprite) => Ok(Box::new(sprite)),
                        Err(reason) => Err(format!("sprite {name} is refused: {reason}")),
                    });
                }
            }
            None
        })
    }

    fn get(&self, name: &str) -> Option<Result<&SpriteType, String>> {
        let idx = self.find(name)?;
        match self.resolve_index(idx) {
            Some(Ok(sprite)) => Some(Ok(sprite.as_ref())),
            Some(Err(why)) => Some(Err(why.clone())),
            None => None,
        }
    }

    fn refusal(&self, name: &str) -> Option<String> {
        let idx = self.find(name)?;
        match self.resolve_index(idx) {
            Some(Err(why)) => Some(why.clone()),
            _ => None,
        }
    }

    fn declared(&self, name: &str) -> Result<bool, String> {
        let Some(index) = self.find(name) else {
            return Ok(false);
        };
        let e = self.data.entry(index);
        let f_start = e.files_off as usize;
        let f_end = f_start + e.files_len as usize;
        for fi in (f_start..f_end).rev() {
            let file_u16 = self.data.file_index(fi);
            if self.clean_files.get(file_u16 as usize).copied().unwrap_or(false) {
                return Ok(true);
            }
            let parsed = self.parse_file(file_u16 as usize)?;
            if let Some(res) = parsed.declared(name) {
                return match res {
                    Ok(()) => Ok(true),
                    Err(reason) => Err(format!("sprite {name} is refused: {reason}")),
                };
            }
        }
        Ok(false)
    }
}

fn encode_lazy_index(inner: &LazyInner) -> Option<Vec<u8>> {
    let order_bytes: usize = inner.order.iter().map(|p| 4 + p.len()).sum();
    let text = inner.data.text();
    let entry_count = inner.data.entry_count();
    let fi_count = inner.data.fi_count();
    let mut out = Vec::with_capacity(
        order_bytes + text.len() + entry_count * 14 + fi_count * 2 + inner.clean_files.len() + 40,
    );
    out.extend((inner.order.len() as u64).to_le_bytes());
    for path in &inner.order {
        out.extend((path.len() as u32).to_le_bytes());
        out.extend_from_slice(path);
    }
    for &clean in &inner.clean_files {
        out.push(u8::from(clean));
    }
    out.extend((text.len() as u64).to_le_bytes());
    out.extend_from_slice(text);
    out.extend((entry_count as u64).to_le_bytes());
    for idx in 0..entry_count {
        let e = inner.data.entry(idx);
        out.extend(e.name_off.to_le_bytes());
        out.extend(e.name_len.to_le_bytes());
        out.extend(e.files_off.to_le_bytes());
        out.extend(e.files_len.to_le_bytes());
    }
    out.extend((fi_count as u64).to_le_bytes());
    for idx in 0..fi_count {
        out.extend(inner.data.file_index(idx).to_le_bytes());
    }
    Some(out)
}

fn decode_lazy_index(bytes: &Arc<Vec<u8>>, at: usize) -> Option<(Box<[Vec<u8>]>, Box<[bool]>, LazyData)> {
    let slice = bytes.get(at..)?;
    let mut input = Input::new(slice, 0);
    let order_len = usize::try_from(input.u64().ok()?).ok()?;
    let mut order = Vec::with_capacity(order_len);
    for _ in 0..order_len {
        let len = u32::from_le_bytes(input.take(4).ok()?.try_into().ok()?) as usize;
        order.push(input.take(len).ok()?.to_vec());
    }
    let clean_raw = input.take(order_len).ok()?;
    let clean_files: Box<[bool]> = clean_raw.iter().map(|&b| b != 0).collect();
    let text_len = usize::try_from(input.u64().ok()?).ok()?;
    let text_start = at.checked_add(input.at())?;
    let _ = input.take(text_len).ok()?;
    let entry_count = usize::try_from(input.u64().ok()?).ok()?;
    let entries_start = at.checked_add(input.at())?;
    let _ = input.take(entry_count.checked_mul(14)?).ok()?;
    let fi_count = usize::try_from(input.u64().ok()?).ok()?;
    let fi_start = at.checked_add(input.at())?;
    let _ = input.take(fi_count.checked_mul(2)?).ok()?;
    if input.at() != slice.len() {
        return None;
    }
    Some((
        order.into_boxed_slice(),
        clean_files,
        LazyData::Mapped {
            bytes: Arc::clone(bytes),
            text_start,
            text_len,
            entries_start,
            entry_count,
            fi_start,
            fi_count,
        },
    ))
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
            Self::Lazy(lazy) => lazy.0.data.entry_count(),
        }
    }

    fn contains(&self, name: &str) -> bool {
        match self {
            Self::Read(sprites) => find_sprite(sprites, name).is_some(),
            Self::Compact(compact) => compact.find(name).is_some(),
            Self::Kept(kept) => kept.table.find(name.as_bytes()).is_some(),
            Self::Lazy(lazy) => matches!(lazy.0.get(name), Some(Ok(_))),
        }
    }

    fn get(&self, name: &str) -> Option<Result<&SpriteType, String>> {
        match self {
            Self::Read(sprites) => find_sprite(sprites, name).map(Ok),
            Self::Compact(compact) => compact.find(name).map(|idx| Ok(compact.get_index(idx))),
            Self::Kept(kept) => Some(kept.decoded(kept.table.find(name.as_bytes())?)),
            Self::Lazy(lazy) => lazy.0.get(name),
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
            Self::Lazy(lazy) => Box::new(
                (0..lazy.0.data.entry_count())
                    .filter_map(move |index| match lazy.0.resolve_index(index) {
                        Some(Ok(sprite)) => Some((&sprite.name, sprite.as_ref())),
                        _ => None,
                    }),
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
        if let Some(why) = self.refusal(name) {
            return Err(why);
        }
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
            None => self.missed(name).map_or(Ok(None), Err),
        }
    }

    pub fn declared(&self, name: &str) -> Result<bool, String> {
        if let Some(why) = self.withheld(name) {
            return Err(why);
        }
        let declared = match &self.sprites {
            Declared::Lazy(lazy) => lazy.0.declared(name)?,
            _ => self.find(name)?.is_some(),
        };
        match self.missed(name) {
            Some(why) if !declared => Err(why),
            _ => Ok(declared),
        }
    }

    pub fn refusal(&self, name: &str) -> Option<String> {
        if let Some(why) = self.withheld(name) {
            return Some(why);
        }
        if let Declared::Lazy(lazy) = &self.sprites
            && let Some(why) = lazy.0.refusal(name)
        {
            return Some(why);
        }
        if !self.sprites.contains(name) {
            return self.missed(name);
        }
        None
    }

    pub fn misses(&self) -> Option<&str> {
        self.refused_names.get(MISSES).map(String::as_str)
    }

    fn missed(&self, name: &str) -> Option<String> {
        self.refused_names.get(MISSES).map(|why| format!("sprite {name} is not recorded: {why}"))
    }

    fn withheld(&self, name: &str) -> Option<String> {
        self.refused_names
            .get(name)
            .or_else(|| self.refused_names.get(&name.to_ascii_lowercase()))
            .map(|reason| format!("sprite {name} is refused: {reason}"))
    }

    pub fn following(mut self, layers: &ResolvedLayers) -> Self {
        let reach = layers.unproven_reach();
        if !reach.is_empty() {
            self.withhold(&reach.catalogue(SPRITE_FOLDERS));
        }
        self
    }

    pub fn withhold(&mut self, catalogue: &content_reader_layers::content::reach::Catalogue) {
        if catalogue.is_clear() {
            return;
        }
        let names: Vec<String> = self.sprites.iter().map(|(name, _)| name.clone()).collect();
        for name in names {
            if let Err(why) = catalogue.key(&name) {
                self.refused_names.insert(name, why);
            }
        }
        for (key, why) in catalogue.keys() {
            self.refused_names.entry(key.clone()).or_insert_with(|| format!("{key} is withheld: {why}"));
        }
        if let Err(why) = catalogue.miss() {
            self.refused_names.insert(MISSES.to_owned(), why);
        }
    }

    pub fn contains(&self, name: &str) -> bool {
        self.sprites.contains(name)
    }

    pub fn refused_names(&self) -> impl Iterator<Item = (&String, &String)> {
        self.refused_names.iter()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &SpriteType)> {
        self.sprites.iter().filter(|(name, _)| !self.refused_names.contains_key(name.as_str()) && !self.refused_names.contains_key(&name.to_ascii_lowercase()))
    }
}

pub const SPRITE_FOLDERS: &[&str] = &["interface", "gfx"];

const MISSES: &str = "\0what a replaced file dropped";

pub fn read(layers: &ResolvedLayers) -> std::io::Result<SpriteSet> {
    let cached = layers.product("sprite set", 1, &[], |layers| {
        Ok(SpriteSet::new(&sprites::read_layers_direct(layers)?))
    })?;
    Ok((*cached).clone().following(layers))
}

pub fn read_lazy(layers: &ResolvedLayers) -> std::io::Result<SpriteSet> {
    if !layers.all_carried() {
        return read(layers);
    }
    let cached = layers.product("sprite set lazy", 1, &[], |layers| {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("lazy_sprite_index/v4");
        hasher.update_fixed(&layers.recorded_cache_digest());
        let key = hasher.finish();
        let cache_path = layers.cache_entry_path_for("gfx", "lazy_sprites", key);
        if let Some(ref path) = cache_path
            && let Some((order, clean_files, data)) =
                layers.cached_entry_at(path, 4, key, |bytes, at| {
                    decode_lazy_index(bytes, at)
                })
        {
            let entry_count = data.entry_count();
            let chunks = entry_count.div_ceil(DECODE_CHUNK);
            let decoded = (0..chunks).map(|_| OnceLock::new()).collect();
            let parsed = (0..order.len()).map(|_| OnceLock::new()).collect();
            let inner = Arc::new(LazyInner {
                layers: layers.clone(),
                tables: content_reader_script::current_tables(),
                order,
                clean_files,
                data,
                dynamic: OnceLock::new(),
                parsed,
                decoded,
            });
            return Ok(SpriteSet {
                sprites: Declared::Lazy(Lazy(inner)),
                refused_names: BTreeMap::new(),
                refused: Vec::new(),
            });
        }
        let order = sprites::gfx_order(layers)?;
        if order.len() > u16::MAX as usize {
            return Ok(SpriteSet::new(&sprites::read_layers_direct(layers)?));
        }
        let (per_file, witnesses) = if cache_path.is_some() {
            let (scanned_res, witnesses) = layers.witnessed(|layers| {
                layers.scan_paths(&order, scan_gfx_file)
            });
            (scanned_res?, Some(witnesses))
        } else {
            (layers.scan_paths(&order, scan_gfx_file)?, None)
        };
        let total_slab: usize = per_file.iter().map(|(s, _, _)| s.len()).sum();
        let total_spans: usize = per_file.iter().map(|(_, sp, _)| sp.len()).sum();
        let mut clean_files = Vec::with_capacity(per_file.len());
        let mut raw_text = Vec::with_capacity(total_slab);
        let mut all: Vec<(u64, u64, u32, u32, u16)> = Vec::with_capacity(total_spans);
        let pack_u64 = |bytes: &[u8]| -> u64 {
            let mut buf = [0u8; 8];
            let n = bytes.len().min(8);
            buf[..n].copy_from_slice(&bytes[..n]);
            u64::from_be_bytes(buf)
        };
        for (file_idx, (slab, spans, clean)) in per_file.into_iter().enumerate() {
            clean_files.push(clean);
            let f = file_idx as u16;
            let base = raw_text.len();
            let Ok(base32) = u32::try_from(base) else { break };
            raw_text.extend_from_slice(&slab);
            for (off, nlen) in spans {
                if let Some(abs) = base32.checked_add(off) {
                    let s = &raw_text[abs as usize..(abs + nlen) as usize];
                    let p0 = pack_u64(s);
                    let p1 = if s.len() > 8 { pack_u64(&s[8..]) } else { 0 };
                    all.push((p0, p1, abs, nlen, f));
                }
            }
        }
        const GFX_PREFIX: u64 = u64::from_be_bytes(*b"GFX_\0\0\0\0");
        const GFX_MASK: u64 = 0xFFFF_FFFF_0000_0000;
        let cmp_item = |a: &(u64, u64, u32, u32, u16), b: &(u64, u64, u32, u32, u16)| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| {
                    let sa = &raw_text[a.2 as usize..(a.2 + a.3) as usize];
                    let sb = &raw_text[b.2 as usize..(b.2 + b.3) as usize];
                    sa.cmp(sb)
                })
                .then(a.4.cmp(&b.4))
        };
        if all.len() >= 1024 {
            let mut buckets: Vec<Vec<(u64, u64, u32, u32, u16)>> = (0..258).map(|_| Vec::new()).collect();
            for item in all.drain(..) {
                let top = item.0 & GFX_MASK;
                let b = if top < GFX_PREFIX {
                    0
                } else if top > GFX_PREFIX {
                    257
                } else {
                    1 + (((item.0 >> 24) & 0xFF) as usize)
                };
                buckets[b].push(item);
            }
            let non_empty: Vec<usize> = buckets
                .iter()
                .enumerate()
                .filter(|(_, v)| v.len() > 1)
                .map(|(i, _)| i)
                .collect();
            let raw_ref = &raw_text;
            let mut non_empty_vecs: Vec<(usize, Vec<(u64, u64, u32, u32, u16)>)> = non_empty
                .into_iter()
                .map(|idx| (idx, std::mem::take(&mut buckets[idx])))
                .collect();
            let slots: Vec<std::sync::Mutex<Vec<(u64, u64, u32, u32, u16)>>> = non_empty_vecs
                .iter_mut()
                .map(|(_, v)| std::sync::Mutex::new(std::mem::take(v)))
                .collect();
            let slot_indices: Vec<usize> = (0..slots.len()).collect();
            content_reader_layers::parallel::map(&slot_indices, |&i| {
                let mut v = slots[i].lock().unwrap_or_else(|e| e.into_inner());
                v.sort_unstable_by(|a, b| {
                    a.0.cmp(&b.0)
                        .then_with(|| a.1.cmp(&b.1))
                        .then_with(|| {
                            let sa = &raw_ref[a.2 as usize..(a.2 + a.3) as usize];
                            let sb = &raw_ref[b.2 as usize..(b.2 + b.3) as usize];
                            sa.cmp(sb)
                        })
                        .then(a.4.cmp(&b.4))
                });
            });
            for ((idx, _), slot) in non_empty_vecs.into_iter().zip(slots) {
                buckets[idx] = slot.into_inner().unwrap_or_else(|e| e.into_inner());
            }
            for b in buckets {
                all.extend(b);
            }
        } else {
            all.sort_unstable_by(cmp_item);
        }
        let mut text = Vec::with_capacity(total_slab);
        let mut entries = Vec::with_capacity(all.len());
        let mut file_indices = Vec::with_capacity(all.len());
        let mut i = 0usize;
        while i < all.len() {
            let (p0, p1, off, nlen, first_f) = all[i];
            let name = &raw_text[off as usize..(off + nlen) as usize];
            let mut end = i + 1;
            while end < all.len() {
                let (e_p0, e_p1, e_off, e_len, _) = all[end];
                if e_p0 != p0 || e_p1 != p1 || e_len != nlen {
                    break;
                }
                if &raw_text[e_off as usize..(e_off + e_len) as usize] != name {
                    break;
                }
                end += 1;
            }
            let Ok(name_off) = u32::try_from(text.len()) else { break };
            let Ok(files_off) = u32::try_from(file_indices.len()) else { break };
            text.extend_from_slice(name);
            let mut last_f = first_f;
            file_indices.push(first_f);
            let mut count = 1u16;
            for item in &all[i + 1..end] {
                if item.4 != last_f {
                    last_f = item.4;
                    if count == u16::MAX {
                        break;
                    }
                    file_indices.push(item.4);
                    count += 1;
                }
            }
            entries.push(LazyEntry { name_off, name_len: nlen, files_off, files_len: count });
            i = end;
        }
        let chunks = entries.len().div_ceil(DECODE_CHUNK);
        let decoded = (0..chunks).map(|_| OnceLock::new()).collect();
        let parsed = (0..order.len()).map(|_| OnceLock::new()).collect();
        let inner = Arc::new(LazyInner {
            layers: layers.clone(),
            tables: content_reader_script::current_tables(),
            order: order.into_boxed_slice(),
            clean_files: clean_files.into_boxed_slice(),
            data: LazyData::Owned {
                text: text.into_boxed_slice(),
                entries: entries.into_boxed_slice(),
                file_indices: file_indices.into_boxed_slice(),
            },
            dynamic: OnceLock::new(),
            parsed,
            decoded,
        });
        if let (Some(cache_path), Some(witnesses)) = (cache_path, witnesses) {
            let inner_for_write = Arc::clone(&inner);
            content_reader_layers::disk_cache::write_witnessed_lazy(
                cache_path,
                4,
                key,
                witnesses,
                move || encode_lazy_index(&inner_for_write),
            );
        }
        Ok(SpriteSet {
            sprites: Declared::Lazy(Lazy(inner)),
            refused_names: BTreeMap::new(),
            refused: Vec::new(),
        })
    })?;
    Ok((*cached).clone().following(layers))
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

#[cfg(test)]
mod withheld_tests {
    use content_reader_layers::content::{ArtFileSource, LayerRole, ResolveOptions, facts, fixtures::folder_of, playback};
    use replay_identity::{Identity, Mod, Roster, Verification};
    use std::sync::Arc;

    #[test]
    fn a_sprite_or_art_a_mod_the_game_did_not_prove_could_override_draws_the_named_placeholder() {
        content_reader_script::test_game::enter();
        let root = std::env::temp_dir().join(format!("gfx_unproven_sprites_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let mut vanilla = folder_of("vanilla", &root.join("vanilla"), &[(
            "interface/base.gfx",
            b"spriteTypes = { spriteType = { name = \"GFX_base\" texturefile = \"gfx/interface/base.dds\" } spriteType = { name = \"GFX_shared\" texturefile = \"gfx/interface/shared.dds\" } }",
        )]);
        vanilla.role = LayerRole::Vanilla;
        let mut utility = folder_of("utility", &root.join("utility"), &[
            ("interface/utility.gfx", b"spriteTypes = { spriteType = { name = \"GFX_shared\" texturefile = \"gfx/interface/utility.dds\" } }"),
            ("gfx/interface/base.dds", b"utility art"),
        ]);
        utility.role = LayerRole::Mod;
        let mut identity = Identity {
            game_version: "synthetic".into(),
            exe_hash: [6; 32],
            exe_size: 1,
            vanilla_hash: [7; 32],
            dlc: Vec::new(),
            mods: vec![Mod { id: "utility".into(), display_name: "Utility".into(), declared_version: String::new(), hash: [8; 32] }],
            coverage_policy: replay_identity::COVERAGE_POLICY_VERSION,
            language: "l_english".into(),
            recorder_version: "test".into(),
            collector_hash: [0; 32],
            verification: Verification::Unchecked,
        };
        let layers = content_reader_layers::ResolvedLayers::from_test_layers(vec![vanilla, utility]).unwrap();
        let source = facts::Source { layers: &layers, withheld: Default::default(), loaded: Default::default() };
        let cache = root.join("cache");
        let (bytes, stats) = facts::write(&source, &identity, Err("none".to_owned()), &cache, &|| false, |_| Err("none".to_owned())).unwrap();
        let pack = Arc::new(facts::Pack::open(Arc::new(bytes), 0, stats.pack_bytes).unwrap());
        identity.verification = Verification::Partial {
            reason: "mod utility was not mounted".into(),
            launcher: identity.roster(),
            memory: identity.roster(),
            loaded: replay_identity::Loaded { unproven: Roster { dlc: Vec::new(), mods: vec!["utility".into()] }, ..Default::default() },
        };
        let options = ResolveOptions { game_dir: root.join("no game"), user_dir: root.join("no user"), cache_dir: cache };
        let played = playback(&identity, Ok(pack), &options).unwrap();
        let lazy = super::read_lazy(&played.layers).unwrap();
        assert!(lazy.refusal("GFX_shared").is_some_and(|why| why.contains("Utility")), "the lazy set the recorded path reads refuses the withheld sprite");
        assert!(lazy.declared("GFX_shared").is_err_and(|why| why.contains("Utility")), "and never answers that the base sprite is declared");
        assert_eq!(lazy.declared("GFX_base"), Ok(true));
        let sprites = super::read(&played.layers).unwrap();
        let refused = sprites.refusal("GFX_shared").expect("a sprite the mod could override is withheld, never the base sprite");
        assert!(refused.contains("Utility"), "{refused}");
        assert!(sprites.lookup("GFX_shared").is_err_and(|why| why.contains("Utility")), "a lookup never hands out the base sprite the mod could override");
        assert_eq!(sprites.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>(), ["GFX_base"], "drawable iteration, as atlases and portraits build from, leaves the withheld sprite out");
        assert_eq!(sprites.refusal("GFX_base"), None, "a sprite the mod cannot define stays");
        assert!(sprites.lookup("GFX_base").is_ok());
        let recording = layers
            .as_loaded(&replay_identity::Loaded { unproven: Roster { dlc: Vec::new(), mods: vec!["utility".into()] }, ..Default::default() })
            .unwrap();
        match recording.art_file_source(b"gfx/interface/base.dds").unwrap() {
            ArtFileSource::Unmounted { reason, .. } => assert!(reason.contains("withheld") && reason.contains("utility could change it"), "{reason}"),
            other => panic!("art the mod could replace is shown: {other:?}"),
        }
        let after_packing = layers
            .as_loaded(&replay_identity::Loaded {
                unproven: Roster { dlc: Vec::new(), mods: vec!["utility".into()] },
                shadowed: Roster { dlc: Vec::new(), mods: vec!["utility".into()] },
                ..Default::default()
            })
            .unwrap();
        let shadowing = super::read(&after_packing).unwrap();
        assert!(shadowing.find("GFX_dropped").is_err_and(|why| why.contains("not recorded")), "a sprite the mod's replaced file may have dropped reads as withheld");
        assert!(shadowing.declared("GFX_dropped").is_err());
        assert!(matches!(shadowing.find("GFX_base"), Ok(Some(_))), "a declared sprite still draws");
        let mut overhaul = folder_of("overhaul", &root.join("overhaul"), &[("gfx/interface/base.dds", b"overhaul art")]);
        overhaul.role = LayerRole::Mod;
        let mut proven = folder_of("proven", &root.join("proven"), &[("gfx/interface/proven.dds", b"proven art")]);
        proven.role = LayerRole::Mod;
        let both = content_reader_layers::ResolvedLayers::from_test_layers(vec![layers.layers[0].clone(), layers.layers[1].clone(), overhaul, proven])
            .unwrap()
            .as_loaded(&replay_identity::Loaded { unproven: Roster { dlc: Vec::new(), mods: vec!["utility".into(), "overhaul".into()] }, ..Default::default() })
            .unwrap();
        match both.art_file_source(b"gfx/interface/base.dds").unwrap() {
            ArtFileSource::Unmounted { reason, .. } => assert!(reason.contains("overhaul could change it"), "{reason}"),
            other => panic!("one unproven layer never vouches for another's art: {other:?}"),
        }
        assert!(matches!(both.art_file_source(b"gfx/interface/proven.dds").unwrap(), ArtFileSource::Mounted { .. }));
        let _ = std::fs::remove_dir_all(&root);
    }
}

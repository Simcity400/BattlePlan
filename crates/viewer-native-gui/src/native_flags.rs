
use super::native_gui::Texture;

pub fn resolved_flag_cell(
    atlas: &super::lazy_icons::LazyFlags,
    key: &str,
    small: bool,
) -> Option<Texture> {
    let cell = if small {
        match key.get(..3) {
            Some(tag) if tag != key => atlas.resolve(&[key, tag]),
            _ => atlas.get(key),
        }
    } else {
        atlas.get(key)
    };
    cell.map(|(texture, uv)| Texture {
        texture,
        uv,
        size: atlas.cell_size().map(|value| value as i32),
    })
}

pub fn resolved_text_flag(
    atlas: &super::lazy_icons::LazyFlags,
    key: &[u8],
) -> Result<Option<Texture>, String> {
    let key = std::str::from_utf8(key)
        .map_err(|_| format!("resolved_text_flag: atlas key {key:?} is not UTF-8"))?;
    Ok(resolved_flag_cell(atlas, key, true).map(|cell| Texture {
        size: [10, 7],
        ..cell
    }))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FlagRecord {
    Invalid,
    Cell {
        coords: [f32; 4],
        page: Option<Texture>,
    },
}

pub trait FlagSource {
    fn tag_slot(&self, tag: &[u8]) -> Result<Option<u32>, String>;
    fn first_tag_slot(&self) -> Result<u32, String>;
    fn atlas_len(&self, small: bool) -> Result<i32, String>;
    fn atlas_record(&self, small: bool, index: i32) -> Result<FlagRecord, String>;
}

fn record(source: &dyn FlagSource, small: bool, index: i32) -> Result<FlagRecord, String> {
    let len = source.atlas_len(small)?;
    if index < 0 {
        return Err(format!(
            "draws flag record {index}, which the signed count test admits and the draw reads {} bytes before the atlas's records: an invalid read",
            i64::from(index).unsigned_abs() * 0x18
        ));
    }
    source.atlas_record(small, if index < len { index } else { 0 })
}

pub fn text_flag(source: &dyn FlagSource, tag: &str) -> Result<Option<Texture>, String> {
    let tag = tag.as_bytes();
    let tag = content_reader_parser::parser::c_string(tag);
    if tag.len() <= 2 {
        return Ok(None);
    }
    let slot = match source.tag_slot(tag)? {
        Some(slot) => slot,
        None => source.first_tag_slot()?,
    };
    Ok(match record(source, true, slot as i32)? {
        FlagRecord::Cell {
            coords: [x, y, w, h],
            page: Some(page),
        } => Some(Texture {
            texture: page.texture,
            uv: [x, y, x + w, y + h],
            size: [10, 7],
        }),
        _ => None,
    })
}

pub fn shield_flag(
    source: &dyn FlagSource,
    small: bool,
    index: i32,
) -> Result<Option<(Texture, [f32; 4])>, String> {
    Ok(match record(source, small, index)? {
        FlagRecord::Cell {
            coords,
            page: Some(page),
        } => Some((page, coords)),
        _ => None,
    })
}

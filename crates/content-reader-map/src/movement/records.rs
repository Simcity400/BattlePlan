use std::{io, sync::Arc};

use content_reader_layers::content::Bytes;
use content_reader_parser::fields::invalid;

use super::bitmap::NativeBitmap;
pub(crate) use crate::map::ProvinceKind as Kind;
use crate::{
    map::DefinitionRow,
    raster::{self, ProvinceRaster},
};

pub(crate) struct Provinces {
    pub raster: Arc<ProvinceRaster>,
    pub rows: Arc<Vec<DefinitionRow>>,
    kinds: Vec<Kind>,
}

impl Provinces {
    pub(super) fn kind(&self, id: u32) -> Kind {
        self.kinds.get(id as usize).copied().unwrap_or(Kind::Land)
    }
}

pub(crate) fn engine_number(field: &[u8]) -> i64 {
    let start = field
        .iter()
        .position(|byte| !matches!(byte, b' ' | b'\t' | 0x0b | 0x0c | b'\r' | b'\n'))
        .unwrap_or(field.len());
    let bytes = &field[start..];
    let (negative, digits) = match bytes.first() {
        Some(b'-') => (true, &bytes[1..]),
        Some(b'+') => (false, &bytes[1..]),
        _ => (false, bytes),
    };
    let mut value = 0_i64;
    for byte in digits.iter().take_while(|byte| byte.is_ascii_digit()) {
        value = value
            .saturating_mul(10)
            .saturating_add(i64::from(byte - b'0'));
    }
    let signed = if negative { -value } else { value };
    signed.clamp(i64::from(i32::MIN), i64::from(i32::MAX))
}

pub(crate) fn read(definition_csv: &Bytes, provinces_bmp: &Bytes) -> io::Result<Provinces> {
    let rows = raster::shared_rows(definition_csv)?;
    crate::map::require_positions(&rows)?;
    let mut kinds = Vec::with_capacity(rows.len());
    for row in rows.iter() {
        kinds.push(if row.id == 0 { Kind::Land } else { row.native_kind()? });
    }
    if rows.is_empty() {
        return Err(invalid("definition.csv declares no province records"));
    }
    let context = |error: io::Error| invalid(format!("province bitmap: {error}"));
    let bitmap = NativeBitmap::decode(provinces_bmp).map_err(context)?;
    raster::require_native_side(bitmap.width, bitmap.height)?;
    let raster = ProvinceRaster::shared(definition_csv, provinces_bmp, &bitmap)?;
    if raster.count > 1 << 16 {
        return Err(invalid(format!(
            "{} province records exceed the native u16 province IDs",
            raster.count
        )));
    }
    Ok(Provinces { raster, rows, kinds })
}

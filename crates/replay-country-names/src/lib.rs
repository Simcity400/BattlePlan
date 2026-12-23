use std::borrow::Cow;

use replay_data::rows::{
    CountryAppearanceRow, CountryRow, Recorded, ReservedCountryNamingRow, RowCodec, TableSchema, mask, tables,
};
use replay_frame::frame::{Rowset, Tables};

pub use replay_data::country_flags::original_tag;

pub mod country_names;
pub mod equipment_countries;
pub mod flag_chain;
mod operands;
pub use operands::{
    NamingAppearance, NamingRows, TABLES, naming_operands, read, read_selected, recorded_operands,
};

pub fn partial<F: Tables + ?Sized, T: TableSchema>(frame: &F, mask: u64) -> (Rowset<'_, T::Row>, bool) {
    match frame.rows::<T>(mask) {
        Some(rows) => (rows, frame.table_status(T::ID).is_table_complete()),
        None => (Rowset::Decoded(&[]), false),
    }
}

pub fn keyed<'f, R: RowCodec>(rows: &Rowset<'f, R>, key: u128) -> Result<Option<Cow<'f, R>>, String> {
    rows.get(key).map_err(|why| why.to_string())
}

pub(crate) fn reserved_zero_row<F: Tables + ?Sized>(
    frame: &F,
) -> Result<Cow<'_, ReservedCountryNamingRow>, String> {
    let rows = frame
        .complete_rows::<tables::ReservedCountryNaming>(RESERVED)
        .map_err(|why| format!("reserved country naming is unavailable this hour: {why}"))?;
    let mut rows = rows.iter();
    match (rows.next(), rows.next()) {
        (Some(row), None) => row.map_err(|why| why.to_string()),
        _ => Err("reserved country naming has no singleton row for country zero".into()),
    }
}

pub fn row_text<'f, R: Clone>(
    row: Cow<'f, R>,
    bytes: impl Fn(&R) -> &[u8],
    what: &str,
) -> Result<Cow<'f, str>, String> {
    let utf8 = || format!("{what} is not UTF-8");
    match row {
        Cow::Borrowed(row) => std::str::from_utf8(bytes(row))
            .map(Cow::Borrowed)
            .map_err(|_| utf8()),
        Cow::Owned(row) => std::str::from_utf8(bytes(&row))
            .map(|text| Cow::Owned(text.to_owned()))
            .map_err(|_| utf8()),
    }
}

pub fn lent(text: Result<Cow<'_, str>, String>) -> Result<&str, String> {
    match text? {
        Cow::Borrowed(text) => Ok(text),
        Cow::Owned(_) => Err("a decoded frame's tag was not lent".into()),
    }
}

pub fn reserved_zero_tag(frame: &dyn replay_frame::frame::DecodedSource) -> Result<&str, String> {
    lent(reserved_zero_tag_in(frame))
}

pub fn reserved_zero_original_tag(
    frame: &dyn replay_frame::frame::DecodedSource,
) -> Result<&str, String> {
    lent(reserved_zero_original_tag_in(frame))
}

pub fn original_or_own_tag(
    frame: &dyn replay_frame::frame::DecodedSource,
    slot: u32,
) -> Result<&str, String> {
    lent(original_or_own_tag_in(frame, slot))
}

pub fn reserved_zero_tag_in<F: Tables + ?Sized>(frame: &F) -> Result<Cow<'_, str>, String> {
    row_text(reserved_zero_row(frame)?, |row| &row.tag, "reserved country tag")
}

pub fn reserved_zero_original_tag_in<F: Tables + ?Sized>(
    frame: &F,
) -> Result<Cow<'_, str>, String> {
    let row = reserved_zero_row(frame)?;
    let reference = row
        .original_tag_reference
        .require("original tag reference of reserved country naming")?
        .ok_or("original tag reference of reserved country naming capture refused")?;
    if reference > 0 {
        row.original_tag
            .require("original tag of reserved country naming")?
            .as_ref()
            .ok_or("original tag of reserved country naming capture refused")?;
    }
    row_text(
        row,
        |row| match (reference > 0, row.original_tag.require("")) {
            (true, Ok(Some(tag))) => tag,
            _ => &row.tag,
        },
        "reserved original-or-own tag",
    )
}

pub fn original_or_own_tag_in<F: Tables + ?Sized>(
    frame: &F,
    slot: u32,
) -> Result<Cow<'_, str>, String> {
    if slot == 0 {
        return reserved_zero_original_tag_in(frame);
    }
    match original_rows(frame, slot)? {
        (Cow::Borrowed(country), Cow::Borrowed(row)) => {
            original_tag(country, row).map(Cow::Borrowed)
        }
        (country, row) => original_tag(&country, &row).map(|tag| Cow::Owned(tag.to_owned())),
    }
}

pub fn original_or_own_reference<F: Tables + ?Sized>(frame: &F, slot: u32) -> Result<i32, String> {
    if slot == 0 {
        return reserved_reference_of(&reserved_zero_row(frame)?.original_tag_reference);
    }
    let (country, row) = original_rows(frame, slot)?;
    original_or_own_reference_of(&row.original_tag_reference, country.id)
}

pub fn original_or_own_reference_of(reference: &Recorded<Option<i32>>, own: u32) -> Result<i32, String> {
    let raw = reference
        .require("original tag reference of country appearance")?
        .ok_or("original tag reference of country appearance capture refused")?;
    Ok(if raw > 0 { raw } else { own as i32 })
}

pub fn reserved_reference_of(reference: &Recorded<Option<i32>>) -> Result<i32, String> {
    let raw = reference
        .require("original tag reference of reserved country naming")?
        .ok_or("original tag reference of reserved country naming capture refused")?;
    Ok(if raw > 0 { raw } else { 0 })
}

pub fn original_rows<F: Tables + ?Sized>(
    frame: &F,
    slot: u32,
) -> Result<(Cow<'_, CountryRow>, Cow<'_, CountryAppearanceRow>), String> {
    let (countries, countries_complete) = partial::<F, tables::Countries>(frame, COUNTRY);
    let mut last = None;
    for row in countries.with_mask(SLOT).iter() {
        let row = row.map_err(|why| why.to_string())?;
        if row.canonical_slot == slot {
            last = Some(row.key());
        }
    }
    let country = match last {
        Some(key) => keyed(&countries, key)?,
        None => None,
    }
    .ok_or_else(|| {
        if countries_complete {
            format!("country slot {slot} has no Countries row")
        } else {
            "countries is incomplete this hour: a country is unknown".to_owned()
        }
    })?;
    let (appearance, appearance_complete) =
        partial::<F, tables::CountryAppearance>(frame, APPEARANCE);
    let row = keyed(&appearance, u128::from(country.id))?.ok_or_else(|| {
        if appearance_complete {
            format!("country slot {slot} has no country appearance row")
        } else {
            "country appearance is incomplete this hour: a country is unknown".to_owned()
        }
    })?;
    Ok((country, row))
}

pub const SLOT: u64 = mask::<CountryRow>(&["canonical_slot"]);
pub const COUNTRY: u64 = mask::<CountryRow>(&["canonical_slot", "tag"]);
pub const APPEARANCE: u64 = mask::<CountryAppearanceRow>(&[
    "cosmetic_tag",
    "name_tag",
    "leader_ideology",
    "overlord",
    "original_tag",
    "original_tag_reference",
]);
pub const RESERVED: u64 = mask::<ReservedCountryNamingRow>(&[
    "tag",
    "name_tag",
    "cosmetic_tag",
    "leader_ideology",
    "group",
    "overlord",
    "autonomy",
    "built",
    "original_tag",
    "original_tag_reference",
]);


use super::{CountryNames, };
use replay_data::rows::{
    CountryAppearanceRow, CountryRow, 
    ReservedCountryNamingRow, TableSchema, mask, tables,
};
use replay_frame::frame::{Rowset, Tables};
use std::{borrow::Cow};

const SLOT: u64 = mask::<CountryRow>(&["canonical_slot"]);
const COUNTRY: u64 = mask::<CountryRow>(&["canonical_slot", "tag"]);

const ORIGINAL: u64 = mask::<CountryAppearanceRow>(&["original_tag", "original_tag_reference"]);
const RESERVED_ORIGINAL: u64 =
    mask::<ReservedCountryNamingRow>(&["tag", "original_tag", "original_tag_reference"]);

pub fn original_or_own_tag<F: Tables + ?Sized>(frame: &F, slot: u32) -> Result<String, String> {
    if slot == 0 {
        let rows = frame
            .complete_rows::<tables::ReservedCountryNaming>(RESERVED_ORIGINAL)
            .map_err(|why| format!("reserved country naming is unavailable this hour: {why}"))?;
        if rows.len() != 1 {
            return Err("reserved country naming has no singleton row for country zero".into());
        }
        let row = rows
            .iter()
            .next()
            .ok_or("reserved country naming has no singleton row for country zero")?
            .map_err(|why| why.to_string())?;
        let reference = row
            .original_tag_reference
            .require("original tag reference of reserved country naming")?
            .ok_or("original tag reference of reserved country naming capture refused")?;
        let bytes = if reference > 0 {
            row.original_tag
                .require("original tag of reserved country naming")?
                .as_ref()
                .ok_or("original tag of reserved country naming capture refused")?
        } else {
            &row.tag
        };
        return std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| "reserved original-or-own tag is not UTF-8".into());
    }
    let (countries, countries_complete) = partial::<tables::Countries, F>(frame, COUNTRY);
    let country = match countries {
        Some(countries) => by_slot(countries, slot)?,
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
        partial::<tables::CountryAppearance, F>(frame, ORIGINAL);
    let row = get(appearance, u128::from(country.id))?.ok_or_else(|| {
        if appearance_complete {
            format!("country slot {slot} has no country appearance row")
        } else {
            "country appearance is incomplete this hour: a country is unknown".to_owned()
        }
    })?;
    super::original_tag(&country, &row).map(str::to_owned)
}

fn partial<T: TableSchema, F: Tables + ?Sized>(
    frame: &F,
    fields: u64,
) -> (Option<Rowset<'_, T::Row>>, bool) {
    (
        frame.rows::<T>(fields),
        frame.table_status(T::ID).is_table_complete(),
    )
}

fn get<'f, R: replay_data::rows::RowCodec>(
    rows: Option<Rowset<'f, R>>,
    key: u128,
) -> Result<Option<Cow<'f, R>>, String> {
    match rows {
        Some(rows) => rows.get(key).map_err(|why| why.to_string()),
        None => Ok(None),
    }
}

fn by_slot<'f>(
    countries: Rowset<'f, CountryRow>,
    slot: u32,
) -> Result<Option<Cow<'f, CountryRow>>, String> {
    let mut found = None;
    for row in countries.with_mask(SLOT).iter() {
        let row = row.map_err(|why| why.to_string())?;
        if row.canonical_slot == slot {
            found = Some(row.id);
        }
    }
    match found {
        Some(id) => countries
            .get(u128::from(id))
            .map_err(|why| why.to_string()),
        None => Ok(None),
    }
}







impl<'a> CountryNames<'a> {
}

use super::{
    CountriesView, GameDate, block, boolean, bytes, field, integer, invalid, required_bytes,
    typed_handle,
};
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Report {
    pub kind: u8,
    pub ordinal: u32,
    pub region: u32,
    pub equipment: u64,
    pub ship: u64,
    pub sunk: bool,
    pub countries: Vec<Vec<u8>>,
    pub expire_date: GameDate,
}
pub(super) fn parse(countries: CountriesView<'_>) -> io::Result<BTreeMap<Vec<u8>, Vec<Report>>> {
    let mut result = BTreeMap::new();
    for country in countries.iter() {
        let tag = country
            .key
            .clone()
            .ok_or_else(|| invalid("naval incident country has no tag"))?;
        let items = block(&country.value)?;
        let mut reports = Vec::new();
        if let Some(navy) = field(items, b"strategic_navy")? {
            let mut ordinals = [0_u32; 2];
            for item in block(navy)? {
                let kind = match item.key.as_deref() {
                    Some(b"naval_accident") => 0,
                    Some(b"mine_report") => 1,
                    _ => continue,
                };
                let fields = block(&item.value)?;
                let tags = fields
                    .iter()
                    .filter(|item| item.key.as_deref() == Some(b"country"))
                    .map(|item| super::scalar(&item.value).map(<[u8]>::to_vec))
                    .collect::<io::Result<Vec<_>>>()?;
                if tags.len() != usize::from(kind) + 1 {
                    return Err(invalid(
                        "naval incident country-key count differs from serializer",
                    ));
                }
                let ordinal = ordinals[usize::from(kind)];
                ordinals[usize::from(kind)] = ordinal
                    .checked_add(1)
                    .ok_or_else(|| invalid("naval incident ordinal overflow"))?;
                reports.push(Report {
                    kind,
                    ordinal,
                    region: integer(&required_bytes(fields, b"region")?)?,
                    equipment: typed_handle(
                        field(fields, b"equipment")?
                            .ok_or_else(|| invalid("naval incident equipment missing"))?,
                    )?,
                    ship: typed_handle(
                        field(fields, b"ship")?
                            .ok_or_else(|| invalid("naval incident ship missing"))?,
                    )?,
                    sunk: field(fields, b"is_sunk")?
                        .map(boolean)
                        .transpose()?
                        .unwrap_or(false),
                    countries: tags,
                    expire_date: GameDate::parse(
                        &bytes(fields, b"to_discard_date")?
                            .ok_or_else(|| invalid("naval incident expiry date missing"))?,
                    )?,
                });
            }
        }
        if result.insert(tag, reports).is_some() {
            return Err(invalid("duplicate naval incident country tag"));
        }
    }
    Ok(result)
}

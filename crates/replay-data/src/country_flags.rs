
use crate::rows::{
    CountryAppearanceRow, CountryLinkRow, CountryRow, LocalPlayerRow, PoliticalPartyRow,
    PoliticsRow, Recorded,
};

pub fn original_tag<'a>(
    country: &'a CountryRow,
    appearance: &'a CountryAppearanceRow,
) -> Result<&'a str, String> {
    original_tag_of(
        &appearance.original_tag_reference,
        &appearance.original_tag,
        &country.tag,
    )
}

pub fn original_tag_of<'a>(
    reference: &Recorded<Option<i32>>,
    original: &'a Recorded<Option<Vec<u8>>>,
    own: &'a [u8],
) -> Result<&'a str, String> {
    let reference = reference
        .require("original tag reference of country appearance")?
        .ok_or("original tag reference of country appearance capture refused")?;
    let bytes = if reference > 0 {
        original
            .require("original tag of country appearance")?
            .as_ref()
            .ok_or("original tag of country appearance capture refused")?
    } else {
        own
    };
    std::str::from_utf8(bytes).map_err(|_| "country original-or-own tag is not UTF-8".into())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlagOperands<'a> {
    pub tag: &'a str,
    pub cosmetic: &'a str,
    pub original: Option<&'a str>,
    pub group: &'a str,
}

pub fn viewed_country<'a>(
    local: &[LocalPlayerRow],
    links: &[CountryLinkRow],
    countries: &'a [CountryRow],
    appearances: &'a [CountryAppearanceRow],
    politics: &[PoliticsRow],
    parties: &'a [PoliticalPartyRow],
) -> Result<FlagOperands<'a>, String> {
    let [player] = local else {
        return Err("local player has no single row".into());
    };
    let raw = player
        .viewing_country()
        .ok_or("the recording client views no country")?;
    let slot = links
        .iter()
        .rev()
        .find(|link| link.id == raw)
        .ok_or("the viewed country has no country links row")?
        .canonical_slot;
    let country = countries
        .iter()
        .rev()
        .find(|country| country.canonical_slot == slot)
        .ok_or("the viewed country has no Countries row")?;
    if (country.id as i32) <= 0 {
        return Err("the viewed country has no country object".into());
    }
    let owner = country.id;
    let tag = std::str::from_utf8(&country.tag).map_err(|_| "country tag is not UTF-8")?;
    let appearance = appearances
        .iter()
        .rev()
        .find(|row| row.country == owner)
        .ok_or_else(|| format!("country {owner} flag needs its country appearance row"))?;
    let cosmetic = std::str::from_utf8(&appearance.cosmetic_tag)
        .map_err(|_| "country cosmetic tag is not UTF-8")?;
    let ruling = politics
        .iter()
        .rev()
        .find(|row| row.country == owner)
        .ok_or_else(|| format!("country {owner} flag needs its Politics row"))?
        .ruling_party
        .ok_or_else(|| format!("country {owner} flag has a null ruling-party pointer"))?;
    let party = parties
        .iter()
        .rev()
        .find(|row| row.country == owner && row.id == ruling)
        .ok_or_else(|| {
            format!("country {owner} flag needs political parties ruling group {ruling}")
        })?;
    let group = std::str::from_utf8(&party.token)
        .map_err(|_| format!("country {owner} flag ruling group is not UTF-8"))?;
    Ok(FlagOperands {
        tag,
        cosmetic,
        original: original_tag(country, appearance).ok(),
        group,
    })
}

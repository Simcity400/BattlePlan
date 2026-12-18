use std::{borrow::Cow, collections::BTreeMap};

use crate::country_names::{CountryNames, Operands};
use localisation_lookup::Lookup;
use replay_data::rows::{
    AutonomyRow, CountryAppearanceRow, CountryLinkRow, CountryRow, PoliticalPartyRow,
    PoliticsRow, TableId, mask, tables,
};
use replay_frame::frame::{Rowset, Tables};

use crate::{APPEARANCE, COUNTRY, SLOT, keyed, partial, reserved_zero_row};

pub const TABLES: [TableId; 7] = [
    TableId::Countries,
    TableId::CountryLinks,
    TableId::CountryAppearance,
    TableId::Politics,
    TableId::PoliticalParties,
    TableId::Autonomy,
    TableId::ReservedCountryNaming,
];

pub fn read<'a, F: Tables + ?Sized>(frame: &F, localisation: &'a dyn Lookup) -> CountryNames<'a> {
    let (operands, reserved_built) = recorded_operands(frame);
    CountryNames::recorded(localisation, operands, reserved_built)
}

pub fn recorded_operands<F: Tables + ?Sized>(
    frame: &F,
) -> (BTreeMap<u32, Result<Operands, String>>, Option<u8>) {
    let mut operands = operands(frame);
    operands.insert(0, reserved_zero(frame));
    (operands, reserved_zero_row(frame).ok().map(|row| row.built))
}

pub fn read_selected<'a, F: Tables + ?Sized>(
    frame: &F,
    localisation: &'a dyn Lookup,
    slots: impl IntoIterator<Item = u32>,
) -> CountryNames<'a> {
    let mut operands = BTreeMap::new();
    let mut pending: Vec<_> = slots.into_iter().collect();
    let reserved_built = if pending.contains(&0) {
        let input = reserved_zero(frame);
        if let Some(overlord) = input.as_ref().ok().and_then(|input| input.overlord) {
            pending.push(overlord);
        }
        operands.insert(0, input);
        reserved_zero_row(frame).ok().map(|row| row.built)
    } else {
        None
    };
    if let Some(inputs) = Inputs::read(frame) {
        while let Some(slot) = pending.pop() {
            if operands.contains_key(&slot) {
                continue;
            }
            let country = match inputs.country(slot) {
                Ok(Some(country)) => country,
                Ok(None) => continue,
                Err(reason) => {
                    operands.insert(slot, Err(reason));
                    continue;
                }
            };
            let input = inputs.operands(&country);
            if let Some(overlord) = input.as_ref().ok().and_then(|input| input.overlord) {
                pending.push(overlord);
            }
            operands.insert(slot, input);
        }
    }
    CountryNames::recorded(localisation, operands, reserved_built)
}

fn text(bytes: &[u8], what: &str) -> Result<String, String> {
    String::from_utf8(bytes.to_vec()).map_err(|_| format!("{what} is not UTF-8"))
}

fn reserved_zero<F: Tables + ?Sized>(frame: &F) -> Result<Operands, String> {
    let row = reserved_zero_row(frame)?;
    let tag = if row.name_tag.is_empty() {
        &row.tag
    } else {
        &row.name_tag
    };
    let overlord = if row.overlord > 0 {
        let links = frame
            .complete_rows::<tables::CountryLinks>(LINK)
            .map_err(|why| format!("country links is unavailable this hour: {why}"))?;
        Some(
            keyed(&links, u128::from(row.overlord as u32))?
                .ok_or_else(|| "the overlord has no recorded country link".to_owned())?
                .canonical_slot,
        )
    } else {
        None
    };
    let (overlord_suffix, autonomy_suffix) = match (overlord, row.autonomy.as_deref()) {
        (Some(slot), Some(autonomy)) => {
            if autonomy.is_empty() {
                return Err("reserved current autonomy has no definition".into());
            }
            let countries = frame
                .complete_rows::<tables::Countries>(COUNTRY)
                .map_err(|why| format!("Countries is unavailable this hour: {why}"))?;
            let mut overlord = None;
            for country in countries.iter() {
                let country = country.map_err(|why| why.to_string())?;
                if country.canonical_slot == slot {
                    overlord = Some(country);
                }
            }
            let overlord =
                overlord.ok_or_else(|| format!("overlord slot {slot} has no country"))?;
            (
                underscore(text(&overlord.tag, "overlord tag")?),
                underscore(text(autonomy, "autonomy")?),
            )
        }
        _ => (String::new(), String::new()),
    };
    Ok(Operands::from_parts(
        overlord,
        [
            text(tag, "reserved naming tag")?,
            text(&row.cosmetic_tag, "reserved cosmetic tag")?,
            overlord_suffix,
            underscore(text(&row.leader_ideology, "reserved leader ideology")?),
            underscore(
                row.group
                    .as_deref()
                    .map(|group| text(group, "reserved ideology group"))
                    .transpose()?
                    .unwrap_or_default(),
            ),
            autonomy_suffix,
        ],
    ))
}

fn underscore(token: String) -> String {
    if token.is_empty() {
        token
    } else {
        format!("_{token}")
    }
}

const LINK: u64 = mask::<CountryLinkRow>(&["canonical_slot"]);
const POLITICS: u64 = mask::<PoliticsRow>(&["ruling_party"]);
const PARTY: u64 = mask::<PoliticalPartyRow>(&["token"]);
const AUTONOMY: u64 = mask::<AutonomyRow>(&["state"]);

struct Inputs<'f> {
    countries: Rowset<'f, CountryRow>,
    slots: BTreeMap<u32, u128>,
    links: Result<Rowset<'f, CountryLinkRow>, String>,
    appearance: (Rowset<'f, CountryAppearanceRow>, bool),
    politics: (Rowset<'f, PoliticsRow>, bool),
    parties: (Rowset<'f, PoliticalPartyRow>, bool),
    autonomy: (Rowset<'f, AutonomyRow>, bool),
}

impl<'f> Inputs<'f> {
    fn read<F: Tables + ?Sized>(frame: &'f F) -> Option<Self> {
        let countries = frame.complete_rows::<tables::Countries>(COUNTRY).ok()?;
        let mut slots = BTreeMap::new();
        for row in countries.with_mask(SLOT).iter() {
            let row = row.ok()?;
            slots.insert(row.canonical_slot, row.key());
        }
        Some(Self {
            countries,
            slots,
            links: frame
                .complete_rows::<tables::CountryLinks>(LINK)
                .map_err(|why| format!("country links is unavailable this hour: {why}")),
            appearance: partial::<F, tables::CountryAppearance>(frame, APPEARANCE),
            politics: partial::<F, tables::Politics>(frame, POLITICS),
            parties: partial::<F, tables::PoliticalParties>(frame, PARTY),
            autonomy: partial::<F, tables::Autonomy>(frame, AUTONOMY),
        })
    }

    fn country(&self, slot: u32) -> Result<Option<Cow<'f, CountryRow>>, String> {
        match self.slots.get(&slot) {
            Some(&key) => keyed(&self.countries, key),
            None => Ok(None),
        }
    }

    fn operands(&self, country: &CountryRow) -> Result<Operands, String> {
        naming_operands(self, country.id, &country.tag)
    }
}

impl NamingRows for Inputs<'_> {
    fn appearance(&self, id: u32) -> Result<Option<NamingAppearance>, String> {
        Ok(keyed(&self.appearance.0, u128::from(id))?.map(|row| NamingAppearance::of(&row)))
    }

    fn ruling_party(&self, id: u32) -> Result<Option<Option<u32>>, String> {
        Ok(keyed(&self.politics.0, u128::from(id))?.map(|row| row.ruling_party))
    }

    fn party_token(&self, id: u32, party: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(keyed(&self.parties.0, u128::from(id) << 32 | u128::from(party))?.map(|row| row.token.clone()))
    }

    fn link(&self, raw: u32) -> Result<Option<u32>, String> {
        let links = self.links.as_ref().map_err(String::clone)?;
        Ok(keyed(links, u128::from(raw))?.map(|row| row.canonical_slot))
    }

    fn autonomy(&self, id: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(keyed(&self.autonomy.0, u128::from(id))?.map(|row| row.state.clone()))
    }

    fn slot_tag(&self, slot: u32) -> Result<Option<Vec<u8>>, String> {
        Ok(self.country(slot)?.map(|country| country.tag.clone()))
    }

    fn complete(&self, table: TableId) -> bool {
        match table {
            TableId::CountryAppearance => self.appearance.1,
            TableId::Politics => self.politics.1,
            TableId::PoliticalParties => self.parties.1,
            TableId::Autonomy => self.autonomy.1,
            _ => true,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NamingAppearance {
    pub name_tag: Vec<u8>,
    pub cosmetic_tag: Vec<u8>,
    pub leader_ideology: Vec<u8>,
    pub overlord: i32,
}

impl NamingAppearance {
    pub fn of(row: &CountryAppearanceRow) -> Self {
        Self {
            name_tag: row.name_tag.clone(),
            cosmetic_tag: row.cosmetic_tag.clone(),
            leader_ideology: row.leader_ideology.clone(),
            overlord: row.overlord,
        }
    }
}

pub trait NamingRows {
    fn appearance(&self, id: u32) -> Result<Option<NamingAppearance>, String>;
    fn ruling_party(&self, id: u32) -> Result<Option<Option<u32>>, String>;
    fn party_token(&self, id: u32, party: u32) -> Result<Option<Vec<u8>>, String>;
    fn link(&self, raw: u32) -> Result<Option<u32>, String>;
    fn autonomy(&self, id: u32) -> Result<Option<Vec<u8>>, String>;
    fn slot_tag(&self, slot: u32) -> Result<Option<Vec<u8>>, String>;
    fn complete(&self, table: TableId) -> bool;
}

pub fn naming_operands(rows: &impl NamingRows, id: u32, own_tag: &[u8]) -> Result<Operands, String> {
    let table = |table: TableId| (!rows.complete(table)).then(|| format!("{} is incomplete this hour", table.words()));
    let row = rows.appearance(id)?.ok_or_else(|| {
        table(TableId::CountryAppearance)
            .unwrap_or_else(|| "no naming operands recorded".into())
    })?;
    let (bytes, what) = if row.name_tag.is_empty() {
        (own_tag, "country tag")
    } else {
        (row.name_tag.as_slice(), "original tag")
    };
    let tag = std::str::from_utf8(bytes)
        .map_err(|_| format!("{what} is not UTF-8"))?
        .to_owned();
    let group = match rows.ruling_party(id)? {
        Some(Some(party)) => match rows.party_token(id, party)? {
            Some(token) => text(&token, "ideology group")?,
            None => {
                return Err(table(TableId::PoliticalParties)
                    .unwrap_or_else(|| "ruling party has no recorded row".into()));
            }
        },
        Some(None) => String::new(),
        None => {
            return Err(table(TableId::Politics)
                .unwrap_or_else(|| "no politics row recorded".into()));
        }
    };
    let overlord = if row.overlord > 0 {
        Some(
            rows.link(row.overlord as u32)?
                .ok_or_else(|| "the overlord has no recorded country link".to_owned())?,
        )
    } else {
        None
    };
    let state = match overlord {
        Some(_) => rows.autonomy(id)?,
        None => None,
    };
    let (overlord_suffix, autonomy_suffix) = match (overlord, state) {
        (Some(slot), Some(state)) => {
            if state.is_empty() {
                return Err("current autonomy has no definition".into());
            }
            let overlord = rows
                .slot_tag(slot)?
                .ok_or_else(|| format!("overlord slot {slot} has no country"))?;
            (
                format!("_{}", text(&overlord, "overlord tag")?),
                format!("_{}", text(&state, "autonomy")?),
            )
        }
        (Some(_), None) if !rows.complete(TableId::Autonomy) => {
            return Err("autonomy is incomplete this hour".into());
        }
        _ => (String::new(), String::new()),
    };
    Ok(Operands::from_parts(
        overlord,
        [
            tag,
            text(&row.cosmetic_tag, "cosmetic tag")?,
            overlord_suffix,
            underscore(text(&row.leader_ideology, "leader ideology")?),
            underscore(group),
            autonomy_suffix,
        ],
    ))
}

fn operands<F: Tables + ?Sized>(frame: &F) -> BTreeMap<u32, Result<Operands, String>> {
    let Some(inputs) = Inputs::read(frame) else {
        return BTreeMap::new();
    };
    inputs
        .slots
        .iter()
        .map(|(&slot, &key)| {
            let operands = match keyed(&inputs.countries, key) {
                Ok(Some(country)) => inputs.operands(&country),
                Ok(None) => Err(format!("country slot {slot} has no Countries row")),
                Err(reason) => Err(reason),
            };
            (slot, operands)
        })
        .collect()
}

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use replay_data::rows::{Recorded, TableId};

use crate::definitions::{Continent, ContinentFact, IconDesigner, IconOwner, IconPlace, RecordedIcon, Shared, VariantIconQuery};
use crate::fold::{self, In, Input};

pub const CAPITAL_FLAG: u64 = 1 << 6;
pub const CONVOY_FLAG: u64 = 1;

pub fn recorded_icon(variant: u64, active: u8, kind: u32, icon: &[u8]) -> RecordedIcon {
    let entry = String::from_utf8_lossy(icon);
    if kind == 1 && entry == "." {
        RecordedIcon::Pool
    } else if active == 0 {
        RecordedIcon::Inactive
    } else {
        match kind {
            0 => RecordedIcon::Sprite(entry.into_owned()),
            1 => RecordedIcon::Path(entry.into_owned()),
            kind => RecordedIcon::Refused(format!("variant {variant} has an icon entry of unknown kind {kind}")),
        }
    }
}

pub struct Original<'a> {
    pub reference: Recorded<Option<i32>>,
    pub tag: Option<&'a [u8]>,
}

pub trait IconFacts {
    fn link(&self, raw: u32) -> Option<u32>;

    fn ruling_and_culture(&self, slot: u32) -> Option<(Option<Option<&str>>, Option<&str>)>;

    fn own_handle(&self, slot: u32) -> Option<u32>;

    fn witnessed(&self, raw: u32) -> Option<&str>;

    fn dynamic_tag_boundary(&self) -> Result<i32, String>;

    fn original(&self, slot: u32) -> Result<Option<Original<'_>>, String>;

    fn culture_2d(&self, slot: u32) -> Result<Option<&str>, String>;

    fn place(&self, raw: u32) -> Result<Option<IconPlace>, String>;
}

pub struct Variant<'a> {
    pub id: u64,
    pub creator: u32,
    pub origin: u32,
    pub active: u8,
    pub kind: u32,
    pub icon: &'a [u8],
    pub flags: u64,
}

pub fn query(facts: &impl IconFacts, variant: &Variant<'_>, equipment: &str) -> VariantIconQuery {
    let entry = recorded_icon(variant.id, variant.active, variant.kind, variant.icon);
    let pool = entry == RecordedIcon::Pool;
    VariantIconQuery {
        equipment: equipment.to_owned(),
        entry,
        capital: variant.flags & CAPITAL_FLAG != 0,
        designer: if pool { designer(facts, variant.creator) } else { Ok(None) },
        owner: owner(facts, variant),
    }
}

fn witnessed_tag(facts: &impl IconFacts, raw: u32) -> Result<&str, String> {
    facts.witnessed(raw).ok_or_else(|| format!("country reference {raw} has no witnessed tag spelling"))
}

fn is_dynamic_slot(facts: &impl IconFacts, slot: u32) -> Result<bool, String> {
    facts.dynamic_tag_boundary().map(|boundary| i64::from(slot) >= i64::from(boundary))
}

fn original_reference_of(facts: &impl IconFacts, slot: u32) -> Result<Option<u32>, String> {
    let original = facts.original(slot)?.ok_or_else(|| format!("country slot {slot} has no recorded appearance"))?;
    let raw = original
        .reference
        .require("original tag reference of country appearance")?
        .ok_or_else(|| "original tag reference of country appearance capture refused".to_owned())?;
    Ok((raw > 0).then_some(raw as u32))
}

fn dynamic_technology_tag_of(facts: &impl IconFacts, slot: u32, own_handle: u32) -> Result<String, String> {
    let original = facts.original(slot)?.ok_or_else(|| {
        format!("{} has no recorded appearance, so its original tag is unknown", facts.witnessed(own_handle).unwrap_or("the country"))
    })?;
    let raw = original
        .reference
        .require("original tag reference of country appearance")?
        .ok_or_else(|| "original tag reference of country appearance capture refused".to_owned())?;
    if raw > 0 {
        if let Some(bytes) = original.tag {
            return std::str::from_utf8(bytes).map(str::to_owned).map_err(|_| format!("original tag of country slot {slot} is not UTF-8"));
        }
        return witnessed_tag(facts, raw as u32).map(str::to_owned);
    }
    witnessed_tag(facts, own_handle).map(str::to_owned)
}

fn technology_tag_of(facts: &impl IconFacts, slot: u32, own_handle: u32) -> Result<String, String> {
    let static_tag = || witnessed_tag(facts, own_handle).map(str::to_owned);
    match is_dynamic_slot(facts, slot) {
        Ok(false) => static_tag(),
        Ok(true) => dynamic_technology_tag_of(facts, slot, own_handle),
        Err(boundary_err) => match (static_tag(), dynamic_technology_tag_of(facts, slot, own_handle)) {
            (Ok(static_tag), Ok(dynamic_tag)) if static_tag == dynamic_tag => Ok(static_tag),
            _ => Err(boundary_err),
        },
    }
}

pub(crate) fn designer(facts: &impl IconFacts, creator: u32) -> Result<Option<Shared<IconDesigner>>, String> {
    if (creator as i32) <= 0 {
        return Ok(None);
    }
    let slot = facts.link(creator).ok_or_else(|| format!("variant creator {creator} has no country link"))?;
    let (ideology, culture) = facts.ruling_and_culture(slot).ok_or_else(|| format!("variant creator {creator} has no recorded appearance"))?;
    let ideology = ideology.ok_or("the creator's ruling party is unknown at this hour: not recorded, or its token is not text")?;
    let culture = culture.ok_or("the creator's graphical culture is not recorded")?;
    Ok(Some(Shared::new(IconDesigner {
        place: facts.place(creator),
        ideology: ideology.filter(|token| !token.is_empty()).map(str::to_owned),
        culture: culture.to_owned(),
    })))
}

fn owner(facts: &impl IconFacts, variant: &Variant<'_>) -> Result<Option<Shared<IconOwner>>, String> {
    owner_of(facts, variant.creator, variant.origin)
}

pub(crate) fn owner_of(facts: &impl IconFacts, creator: u32, origin: u32) -> Result<Option<Shared<IconOwner>>, String> {
    let (raw, slot) = if (origin as i32) > 0 {
        let slot = facts.link(origin).ok_or_else(|| format!("variant origin {} has no country link", origin))?;
        (origin, slot)
    } else if (creator as i32) > 0 {
        let creator_slot = facts.link(creator).ok_or_else(|| format!("variant creator {} has no country link", creator))?;
        let static_creator = (creator, creator_slot);
        let dynamic_creator = || -> Result<(u32, u32), String> {
            match original_reference_of(facts, creator_slot)? {
                Some(original) => {
                    let slot = facts.link(original).ok_or_else(|| format!("original country reference {original} has no country link"))?;
                    Ok((original, slot))
                }
                None => {
                    let own = facts.own_handle(creator_slot).ok_or_else(|| format!("country slot {creator_slot} has no Countries row"))?;
                    Ok((own, creator_slot))
                }
            }
        };
        match is_dynamic_slot(facts, creator_slot) {
            Ok(false) => static_creator,
            Ok(true) => dynamic_creator()?,
            Err(boundary_err) => match dynamic_creator() {
                Ok(dynamic) if dynamic == static_creator => dynamic,
                _ => return Err(boundary_err),
            },
        }
    } else {
        return Ok(None);
    };
    let tag = witnessed_tag(facts, raw).map(str::to_owned);
    let culture_2d = facts.culture_2d(slot).and_then(|culture| match culture {
        Some(culture) => Ok((!culture.is_empty()).then(|| culture.to_owned())),
        None => Err(format!("{} has no recorded appearance, so its 2D culture is unknown", tag.as_deref().unwrap_or("the country"))),
    });
    Ok(Some(Shared::new(IconOwner { place: facts.place(raw), technology_tag: technology_tag_of(facts, slot, raw), tag, culture_2d })))
}

pub const INPUTS: [Input; 8] = [
    Input { table: TableId::Countries, columns: &["canonical_slot", "tag"], keyed: false },
    Input { table: TableId::CountryAppearance, columns: &["graphical_culture", "graphical_culture_2d", "original_tag", "original_tag_reference"], keyed: false },
    Input { table: TableId::ReservedCountryNaming, columns: &["original_tag", "original_tag_reference", "dynamic_tag_boundary"], keyed: false },
    Input { table: TableId::PoliticalParties, columns: &["is_ruling", "token"], keyed: false },
    Input { table: TableId::Politics, columns: &["capital", "original_capital"], keyed: false },
    Input { table: TableId::Factions, columns: &[], keyed: false },
    Input { table: TableId::FactionMembers, columns: &["faction", "ordinal"], keyed: false },
    Input { table: TableId::States, columns: &["continent"], keyed: true },
];

pub struct Tables<'a> {
    pub links: In<'a>,
    pub lexical: In<'a>,
    pub countries: In<'a>,
    pub appearance: In<'a>,
    pub reserved: In<'a>,
    pub parties: In<'a>,
    pub politics: In<'a>,
    pub factions: In<'a>,
    pub members: In<'a>,
    pub states: In<'a>,
}

impl Tables<'_> {
    pub fn changed(&self) -> bool {
        [&self.countries, &self.appearance, &self.reserved, &self.parties, &self.politics, &self.factions, &self.members, &self.states]
            .iter()
            .any(|input| input.whole || input.moved || !input.quiet())
    }
}

pub struct Columns {
    link: usize,
    literal: usize,
    country_slot: usize,
    country_tag: usize,
    culture: usize,
    culture_2d: usize,
    original_tag: usize,
    original_reference: usize,
    reserved_tag: usize,
    reserved_reference: usize,
    boundary: usize,
    ruling: usize,
    token: usize,
    capital: usize,
    original_capital: usize,
    member_faction: usize,
    member_ordinal: usize,
    continent: usize,
}

impl Default for Columns {
    fn default() -> Self {
        let column = fold::column;
        Self {
            link: column(TableId::CountryLinks, "canonical_slot"),
            literal: column(TableId::LexicalTokens, "literal"),
            country_slot: column(TableId::Countries, "canonical_slot"),
            country_tag: column(TableId::Countries, "tag"),
            culture: column(TableId::CountryAppearance, "graphical_culture"),
            culture_2d: column(TableId::CountryAppearance, "graphical_culture_2d"),
            original_tag: column(TableId::CountryAppearance, "original_tag"),
            original_reference: column(TableId::CountryAppearance, "original_tag_reference"),
            reserved_tag: column(TableId::ReservedCountryNaming, "original_tag"),
            reserved_reference: column(TableId::ReservedCountryNaming, "original_tag_reference"),
            boundary: column(TableId::ReservedCountryNaming, "dynamic_tag_boundary"),
            ruling: column(TableId::PoliticalParties, "is_ruling"),
            token: column(TableId::PoliticalParties, "token"),
            capital: column(TableId::Politics, "capital"),
            original_capital: column(TableId::Politics, "original_capital"),
            member_faction: column(TableId::FactionMembers, "faction"),
            member_ordinal: column(TableId::FactionMembers, "ordinal"),
            continent: column(TableId::States, "continent"),
        }
    }
}

#[derive(PartialEq, Eq)]
struct Model {
    ruling: Option<Option<String>>,
    culture: Option<String>,
}

#[derive(PartialEq, Eq)]
struct Appearance {
    reference: Recorded<Option<i32>>,
    tag: Option<Vec<u8>>,
    culture_2d: String,
}

#[derive(PartialEq, Eq)]
struct Context {
    faction_tags: Vec<String>,
    continent: Continent,
}

#[derive(Default, PartialEq, Eq)]
struct Prepared {
    contexts: HashMap<u32, Context>,
    capital_states: HashMap<u32, u32>,
    capital_state_set: HashSet<u32>,
    continent_tokens: HashMap<u32, u32>,
}

#[derive(PartialEq, Eq)]
pub(crate) struct HourFacts {
    links: HashMap<u32, u32>,
    countries: HashMap<u32, (u32, Vec<u8>)>,
    models: HashMap<u32, Model>,
    own_handles: HashMap<u32, u32>,
    handle_tags: HashMap<u32, String>,
    boundary: Result<i32, String>,
    appearance: Result<HashMap<u32, Appearance>, String>,
    prepared: Result<Prepared, String>,
}

fn optional_i32(input: &In<'_>, column: usize, slot: u32) -> Recorded<Option<i32>> {
    if !input.recorded(column, slot) {
        return Recorded::NotRecorded;
    }
    Recorded::Value(input.number(column, slot).and_then(|value| i32::try_from(value).ok()))
}

fn opaque_text(input: &In<'_>, column: usize, slot: u32) -> Option<Vec<u8>> {
    if !input.recorded(column, slot) {
        return None;
    }
    input.opaque::<Option<Vec<u8>>>(column, slot).and_then(Result::ok).flatten()
}

fn by_key(input: &In<'_>) -> Vec<(u32, u128)> {
    let mut rows = input.rows();
    rows.sort_unstable_by_key(|&(slot, key)| (key, slot));
    rows
}

impl HourFacts {
    pub fn read(tables: &Tables<'_>, columns: &Columns) -> Result<Self, String> {
        if !tables.links.complete() {
            return Err(tables.links.refusal().to_string());
        }
        if !tables.countries.complete() {
            return Err(tables.countries.refusal().to_string());
        }
        let links: HashMap<u32, u32> = tables
            .links
            .rows()
            .into_iter()
            .filter_map(|(slot, key)| Some((key as u32, u32::try_from(tables.links.number(columns.link, slot)?).ok()?)))
            .collect();
        let countries: Vec<(u32, u32, &[u8])> = by_key(&tables.countries)
            .into_iter()
            .map(|(slot, key)| {
                let canonical = tables.countries.number(columns.country_slot, slot).and_then(|value| u32::try_from(value).ok()).unwrap_or(u32::MAX);
                (key as u32, canonical, tables.countries.text(columns.country_tag, slot).unwrap_or_default())
            })
            .collect();
        let mut own_handles = HashMap::with_capacity(countries.len());
        let mut handle_tags = HashMap::with_capacity(countries.len());
        for &(id, slot, tag) in &countries {
            own_handles.insert(slot, id);
            if let Ok(text) = std::str::from_utf8(tag) {
                handle_tags.insert(id, text.to_owned());
            }
        }
        let appearance_rows: Vec<(u32, u32)> = by_key(&tables.appearance).into_iter().filter_map(|(row, key)| Some((row, *links.get(&(key as u32))?))).collect();
        let mut cultures: HashMap<u32, Option<String>> = HashMap::new();
        for &(row, slot) in &appearance_rows {
            let culture = tables.appearance.text(columns.culture, row).unwrap_or_default();
            cultures.insert(slot, std::str::from_utf8(culture).ok().map(str::to_owned));
        }
        let appearance = if tables.appearance.complete() {
            let mut rows = HashMap::with_capacity(appearance_rows.len());
            for (row, key) in by_key(&tables.appearance) {
                let reference = optional_i32(&tables.appearance, columns.original_reference, row);
                let tag = opaque_text(&tables.appearance, columns.original_tag, row);
                if let (Recorded::Value(Some(original)), Some(bytes)) = (reference, &tag)
                    && original > 0
                    && let Ok(text) = std::str::from_utf8(bytes)
                {
                    handle_tags.entry(original as u32).or_insert_with(|| text.to_owned());
                }
                let Some(&slot) = links.get(&(key as u32)) else { continue };
                let culture_2d = String::from_utf8_lossy(tables.appearance.text(columns.culture_2d, row).unwrap_or_default()).into_owned();
                rows.insert(slot, Appearance { reference, tag, culture_2d });
            }
            Ok(rows)
        } else {
            Err(tables.appearance.refusal())
        };
        let boundary = if tables.reserved.complete() {
            let rows = by_key(&tables.reserved);
            for &(row, _) in &rows {
                if let (Recorded::Value(Some(original)), Some(bytes)) = (optional_i32(&tables.reserved, columns.reserved_reference, row), opaque_text(&tables.reserved, columns.reserved_tag, row))
                    && original > 0
                    && let Ok(text) = std::str::from_utf8(&bytes)
                {
                    handle_tags.entry(original as u32).or_insert_with(|| text.to_owned());
                }
            }
            match rows.first().map(|&(row, _)| optional_i32(&tables.reserved, columns.boundary, row)) {
                Some(Recorded::Value(Some(boundary))) => Ok(boundary),
                Some(Recorded::Value(None)) => Err("the country database's dynamic-tag boundary capture refused".to_owned()),
                Some(Recorded::NotRecorded) => Err("the country database's dynamic-tag boundary is not recorded".to_owned()),
                None => Err("reserved country naming has no row, so the dynamic-tag boundary is unknown".to_owned()),
            }
        } else {
            Err(format!("reserved country naming is unavailable, so the dynamic-tag boundary is unknown: {}", tables.reserved.refusal()))
        };
        let parties_known = tables.parties.complete();
        let mut ruling: HashMap<u32, Option<String>> = HashMap::new();
        for (row, key) in by_key(&tables.parties) {
            if tables.parties.number(columns.ruling, row).unwrap_or(0) != 0
                && let Some(slot) = links.get(&((key >> 32) as u32))
            {
                let token = tables.parties.text(columns.token, row).unwrap_or_default();
                ruling.insert(*slot, std::str::from_utf8(token).ok().map(str::to_owned));
            }
        }
        let mut models = HashMap::with_capacity(countries.len());
        for &(_, slot, tag) in &countries {
            let Some(culture) = cultures.get(&slot) else { continue };
            if !std::str::from_utf8(tag).is_ok_and(|tag| !tag.is_empty()) {
                continue;
            }
            let ruling = match ruling.get(&slot) {
                _ if !parties_known => None,
                None => Some(None),
                Some(token) => token.clone().map(Some),
            };
            models.insert(slot, Model { ruling, culture: culture.clone() });
        }
        let prepared = prepare(tables, columns, &links, &countries);
        let country_facts = countries.into_iter().map(|(id, slot, tag)| (id, (slot, tag.to_vec()))).collect();
        Ok(Self { links, countries: country_facts, models, own_handles, handle_tags, boundary, appearance: appearance.map_err(|why| format!("the country appearance table is unavailable: {why}")), prepared })
    }

    pub(crate) fn relevant_change(&self, tables: &Tables<'_>, columns: &Columns) -> bool {
        let always = [&tables.links, &tables.appearance, &tables.reserved, &tables.factions, &tables.members];
        if always.iter().any(|input| input.whole || input.moved || !input.quiet()) {
            return true;
        }
        if tables.countries.whole || tables.countries.moved {
            return true;
        }
        if !tables.countries.quiet() {
            if tables.countries.deleted().iter().any(|&(_, key)| self.countries.contains_key(&(key as u32))) {
                return true;
            }
            for (row, key) in tables.countries.touched() {
                let id = key as u32;
                let canonical = tables.countries.number(columns.country_slot, row).and_then(|value| u32::try_from(value).ok()).unwrap_or(u32::MAX);
                let tag = tables.countries.text(columns.country_tag, row).unwrap_or_default();
                if self.countries.get(&id).is_none_or(|(prev_slot, prev_tag)| *prev_slot != canonical || prev_tag.as_slice() != tag) {
                    return true;
                }
            }
        }
        if tables.lexical.whole || tables.lexical.moved {
            return true;
        }
        if !tables.lexical.quiet()
            && let Ok(prepared) = &self.prepared
        {
            for (_, key) in tables.lexical.deleted().iter().copied().chain(tables.lexical.touched()) {
                let tok = key as u32;
                if prepared.continent_tokens.values().any(|&t| t == tok) {
                    return true;
                }
            }
        }
        if tables.parties.whole || tables.parties.moved {
            return true;
        }
        if !tables.parties.quiet() {
            if !tables.parties.deleted().is_empty() {
                return true;
            }
            for (row, key) in tables.parties.touched() {
                let is_ruling = tables.parties.number(columns.ruling, row).unwrap_or(0) != 0;
                if is_ruling {
                    let Some(&slot) = self.links.get(&((key >> 32) as u32)) else {
                        return true;
                    };
                    let tok = std::str::from_utf8(tables.parties.text(columns.token, row).unwrap_or_default()).ok();
                    let matches = self.models.get(&slot).is_some_and(|m| match (&m.ruling, tok) {
                        (Some(Some(cur)), Some(t)) => cur.as_str() == t,
                        (None, None) => true,
                        _ => false,
                    });
                    if !matches {
                        return true;
                    }
                } else if let Some(&slot) = self.links.get(&((key >> 32) as u32))
                    && let Some(model) = self.models.get(&slot)
                    && let Some(Some(cur)) = &model.ruling
                {
                    let tok = std::str::from_utf8(tables.parties.text(columns.token, row).unwrap_or_default()).ok();
                    if tok == Some(cur.as_str()) {
                        return true;
                    }
                }
            }
        }
        if tables.politics.whole || tables.politics.moved {
            return true;
        }
        if !tables.politics.quiet() {
            let Ok(prepared) = &self.prepared else {
                return true;
            };
            if !tables.politics.deleted().is_empty() {
                return true;
            }
            for (row, key) in tables.politics.touched() {
                let Some(&slot) = self.links.get(&(key as u32)) else {
                    return true;
                };
                let original = tables.politics.number(columns.original_capital, row).unwrap_or(0);
                let capital = if original != 0 { original } else { tables.politics.number(columns.capital, row).unwrap_or(0) };
                let prev = prepared.capital_states.get(&slot).copied().map(i64::from).unwrap_or(0);
                if capital != prev {
                    return true;
                }
            }
        }
        if tables.states.whole || tables.states.moved {
            return true;
        }
        if !tables.states.quiet() {
            let Ok(prepared) = &self.prepared else {
                return true;
            };
            for &(_, key) in tables.states.deleted() {
                if prepared.capital_state_set.contains(&(key as u32)) {
                    return true;
                }
            }
            for (row, key) in tables.states.touched() {
                let state = key as u32;
                if !prepared.capital_state_set.contains(&state) {
                    continue;
                }
                let tok = tables.states.number(columns.continent, row).map(|v| v as u32);
                for (&slot, &cap) in &prepared.capital_states {
                    if cap == state && prepared.continent_tokens.get(&slot).copied() != tok.filter(|&t| t != 0) {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn changed_slots(&self, other: &Self) -> Option<HashSet<u32>> {
        if self.boundary != other.boundary {
            return None;
        }
        let mut slots = HashSet::new();
        if self.handle_tags != other.handle_tags {
            let mut note_handle = |raw: u32| {
                if let Some(&slot) = self.links.get(&raw) {
                    slots.insert(slot);
                }
                if let Some(&slot) = other.links.get(&raw) {
                    slots.insert(slot);
                }
            };
            for (&raw, tag) in &self.handle_tags {
                if other.handle_tags.get(&raw) != Some(tag) {
                    note_handle(raw);
                }
            }
            for (&raw, tag) in &other.handle_tags {
                if self.handle_tags.get(&raw) != Some(tag) {
                    note_handle(raw);
                }
            }
        }
        if self.links != other.links {
            for (&raw, &slot) in &self.links {
                if other.links.get(&raw) != Some(&slot) {
                    slots.insert(slot);
                }
            }
            for (&raw, &slot) in &other.links {
                if self.links.get(&raw) != Some(&slot) {
                    slots.insert(slot);
                }
            }
        }
        for (&slot, model) in &self.models {
            if other.models.get(&slot) != Some(model) {
                slots.insert(slot);
            }
        }
        for (&slot, model) in &other.models {
            if self.models.get(&slot) != Some(model) {
                slots.insert(slot);
            }
        }
        for (&slot, &handle) in &self.own_handles {
            if other.own_handles.get(&slot) != Some(&handle) {
                slots.insert(slot);
            }
        }
        for (&slot, &handle) in &other.own_handles {
            if self.own_handles.get(&slot) != Some(&handle) {
                slots.insert(slot);
            }
        }
        match (&self.appearance, &other.appearance) {
            (Ok(a), Ok(b)) => {
                for (&slot, app) in a {
                    if b.get(&slot) != Some(app) {
                        slots.insert(slot);
                    }
                }
                for (&slot, app) in b {
                    if a.get(&slot) != Some(app) {
                        slots.insert(slot);
                    }
                }
            }
            (Err(a), Err(b)) if a == b => {}
            _ => return None,
        }
        match (&self.prepared, &other.prepared) {
            (Ok(a), Ok(b)) => {
                for (&slot, ctx) in &a.contexts {
                    if b.contexts.get(&slot) != Some(ctx) {
                        slots.insert(slot);
                    }
                }
                for (&slot, ctx) in &b.contexts {
                    if a.contexts.get(&slot) != Some(ctx) {
                        slots.insert(slot);
                    }
                }
            }
            (Err(a), Err(b)) if a == b => {}
            _ => return None,
        }
        while let Ok(appearance) = &other.appearance {
            let follows = |held: &Appearance| {
                let Recorded::Value(Some(original)) = held.reference else { return false };
                let Ok(original) = u32::try_from(original) else { return false };
                [&self.links, &other.links].iter().any(|links| links.get(&original).is_some_and(|slot| slots.contains(slot)))
            };
            let made_from: Vec<u32> = appearance.iter().filter(|&(slot, held)| !slots.contains(slot) && follows(held)).map(|(&slot, _)| slot).collect();
            if made_from.is_empty() {
                break;
            }
            slots.extend(made_from);
        }
        Some(slots)
    }
}

fn complete(input: &In<'_>) -> Result<(), String> {
    if input.complete() { Ok(()) } else { Err(input.refusal().to_string()) }
}

fn prepare(tables: &Tables<'_>, columns: &Columns, links: &HashMap<u32, u32>, countries: &[(u32, u32, &[u8])]) -> Result<Prepared, String> {
    complete(&tables.politics)?;
    complete(&tables.factions)?;
    complete(&tables.members)?;
    complete(&tables.states)?;
    let slot = |raw: u32| links.get(&raw).copied().ok_or_else(|| "A country this icon depends on is not known".to_owned());
    let mut tags = BTreeMap::new();
    for &(id, canonical, tag) in countries {
        let tag = std::str::from_utf8(tag).map_err(|_| format!("country {id} tag is not UTF-8"))?;
        if tags.insert(canonical, tag.to_owned()).is_some() {
            return Err(format!("duplicate country slot {canonical}"));
        }
    }
    let mut capital_by_slot = HashMap::new();
    for (row, key) in by_key(&tables.politics) {
        let original = tables.politics.number(columns.original_capital, row).unwrap_or(0);
        let capital = if original != 0 { original } else { tables.politics.number(columns.capital, row).unwrap_or(0) };
        if capital_by_slot.insert(slot(key as u32)?, capital).is_some() {
            return Err(format!("duplicate Politics for country {key}"));
        }
    }
    let faction_ids: BTreeSet<u64> = tables.factions.rows().into_iter().map(|(_, key)| key as u64).collect();
    let mut rosters: BTreeMap<u64, Vec<(u32, u32)>> = BTreeMap::new();
    let mut membership = HashMap::new();
    for (row, key) in by_key(&tables.members) {
        let faction = tables.members.number(columns.member_faction, row).unwrap_or(0) as u64;
        if !faction_ids.contains(&faction) {
            return Err("A faction member names a faction that was not recorded".to_owned());
        }
        let member = slot(key as u32)?;
        if membership.insert(member, faction).is_some() {
            return Err(format!("country slot {member} has two factions"));
        }
        let ordinal = tables.members.number(columns.member_ordinal, row).unwrap_or(-1);
        rosters.entry(faction).or_default().push((u32::try_from(ordinal).unwrap_or(u32::MAX), member));
    }
    let mut faction_tags = HashMap::new();
    for (faction, mut roster) in rosters {
        roster.sort_by_key(|(ordinal, _)| *ordinal);
        let mut ordered = Vec::with_capacity(roster.len());
        for (expected, &(ordinal, member)) in roster.iter().enumerate() {
            if ordinal as usize != expected {
                return Err(format!("faction {faction} has an incomplete member order"));
            }
            ordered.push(tags.get(&member).ok_or_else(|| format!("faction {faction} member slot {member} is absent"))?.clone());
        }
        faction_tags.insert(faction, ordered);
    }
    let mut prepared = Prepared::default();
    let mut continent_spellings: HashMap<u32, Result<Option<Result<String, ()>>, String>> = HashMap::new();
    for &country_slot in tags.keys() {
        let capital = *capital_by_slot.get(&country_slot).ok_or_else(|| format!("country slot {country_slot} has no Politics row"))?;
        let continent = if capital <= 0 {
            Continent::Known(None)
        } else if let Some(row) = tables.states.find(capital as u128) {
            prepared.capital_states.insert(country_slot, capital as u32);
            prepared.capital_state_set.insert(capital as u32);
            if !tables.states.recorded(columns.continent, row) {
                Continent::OfState(capital as u32)
            } else {
                match tables.states.number(columns.continent, row) {
                    None => Continent::Unknown(format!("capital state {capital} continent capture unavailable")),
                    Some(0) => Continent::Known(None),
                    Some(token) => {
                        let token = token as u32;
                        prepared.continent_tokens.insert(country_slot, token);
                        let spelled = continent_spellings.entry(token).or_insert_with(|| {
                            spelling(&tables.lexical, columns.literal, token)
                                .map(|opt| opt.map(|literal| std::str::from_utf8(literal).map(str::to_ascii_lowercase).map_err(|_| ())))
                        });
                        match spelled {
                            Ok(Some(Ok(text))) => Continent::Known(Some(text.clone())),
                            Ok(Some(Err(()))) => Continent::Unknown(format!("capital state {capital} continent token {token} is not UTF-8")),
                            Ok(None) => Continent::Unknown(format!("capital state {capital} continent token {token} has no recorded spelling")),
                            Err(why) => Continent::Unknown(format!("capital state {capital} continent spelling is unavailable: {why}")),
                        }
                    }
                }
            }
        } else {
            Continent::Known(None)
        };
        let faction_tags = membership.get(&country_slot).and_then(|faction| faction_tags.get(faction)).cloned().unwrap_or_default();
        prepared.contexts.insert(country_slot, Context { faction_tags, continent });
    }
    Ok(prepared)
}

fn spelling<'a>(lexical: &In<'a>, literal: usize, token: u32) -> Result<Option<&'a [u8]>, String> {
    if !lexical.complete() {
        return Err(lexical.refusal().to_string());
    }
    Ok(lexical.find(u128::from(token)).and_then(|row| lexical.text(literal, row)))
}

impl IconFacts for HourFacts {
    fn link(&self, raw: u32) -> Option<u32> {
        self.links.get(&raw).copied()
    }

    fn ruling_and_culture(&self, slot: u32) -> Option<(Option<Option<&str>>, Option<&str>)> {
        self.models.get(&slot).map(|model| (model.ruling.as_ref().map(Option::as_deref), model.culture.as_deref()))
    }

    fn own_handle(&self, slot: u32) -> Option<u32> {
        self.own_handles.get(&slot).copied()
    }

    fn witnessed(&self, raw: u32) -> Option<&str> {
        self.handle_tags.get(&raw).map(String::as_str)
    }

    fn dynamic_tag_boundary(&self) -> Result<i32, String> {
        self.boundary.clone()
    }

    fn original(&self, slot: u32) -> Result<Option<Original<'_>>, String> {
        let rows = self.appearance.as_ref().map_err(|why| format!("{why}, so the original tag is unknown"))?;
        Ok(rows.get(&slot).map(|row| Original { reference: row.reference, tag: row.tag.as_deref() }))
    }

    fn culture_2d(&self, slot: u32) -> Result<Option<&str>, String> {
        let rows = self.appearance.as_ref().map_err(Clone::clone)?;
        Ok(rows.get(&slot).map(|row| row.culture_2d.as_str()))
    }

    fn place(&self, raw: u32) -> Result<Option<IconPlace>, String> {
        let prepared = self.prepared.as_ref().map_err(Clone::clone)?;
        if (raw as i32) <= 0 {
            return Ok(None);
        }
        let slot = *self.links.get(&raw).ok_or_else(|| format!("country reference {raw} has no CountryLinks row"))?;
        let context = prepared.contexts.get(&slot).ok_or_else(|| format!("country reference {raw} resolves to absent slot {slot}"))?;
        let continent_fact = prepared
            .continent_tokens
            .get(&slot)
            .map(|&token| ContinentFact::Token(token))
            .or_else(|| prepared.capital_states.get(&slot).map(|&state| ContinentFact::State(state)))
            .or(Some(ContinentFact::Slot(slot)));
        Ok(Some(IconPlace {
            tag: witnessed_tag(self, raw)?.to_owned(),
            faction_tags: context.faction_tags.clone(),
            capital_continent: context.continent.clone(),
            continent_fact,
        }))
    }
}

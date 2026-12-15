use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Design, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::rows::{Population, label, reason};
use dataset::{ART, Arg, Cadence, CellKind, ColumnSpec, Descriptor, Facts, Identities, NAME, Names, Shape, Shown, State};
use replay_data::rows::{AceDeath, AirAcePresentation, TableId};
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Format, Text, TextValue, Value};

pub const CALLSIGN: ColumnSpec = ColumnSpec::new("callsign", CellKind::Text, "The ace's recorded callsign, when non-empty").label("Callsign");
pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The ace's owning country name at this hour, from the recording's identities").label("Country");
pub const COUNTRY_TAG: ColumnSpec = ColumnSpec::new("country-tag", CellKind::Text, "The owning country's tag and holder slot (TAG#slot)").label("Country Tag");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "The owning country's flag handle").label("Flag");
pub const WING: ColumnSpec = ColumnSpec::new("wing", CellKind::Text, "The assigned air wing's recorded name, or No Wing when unassigned").label("Air Wing");
pub const AIRCRAFT: ColumnSpec = ColumnSpec::new("aircraft", CellKind::Text, "The assigned wing's aircraft design names in equipment order, or None when unassigned").label("Aircraft");
pub const AIRCRAFT_ART: ColumnSpec = ColumnSpec::new("aircraft-art", CellKind::Art, "The assigned wing's first aircraft equipment icon handle").label("Aircraft Icon");
pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "The first game hour in this stretch the ace appeared in AirAces (an upper bound of when it became an ace)").label("Ace Since").unit("Hour");
pub const STATUS: ColumnSpec = ColumnSpec::new("status", CellKind::Text, "Alive or Killed from AirAces.alive").label("Status");
pub const KILLED_AT: ColumnSpec = ColumnSpec::new("killed", CellKind::Value, "The first game hour in this stretch the ace was read killed after a read that saw it alive; not recorded when it was first read killed").label("Killed").unit("Hour");
pub const KILLER: ColumnSpec = ColumnSpec::new("killer", CellKind::Text, "The killer ace and/or country when the ace is killed and recorded, the country named as it was at the first hour the ace was read killed").label("Killed By");

pub static ACES: Descriptor = Descriptor {
    name: "air.aces",
    version: 5,
    title: "Aces",
    shape: Shape::Table,
    key: "One row per recorded ace (ace#<id>) with name, portrait, callsign, country, assigned air wing, aircraft, first hour witnessed in this stretch, status, hour of death and killer",
    columns: &[NAME, ART, CALLSIGN, COUNTRY, COUNTRY_TAG, FLAG, WING, AIRCRAFT, AIRCRAFT_ART, SINCE, STATUS, KILLED_AT, KILLER],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while TagHolders or AirAces is not complete; ace full names format through ACE_FULL_NAME in the recording's names and fall back to partial given+surname with why when unavailable; ace portraits resolve through the recording's sprite catalogue and are empty when unresolved; an ace whose owner country has no link or holder shows its country as not recorded and is counted as unplaced; wing name and aircraft show as not recorded naming the refusal when AirWings or WingEquipment is not complete",
};

const ACE_FIELDS: [&str; 8] = ["country", "assigned_wing", "alive", "death", "name", "surname", "callsign", "presentation"];
const DESIGNS_AT: usize = HOLDER_TABLES.len();
const LINKS: usize = DESIGNS_AT + 3;
const AIR_ACES: usize = DESIGNS_AT + designs::INPUTS.len();
const AIR_WINGS: usize = AIR_ACES + 1;
const WING_EQUIPMENT: usize = AIR_ACES + 2;

pub static DATASET: Dataset = Dataset {
    descriptor: &ACES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        designs::INPUTS[0],
        designs::INPUTS[1],
        designs::INPUTS[2],
        designs::INPUTS[3],
        designs::INPUTS[4],
        designs::INPUTS[5],
        designs::INPUTS[6],
        designs::INPUTS[7],
        designs::INPUTS[8],
        designs::INPUTS[9],
        designs::INPUTS[10],
        designs::INPUTS[11],
        Input { table: TableId::AirAces, columns: &ACE_FIELDS, keyed: false },
        Input { table: TableId::AirWings, columns: &["name"], keyed: true },
        Input { table: TableId::WingEquipment, columns: &["variant"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(Aces::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), Arc::clone(&facts.identities)), facts, DATASET.inputs),
};

pub const NO_WING: &str = "No Wing";
const NO_COUNTRY_LINK: &str ="This ace's country is not known at this hour";
const UNPLACED_WHY: &str = "Some aces could not be placed on a country at this hour";
const NO_WING_ROW: &str = "Assigned air wing is not recorded at this hour";
const NO_WING_NAME: &str = "Air wing name is not recorded at this hour";
const FIRST_READ_KILLED: &str = "The ace was first read already killed, so the hour of its death is not recorded";

fn state_columns() -> Vec<Column> {
    ACES.columns
        .iter()
        .map(|c| match c.kind {
            CellKind::Value => Column::new(c.key, c.label).format(Format::Integer),
            _ => Column::new(c.key, c.label),
        })
        .collect()
}

fn known_text(value: &str) -> TextValue {
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("This text is blank in the recording")), TextValue::Known)
}

fn partial_text(value: &str, why: &str) -> TextValue {
    let r = reason(why);
    match Text::new(value) {
        Ok(text) => TextValue::Partial { text, reason: r, bound: Bound::Partial },
        Err(_) => TextValue::NotRecorded(r),
    }
}

pub fn display_text(bytes: &[u8], what: &str) -> Result<Option<String>, String> {
    if bytes.is_empty() {
        return Ok(None);
    }
    let text = std::str::from_utf8(bytes).map_err(|_| format!("{what} is not UTF-8"))?;
    if text.chars().any(char::is_control) {
        return Err(format!("{what} contains control characters"));
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    Ok(Some(trimmed.to_owned()))
}

pub fn full_name(first: &[u8], surname: &[u8], names: &Names) -> TextValue {
    let first = match display_text(first, "Ace given name") {
        Ok(value) => value,
        Err(why) => return TextValue::NotRecorded(reason(&why)),
    };
    let surname = match display_text(surname, "Ace surname") {
        Ok(value) => value,
        Err(why) => return TextValue::NotRecorded(reason(&why)),
    };
    let fallback = match (&first, &surname) {
        (Some(f), Some(s)) => format!("{f} {s}"),
        (Some(one), None) | (None, Some(one)) => one.clone(),
        (None, None) => return TextValue::NotRecorded(reason("Ace name is not recorded")),
    };
    let f = first.as_deref().unwrap_or("");
    let s = surname.as_deref().unwrap_or("");
    match names.format("ACE_FULL_NAME", &[("NAME", Arg::Text(f)), ("SUR", Arg::Text(s))]) {
        Ok(Some(formatted)) => match Text::new(formatted.trim()) {
            Ok(text) => TextValue::Known(text),
            Err(_) => partial_text(&fallback, "The game wrote this ace's name as blank text"),
        },
        Ok(None) => partial_text(&fallback, "The recording's names do not hold how the game writes an ace's name"),
        Err(why) => partial_text(&fallback, &why),
    }
}

const NONE: u8 = 0;
const NO_AIRCRAFT: u8 = 1;
const AIRCRAFT_REFUSED: u8 = 2;
const DESIGNED: u8 = 3;
const NO_KILLER: u8 = 4;
const DEATH_UNREAD: u8 = 5;
const KILLED: u8 = 6;
const OFF_ROSTER: u8 = 7;
const COUNTRY_REFUSED: u8 = 8;
const UNNAMED: u8 = 9;

fn optional_text(text: Option<&str>) -> NameKey {
    text.map_or(NameKey::Code(NONE), |text| NameKey::Recorded(Arc::from(text)))
}

fn optional_bytes(bytes: Option<&[u8]>) -> NameKey {
    bytes.map_or(NameKey::Code(NONE), |bytes| NameKey::Bytes(Arc::from(bytes)))
}

fn bytes_of_key(key: &NameKey) -> Option<Option<&[u8]>> {
    match key {
        NameKey::Code(NONE) => Some(None),
        other => other.bytes_of().map(Some),
    }
}

fn name_key(entry: &AceEntry) -> NameKey {
    NameKey::List(vec![NameKey::Bytes(Arc::from(entry.name.as_slice())), NameKey::Bytes(Arc::from(entry.surname.as_slice()))])
}

fn name_of_key(names: &Names, key: &NameKey) -> Option<TextValue> {
    let [name, surname] = key.list() else { return None };
    Some(full_name(name.bytes_of()?, surname.bytes_of()?, names))
}

fn portrait_key(tag: Option<&str>, entry: &AceEntry) -> NameKey {
    let presentation = match &entry.presentation {
        Ok(Some(pres)) => match &pres.portrait {
            Some(pool) => NameKey::List(vec![NameKey::Code(pres.gender), NameKey::Hour(pres.pool_index), optional_bytes(pool.cached.as_deref()), optional_bytes(pool.culture.as_deref()), optional_bytes(pool.fallback.as_deref())]),
            None => NameKey::Code(NONE),
        },
        Ok(None) | Err(_) => NameKey::Code(NONE),
    };
    NameKey::List(vec![optional_text(tag), NameKey::Bytes(Arc::from(entry.name.as_slice())), NameKey::Bytes(Arc::from(entry.surname.as_slice())), presentation])
}

fn portrait_of(definitions: &Definitions, key: &NameKey) -> Option<Cell> {
    let [tag, name, surname, presentation] = key.list() else { return None };
    let tag = match tag {
        NameKey::Code(NONE) => return Some(Cell::Empty),
        other => other.text()?,
    };
    let Ok(name) = std::str::from_utf8(name.bytes_of()?) else { return Some(Cell::Empty) };
    let Ok(surname) = std::str::from_utf8(surname.bytes_of()?) else { return Some(Cell::Empty) };
    let direct = format!("GFX_{tag}_ace_{name}_{surname}");
    match definitions.sprite(&direct) {
        Ok(Some(_)) => return Some(Cell::Art(dataset::art::sprite(&direct, tag))),
        Ok(None) => {}
        Err(_) => return Some(Cell::Empty),
    }
    let (gender, pool_index, cached, culture, fallback) = match presentation.list() {
        [NameKey::Code(NONE)] => return Some(Cell::Empty),
        [NameKey::Code(gender), NameKey::Hour(pool_index), cached, culture, fallback] => (*gender, *pool_index, bytes_of_key(cached)?, bytes_of_key(culture)?, bytes_of_key(fallback)?),
        _ => return None,
    };
    let mut culture_pool: Vec<String> = Vec::new();
    if cached.is_none() {
        let Some(culture) = culture.and_then(|b| std::str::from_utf8(b).ok()) else {
            return Some(Cell::Empty);
        };
        let gender = if gender == 0 { "m" } else { "f" };
        for index in 0..256 {
            let candidate = format!("GFX_{culture}_ace_{gender}_{index}");
            match definitions.sprite(&candidate) {
                Ok(Some(_)) => culture_pool.push(candidate),
                Ok(None) => break,
                Err(_) => return Some(Cell::Empty),
            }
        }
    }
    Some(if culture_pool.is_empty() {
        let Some(key) = cached.or(fallback).and_then(|b| std::str::from_utf8(b).ok()) else {
            return Some(Cell::Empty);
        };
        if matches!(definitions.sprite(key), Ok(Some(_))) { Cell::Art(dataset::art::sprite(key, tag)) } else { Cell::Empty }
    } else {
        let index = pool_index % (culture_pool.len() as i32);
        match usize::try_from(index).ok().and_then(|at| culture_pool.get(at)) {
            Some(key) => Cell::Art(dataset::art::sprite(key, tag)),
            None => Cell::Empty,
        }
    })
}

fn joined(designs: &[Design]) -> (TextValue, Cell) {
    let mut names: Vec<String> = Vec::with_capacity(designs.len());
    let mut partial_why: Option<String> = None;
    let mut missing_why: Option<String> = None;
    let first_art = designs.first().map_or(Cell::Empty, Design::art_cell);
    for design in designs {
        match &design.name {
            TextValue::Known(text) => names.push(text.as_str().to_owned()),
            TextValue::Partial { text, reason, .. } => {
                names.push(text.as_str().to_owned());
                partial_why.get_or_insert_with(|| reason.as_str().to_owned());
            }
            TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason) | TextValue::Pending(reason) => {
                missing_why.get_or_insert_with(|| reason.as_str().to_owned());
            }
        }
    }
    let text = if names.is_empty() {
        TextValue::NotRecorded(missing_why.as_deref().map_or_else(|| label("Aircraft not recorded"), reason))
    } else if let Some(why) = missing_why.or(partial_why) {
        partial_text(&names.join(" · "), &why)
    } else {
        known_text(&names.join(" · "))
    };
    (text, first_art)
}

fn aircraft_cells(key: &NameKey, design: impl FnMut(&NameKey) -> Option<Design>) -> Option<(TextValue, Cell)> {
    Some(match key.list() {
        [NameKey::Code(NO_AIRCRAFT)] => (known_text("None"), Cell::Empty),
        [NameKey::Code(AIRCRAFT_REFUSED), why] => (TextValue::NotRecorded(reason(why.text()?)), Cell::Empty),
        [NameKey::Code(DESIGNED), NameKey::List(designs)] => joined(&designs.iter().map(design).collect::<Option<Vec<Design>>>()?),
        _ => return None,
    })
}

fn ace_part(name: Option<&TextValue>) -> Result<String, String> {
    match name.and_then(TextValue::text) {
        Some(text) => Ok(text.as_str().to_owned()),
        None => Err("Killer ace is not on the roster at this hour".to_owned()),
    }
}

fn country_part(country: Result<&Cell, String>) -> Result<String, String> {
    match country {
        Ok(Cell::Text(text)) => text.text().map(|t| t.as_str().to_owned()).ok_or_else(|| "Killer country name is not recorded".to_owned()),
        Ok(_) => Err("Killer country name is not recorded".to_owned()),
        Err(why) => Err(why),
    }
}

fn killer_text(ace_part: Option<Result<String, String>>, country_part: Option<Result<String, String>>) -> Cell {
    match (ace_part, country_part) {
        (None, None) => Cell::Empty,
        (Some(Ok(ace)), Some(Ok(country))) => Cell::Text(known_text(&format!("{ace} ({country})"))),
        (Some(Ok(ace)), None) => Cell::Text(known_text(&ace)),
        (None, Some(Ok(country))) => Cell::Text(known_text(&country)),
        (Some(Ok(ace)), Some(Err(why))) => Cell::Text(partial_text(&ace, &why)),
        (Some(Err(why)), Some(Ok(country))) => Cell::Text(partial_text(&country, &why)),
        (Some(Err(why)), _) | (_, Some(Err(why))) => Cell::Text(TextValue::NotRecorded(reason(&why))),
    }
}

fn killer_of_key(facts: &Facts, key: &NameKey, asked: i32) -> Option<Cell> {
    Some(match key.list() {
        [NameKey::Code(NO_KILLER)] => Cell::Empty,
        [NameKey::Code(DEATH_UNREAD), why] => Cell::Text(TextValue::NotRecorded(reason(why.text()?))),
        [NameKey::Code(KILLED), ace, country] => {
            let ace = match ace {
                NameKey::Code(NONE) => None,
                NameKey::Code(OFF_ROSTER) => Some(ace_part(None)),
                named => Some(ace_part(Some(&name_of_key(&facts.names, named)?))),
            };
            let country = match country.list() {
                [NameKey::Code(NONE)] => None,
                [NameKey::Code(UNNAMED)] => Some(country_part(Ok(&Cell::Empty))),
                [NameKey::Code(COUNTRY_REFUSED), why] => Some(country_part(Err(why.text()?.to_owned()))),
                [NameKey::Recorded(tag)] => Some(country_part(Ok(&facts.identities.at(tag, asked).cells()[0]))),
                [NameKey::Recorded(tag), NameKey::Hour(at)] => Some(country_part(Ok(&facts.identities.at(tag, *at).cells()[0]))),
                _ => return None,
            };
            killer_text(ace, country)
        }
        _ => return None,
    })
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, asked: i32) -> Option<Named> {
    let [name, portrait, aircraft, killer] = key?.list() else { return None };
    let (aircraft, aircraft_art) = aircraft_cells(aircraft, |design| designs::design_of_key(&facts.names, &facts.definitions, design))?;
    Some(Named::Cells(vec![Cell::Text(name_of_key(&facts.names, name)?), portrait_of(&facts.definitions, portrait)?, Cell::Text(aircraft), aircraft_art, killer_of_key(facts, killer, asked)?]))
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct AceEntry {
    country: u32,
    assigned_wing: u64,
    alive: bool,
    death: Result<Option<AceDeath>, String>,
    name: Vec<u8>,
    surname: Vec<u8>,
    callsign: Vec<u8>,
    presentation: Result<Option<AirAcePresentation>, String>,
}

#[derive(Clone, Debug, PartialEq)]
struct Death {
    at: i32,
    dated: bool,
    country: Option<NameKey>,
}

fn put_death(death: &Death, w: &mut Writer) {
    w.i64(i64::from(death.at));
    w.bool(death.dated);
    w.opt(&death.country, |w, key| key.put(w));
}

fn death_of(r: &mut Reader<'_>) -> Result<Death, CodecError> {
    let at = hour_of(r)?;
    let dated = r.bool()?;
    let country = r.opt(NameKey::take)?;
    Ok(Death { at, dated, country })
}

struct Fields {
    ace: [usize; 8],
    wing_name: usize,
    variant: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            ace: ACE_FIELDS.map(|name| fold::column(TableId::AirAces, name)),
            wing_name: fold::column(TableId::AirWings, "name"),
            variant: fold::column(TableId::WingEquipment, "variant"),
        }
    }
}

pub struct Aces {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    identities: Arc<Identities>,
    shown: Shown<u64>,
    designs: Designs,
    fields: Fields,
    aces: BTreeMap<u64, AceEntry>,
    first_seen: Kept<u64, i32>,
    deaths: Kept<u64, Death>,
    alive: Kept<u64, bool>,
    wing_equipment: HashMap<u64, BTreeMap<u32, u64>>,
    seen_holders: u64,
    aces_stale: bool,
    equip_stale: bool,
    prev_wings_complete: Option<bool>,
    refused: bool,
    told: Scalars,
    keyed: Keyed,
    handed: bool,
}

const SCALARS: u8 = handover::OWN;
const FIRST_SEEN: u8 = handover::OWN + 1;
const DEATHS: u8 = handover::OWN + 2;
const ALIVE: u8 = handover::OWN + 3;

fn put_alive(alive: &bool, w: &mut Writer) {
    w.bool(*alive);
}

fn alive_of(r: &mut Reader<'_>) -> Result<bool, CodecError> {
    r.bool()
}

fn put_hour(hour: &i32, w: &mut Writer) {
    w.i64(i64::from(*hour));
}

fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

impl Aces {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>, identities: Arc<Identities>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), DESIGNS_AT),
            names,
            definitions,
            identities,
            shown: Shown::compact(state_columns()),
            fields: Fields::new(),
            aces: BTreeMap::new(),
            first_seen: Kept::new(),
            deaths: Kept::new(),
            alive: Kept::new(),
            wing_equipment: HashMap::new(),
            seen_holders: u64::MAX,
            aces_stale: true,
            equip_stale: true,
            prev_wings_complete: None,
            refused: false,
            told: Scalars::default(),
            keyed: Keyed::default(),
            handed: false,
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn reset_stretch(&mut self) {
        self.aces.clear();
        self.first_seen.clear();
        self.deaths.clear();
        self.alive.clear();
        self.wing_equipment.clear();
        self.designs.forget();
        self.keyed.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(None);
        self.seen_holders = u64::MAX;
        self.aces_stale = true;
        self.equip_stale = true;
        self.prev_wings_complete = None;
        self.refused = false;
    }

    fn read_ace(&self, input: &In<'_>, slot: u32) -> AceEntry {
        let f = &self.fields.ace;
        let death = match input.opaque::<Option<AceDeath>>(f[3], slot) {
            Some(Ok(death)) => Ok(death),
            Some(Err(_)) => Err("This ace's death could not be read from the recording".to_owned()),
            None => Ok(None),
        };
        let presentation = match input.opaque::<Option<AirAcePresentation>>(f[7], slot) {
            Some(Ok(pres)) => Ok(pres),
            Some(Err(_)) => Err("This ace's portrait could not be read from the recording".to_owned()),
            None => Err("Ace presentation was not recorded".to_owned()),
        };
        AceEntry {
            country: input.number(f[0], slot).unwrap_or(0) as u32,
            assigned_wing: input.number(f[1], slot).unwrap_or(0) as u64,
            alive: input.number(f[2], slot).unwrap_or(1) != 0,
            death,
            name: input.text(f[4], slot).unwrap_or_default().to_vec(),
            surname: input.text(f[5], slot).unwrap_or_default().to_vec(),
            callsign: input.text(f[6], slot).unwrap_or_default().to_vec(),
            presentation,
        }
    }

    fn note_death(&mut self, id: u64, entry: &AceEntry, hour: i32) {
        let was_alive = self.alive.get(&id).copied();
        if entry.alive {
            self.deaths.remove(&id);
        } else if !self.deaths.contains_key(&id) {
            self.deaths.insert(id, Death { at: hour, dated: was_alive == Some(true), country: None });
        }
        if was_alive != Some(entry.alive) {
            self.alive.insert(id, entry.alive);
        }
    }

    fn update_aces(&mut self, input: &In<'_>, hour: i32) -> bool {
        if !input.complete() {
            self.aces_stale = true;
            return false;
        }
        let mut changed = false;
        if input.whole || self.aces_stale {
            self.aces.clear();
            for (slot, key) in input.rows() {
                let id = key as u64;
                let entry = self.read_ace(input, slot);
                self.note_death(id, &entry, hour);
                self.aces.insert(id, entry);
                if !self.first_seen.contains_key(&id) {
                    self.first_seen.insert(id, hour);
                }
            }
            let listed = &self.aces;
            self.alive.retain(|id, _| listed.contains_key(id));
            self.aces_stale = false;
            changed = true;
        } else {
            for &(_, key) in input.deleted() {
                self.alive.remove(&(key as u64));
                changed |= self.aces.remove(&(key as u64)).is_some();
            }
            for (slot, key) in input.touched() {
                let id = key as u64;
                let next = self.read_ace(input, slot);
                if !self.first_seen.contains_key(&id) {
                    self.first_seen.insert(id, hour);
                }
                self.note_death(id, &next, hour);
                if self.aces.get(&id) != Some(&next) {
                    self.aces.insert(id, next);
                    changed = true;
                }
            }
        }
        changed
    }

    fn update_equipment(&mut self, input: &In<'_>, ace_wings: &HashSet<u64>) -> bool {
        if !input.complete() {
            let was_fresh = !self.equip_stale;
            self.equip_stale = true;
            return was_fresh || input.moved;
        }
        if input.whole || self.equip_stale {
            self.wing_equipment.clear();
            for (slot, key) in input.rows() {
                let wing = (key >> 32) as u64;
                let ordinal = key as u32;
                let variant = input.number(self.fields.variant, slot).unwrap_or(0) as u64;
                self.wing_equipment.entry(wing).or_default().insert(ordinal, variant);
            }
            self.equip_stale = false;
            return true;
        }
        let mut changed = input.moved;
        for &(_, key) in input.deleted() {
            let wing = (key >> 32) as u64;
            let ordinal = key as u32;
            if let Some(entries) = self.wing_equipment.get_mut(&wing) {
                if entries.remove(&ordinal).is_some() && ace_wings.contains(&wing) {
                    changed = true;
                }
                if entries.is_empty() {
                    self.wing_equipment.remove(&wing);
                }
            }
        }
        for (slot, key) in input.touched() {
            let wing = (key >> 32) as u64;
            let ordinal = key as u32;
            let variant = input.number(self.fields.variant, slot).unwrap_or(0) as u64;
            let entry = self.wing_equipment.entry(wing).or_default();
            if entry.insert(ordinal, variant) != Some(variant) && ace_wings.contains(&wing) {
                changed = true;
            }
        }
        changed
    }

    fn resolve_country(&self, at: &Hour<'_>, holders: &Holders, raw: u32) -> Result<(Cell, Cell, Cell), String> {
        if raw == 0 {
            return Err(NO_COUNTRY_LINK.to_owned());
        }
        let slot = self.designs.slot(at, raw)?;
        let Some(country) = holders.country(slot) else {
            return Err(NO_COUNTRY_LINK.to_owned());
        };
        Ok((country.cells[0].clone(), Cell::Text(known_text(country.key.as_str())), country.cells[2].clone()))
    }

    fn resolve_wing_name(&self, wings: &In<'_>, wing_id: u64) -> TextValue {
        if wing_id == 0 {
            return known_text(NO_WING);
        }
        if !wings.complete() {
            return TextValue::NotRecorded(reason(&wings.refusal()));
        }
        let Some(slot) = wings.find(u128::from(wing_id)) else {
            return TextValue::NotRecorded(reason(NO_WING_ROW));
        };
        match wings.opaque::<Option<Vec<u8>>>(self.fields.wing_name, slot) {
            None | Some(Ok(None)) => TextValue::NotRecorded(reason(NO_WING_NAME)),
            Some(Ok(Some(bytes))) => match display_text(&bytes, "Air wing name") {
                Ok(Some(text)) => known_text(&text),
                Ok(None) => TextValue::NotRecorded(reason(NO_WING_NAME)),
                Err(why) => TextValue::NotRecorded(reason(&why)),
            },
            Some(Err(_)) => TextValue::NotRecorded(reason("This air wing's name could not be read from the recording")),
        }
    }

    fn resolve_aircraft(&mut self, at: &Hour<'_>, holders: &Holders, wings: &In<'_>, equip: &In<'_>, wing_id: u64) -> ((TextValue, Cell), NameKey) {
        let refused = |why: &str| NameKey::List(vec![NameKey::Code(AIRCRAFT_REFUSED), NameKey::Recorded(Arc::from(why))]);
        let early = if wing_id == 0 {
            Some(NameKey::Code(NO_AIRCRAFT))
        } else if !equip.complete() {
            Some(refused(&equip.refusal()))
        } else if !wings.complete() {
            Some(refused(&wings.refusal()))
        } else if wings.find(u128::from(wing_id)).is_none() {
            Some(refused(NO_WING_ROW))
        } else {
            match self.wing_equipment.get(&wing_id) {
                Some(by_ord) if !by_ord.is_empty() => None,
                _ => Some(NameKey::Code(NO_AIRCRAFT)),
            }
        };
        let (key, designs) = match early {
            Some(key) => (key, Vec::new()),
            None => {
                let variants: Vec<u64> = self.wing_equipment.get(&wing_id).map(|by_ord| by_ord.values().copied().collect()).unwrap_or_default();
                let (designs, keys): (Vec<Design>, Vec<NameKey>) = variants.into_iter().map(|variant| self.designs.design_keyed(at, holders, variant)).unzip();
                (NameKey::List(vec![NameKey::Code(DESIGNED), NameKey::List(keys)]), designs)
            }
        };
        let mut held = designs.into_iter();
        let cells = aircraft_cells(&key, |_| held.next()).expect("an aircraft key the fold just made reads");
        (cells, key)
    }

    fn killer_country(&self, at: &Hour<'_>, holders: &Holders, raw: u32, died: i32) -> (Result<String, String>, NameKey) {
        match self.resolve_country(at, holders, raw) {
            Ok((name, key, _)) => {
                let tag = match &key {
                    Cell::Text(TextValue::Known(text)) if !text.as_str().starts_with('#') => Some(text.as_str().split_once('#').map_or(text.as_str(), |(tag, _)| tag).to_owned()),
                    _ => None,
                };
                match tag {
                    Some(tag) => (country_part(Ok(&self.identities.at(&tag, died).cells()[0])), NameKey::List(vec![NameKey::Recorded(Arc::from(tag)), NameKey::Hour(died)])),
                    None => (country_part(Ok(&name)), NameKey::List(vec![NameKey::Code(UNNAMED)])),
                }
            }
            Err(why) => {
                let key = NameKey::List(vec![NameKey::Code(COUNTRY_REFUSED), NameKey::Recorded(Arc::from(why.as_str()))]);
                (country_part(Err(why)), key)
            }
        }
    }

    fn captured_country(&self, key: &NameKey) -> Option<Result<String, String>> {
        Some(match key.list() {
            [NameKey::Code(UNNAMED)] => country_part(Ok(&Cell::Empty)),
            [NameKey::Code(COUNTRY_REFUSED), why] => country_part(Err(why.text()?.to_owned())),
            [NameKey::Recorded(tag), NameKey::Hour(died)] => country_part(Ok(&self.identities.at(tag, *died).cells()[0])),
            _ => return None,
        })
    }

    fn resolve_killer(&mut self, at: &Hour<'_>, holders: &Holders, id: u64, entry: &AceEntry, by_id: &HashMap<u64, (TextValue, NameKey)>) -> (Cell, NameKey) {
        if entry.alive {
            return (Cell::Empty, NameKey::Code(NO_KILLER));
        }
        let death = match &entry.death {
            Ok(Some(death)) => death,
            Ok(None) => return (Cell::Empty, NameKey::Code(NO_KILLER)),
            Err(why) => return (Cell::Text(TextValue::NotRecorded(reason(why))), NameKey::List(vec![NameKey::Code(DEATH_UNREAD), NameKey::Recorded(Arc::from(why.as_str()))])),
        };
        let (ace_part, ace_key) = if death.killer_ace != 0 {
            let held = by_id.get(&death.killer_ace);
            (Some(ace_part(held.map(|(name, _)| name))), held.map_or(NameKey::Code(OFF_ROSTER), |(_, key)| key.clone()))
        } else {
            (None, NameKey::Code(NONE))
        };
        let (country_part, country_key) = if death.killer_country != 0 {
            let kept = self.deaths.get(&id).cloned();
            let captured = kept.as_ref().and_then(|kept| kept.country.as_ref()).and_then(|key| Some((self.captured_country(key)?, key.clone())));
            match (captured, kept) {
                (Some((part, key)), _) => (Some(part), key),
                (None, Some(kept)) => {
                    let (part, key) = self.killer_country(at, holders, death.killer_country, kept.at);
                    self.deaths.insert(id, Death { country: Some(key.clone()), ..kept });
                    (Some(part), key)
                }
                (None, None) => {
                    let (part, key) = self.killer_country(at, holders, death.killer_country, at.hour);
                    (Some(part), key)
                }
            }
        } else {
            (None, NameKey::List(vec![NameKey::Code(NONE)]))
        };
        (killer_text(ace_part, country_part), NameKey::List(vec![NameKey::Code(KILLED), ace_key, country_key]))
    }
    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for Aces {
    fn hour(&mut self, at: &Hour<'_>) {
        if std::mem::take(&mut self.handed) {
            self.designs.forget();
            self.wing_equipment.clear();
        } else if at.fresh {
            self.reset_stretch();
        }
        let held = at.holders();
        let holding = held.holding();
        let holders_changed = holding.version() != self.seen_holders || held.renamed() || held.whole() || !held.changed().is_empty();
        self.seen_holders = holding.version();
        let design_changes = self.designs.changes(at, holders_changed);

        let aces_in = at.input(AIR_ACES);
        let wings_in = at.input(AIR_WINGS);
        let equip_in = at.input(WING_EQUIPMENT);

        let aces_changed = self.update_aces(&aces_in, at.hour);
        let ace_wings: HashSet<u64> = self.aces.values().map(|e| e.assigned_wing).filter(|&w| w != 0).collect();
        let equip_changed = self.update_equipment(&equip_in, &ace_wings);
        let wings_complete = wings_in.complete();
        let wings_changed = wings_in.whole
            || wings_in.moved
            || self.prev_wings_complete != Some(wings_complete)
            || (!wings_in.quiet() && wings_in.deleted().iter().copied().chain(wings_in.touched()).any(|(_, key)| ace_wings.contains(&(key as u64))));
        self.prev_wings_complete = Some(wings_complete);
        let links_in = at.input(LINKS);
        let links_changed = links_in.whole || links_in.moved || !links_in.quiet();

        let refusal = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!aces_in.complete()).then(|| aces_in.refused("Aces are")));
        if let Some(why) = refusal {
            if !self.refused || aces_in.moved || at.input(0).moved {
                self.refuse(&why);
            }
            return;
        }

        let recovered = self.refused;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }

        let variants_dirty = !design_changes.variants.is_empty()
            && ace_wings.iter().any(|wing| self.wing_equipment.get(wing).is_some_and(|by_ord| by_ord.values().any(|v| design_changes.variants.contains(v))));
        let dirty = recovered || aces_changed || equip_changed || wings_changed || links_changed || holders_changed || design_changes.all || variants_dirty;
        if !dirty {
            return;
        }

        let live: BTreeSet<u64> = self.aces.keys().copied().collect();
        let gone: Vec<u64> = self.shown.ids().filter(|id| !live.contains(id)).collect();
        for id in gone {
            self.shown.remove(id);
            self.deaths.remove(&id);
            self.keyed.forget(&RowKey::new(format!("ace#{id}")));
        }

        let entries: Vec<(u64, AceEntry)> = self.aces.iter().map(|(&id, entry)| (id, entry.clone())).collect();
        let names_by_id: HashMap<u64, (TextValue, NameKey)> = entries
            .iter()
            .map(|(id, entry)| {
                let key = name_key(entry);
                let name = name_of_key(&self.names, &key).expect("a name key the fold just made reads");
                (*id, (name, key))
            })
            .collect();
        let mut unplaced = 0_u32;

        for (id, entry) in &entries {
            let (name, name_key) = names_by_id.get(id).cloned().expect("every ace on the roster is named");
            let callsign = match display_text(&entry.callsign, "Ace callsign") {
                Ok(Some(text)) => Cell::Text(known_text(&text)),
                Ok(None) => Cell::Empty,
                Err(why) => Cell::Text(TextValue::NotRecorded(reason(&why))),
            };
            let (country, country_tag, flag) = match self.resolve_country(at, held, entry.country) {
                Ok(resolved) => resolved,
                Err(why) => {
                    unplaced = unplaced.saturating_add(1);
                    (Cell::Text(TextValue::NotRecorded(reason(&why))), Cell::Empty, Cell::Empty)
                }
            };
            let tag = match &country_tag {
                Cell::Text(text) => text.text().map(|t| t.as_str().split_once('#').map_or(t.as_str(), |(tag, _)| tag)),
                _ => None,
            };
            let portrait_key = portrait_key(tag, entry);
            let portrait = portrait_of(&self.definitions, &portrait_key).expect("a portrait key the fold just made reads");
            let wing = Cell::Text(self.resolve_wing_name(&wings_in, entry.assigned_wing));
            let ((aircraft, aircraft_art), aircraft_key) = self.resolve_aircraft(at, held, &wings_in, &equip_in, entry.assigned_wing);
            let since = match self.first_seen.get(id) {
                Some(&hour) => Cell::Value(Value::known(Fixed::from(i64::from(hour)))),
                None => Cell::Value(Value::NotRecorded(reason("First sighting not recorded"))),
            };
            let status = Cell::Text(known_text(if entry.alive { "Alive" } else { "Killed" }));
            let killed = match self.deaths.get(id) {
                _ if entry.alive => Cell::Empty,
                Some(death) if death.dated => Cell::Value(Value::known(Fixed::from(i64::from(death.at)))),
                _ => Cell::Value(Value::NotRecorded(reason(FIRST_READ_KILLED))),
            };
            let (killer, killer_key) = self.resolve_killer(at, held, *id, entry, &names_by_id);
            let row = RowKey::new(format!("ace#{id}"));
            self.keyed.set(&row, NameKey::List(vec![name_key, portrait_key, aircraft_key, killer_key]));

            self.shown.set(
                *id,
                row,
                vec![
                    Cell::Text(name),
                    portrait,
                    callsign,
                    country,
                    country_tag,
                    flag,
                    wing,
                    Cell::Text(aircraft),
                    aircraft_art,
                    since,
                    status,
                    killed,
                    killer,
                ],
            );
        }

        let refused_pop = (unplaced > 0).then(|| reason(UNPLACED_WHY));
        self.shown.populate(Population { refused: refused_pop, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.handed = false;
        self.reset_stretch();
        self.refuse(why);
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.handed = !seam.missed();
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.first_seen.settle();
        self.deaths.settle();
        self.alive.settle();
        self.keyed.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.first_seen.settle();
        self.deaths.settle();
        self.alive.settle();
        self.keyed.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.first_seen.settle();
        self.deaths.settle();
        self.alive.settle();
        self.keyed.settle();
        self.shown.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn settle_day(&mut self) {
        self.shown.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.shown.view()
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.shown.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.first_seen.export(FIRST_SEEN, out, put_hour) && self.deaths.export(DEATHS, out, put_death) && self.alive.export(ALIVE, out, put_alive) && self.keyed.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, FIRST_SEEN, DEATHS, ALIVE, handover::KEYS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the aces' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("aces' fields", bytes, |r| r.bool())?;
        self.prev_wings_complete = None;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.first_seen.import(FIRST_SEEN, records, hour_of)?;
        self.deaths.import(DEATHS, records, death_of)?;
        self.alive.import(ALIVE, records, alive_of)?;
        self.handed = true;
        self.keyed.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let first_seen = self.first_seen.changed(FIRST_SEEN, out, put_hour);
        let deaths = self.deaths.changed(DEATHS, out, put_death);
        let alive = self.alive.changed(ALIVE, out, put_alive);
        let keyed = self.keyed.changed(out);
        scalars && shown && first_seen && deaths && alive && keyed
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(&self.keyed)
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }
}

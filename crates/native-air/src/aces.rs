use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::designs::{self, Designs};
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept, Scalars};
use dataset::rows::{Population, reason};
use dataset::{ART, Arg, Cadence, CellKind, ColumnSpec, Descriptor, NAME, Names, Shape, Shown, State};
use replay_data::rows::{AceDeath, AirAcePresentation, TableId};
use widget_core::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_core::{Bound, Fixed, Format, Text, TextValue, Value};

pub const CALLSIGN: ColumnSpec = ColumnSpec::new("callsign", CellKind::Text, "The ace's recorded callsign, when non-empty").label("Callsign");
pub const COUNTRY: ColumnSpec = ColumnSpec::new("country", CellKind::Text, "The ace's owning country name at this hour, from the recording's identities").label("Country");
pub const COUNTRY_TAG: ColumnSpec = ColumnSpec::new("country-tag", CellKind::Text, "The owning country's tag and holder slot (TAG#slot)").label("Country tag");
pub const FLAG: ColumnSpec = ColumnSpec::new("flag", CellKind::Art, "The owning country's flag handle").label("Flag");
pub const WING: ColumnSpec = ColumnSpec::new("wing", CellKind::Text, "The assigned air wing's recorded name, or No wing when unassigned").label("Air wing");
pub const AIRCRAFT: ColumnSpec = ColumnSpec::new("aircraft", CellKind::Text, "The assigned wing's aircraft design names in equipment order, or None when unassigned").label("Aircraft");
pub const AIRCRAFT_ART: ColumnSpec = ColumnSpec::new("aircraft-art", CellKind::Art, "The assigned wing's first aircraft equipment icon handle").label("Aircraft icon");
pub const SINCE: ColumnSpec = ColumnSpec::new("since", CellKind::Value, "The first game hour in this stretch the ace appeared in AirAces (an upper bound of when it became an ace)").label("Ace since").unit("hour");
pub const STATUS: ColumnSpec = ColumnSpec::new("status", CellKind::Text, "Alive or Killed from AirAces.alive").label("Status");
pub const KILLER: ColumnSpec = ColumnSpec::new("killer", CellKind::Text, "The killer ace and/or country when the ace is killed and recorded").label("Killed by");

pub static ACES: Descriptor = Descriptor {
    name: "air.aces",
    version: 2,
    title: "Aces",
    shape: Shape::Table,
    key: "One row per recorded ace (ace#<id>) with name, portrait, callsign, country, assigned air wing, aircraft, first hour witnessed in this stretch, status and killer",
    columns: &[NAME, ART, CALLSIGN, COUNTRY, COUNTRY_TAG, FLAG, WING, AIRCRAFT, AIRCRAFT_ART, SINCE, STATUS, KILLER],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while TagHolders or AirAces is not complete; ace full names format through ACE_FULL_NAME in the recording's names and fall back to partial given+surname with why when unavailable; ace portraits resolve through the recording's sprite catalogue and are empty when unresolved; an ace whose owner country has no link or holder shows its country as not recorded and is counted as unplaced; wing name and aircraft show as not recorded naming the refusal when AirWings or WingEquipment is not complete",
};

const ACE_FIELDS: [&str; 8] = ["country", "assigned_wing", "alive", "death", "name", "surname", "callsign", "presentation"];
const DESIGNS_AT: usize = HOLDER_TABLES.len();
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
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(Aces::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const NO_COUNTRY_LINK: &str = "Ace owner country has no resolved recorded holder at this hour";
const UNPLACED_WHY: &str = "Some aces could not be placed on a country because their owner country has no resolved holder at this hour";
const NO_WING_ROW: &str = "Assigned air wing is not recorded at this hour";
const NO_WING_NAME: &str = "Air wing name is not recorded at this hour";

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
    Text::new(value).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds blank text here")), TextValue::Known)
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
            Err(_) => partial_text(&fallback, "ACE_FULL_NAME formatted to blank text"),
        },
        Ok(None) => partial_text(&fallback, "ACE_FULL_NAME is absent from the recording's names"),
        Err(why) => partial_text(&fallback, &why),
    }
}

fn ace_portrait(tag: Option<&str>, entry: &AceEntry, definitions: &Definitions) -> Cell {
    let Some(tag) = tag else { return Cell::Empty };
    let Ok(name) = std::str::from_utf8(&entry.name) else { return Cell::Empty };
    let Ok(surname) = std::str::from_utf8(&entry.surname) else { return Cell::Empty };
    let direct = format!("GFX_{tag}_ace_{name}_{surname}");
    match definitions.sprite(&direct) {
        Ok(Some(_)) => return Cell::Art(dataset::art::sprite(&direct, tag)),
        Ok(None) => {}
        Err(_) => return Cell::Empty,
    }
    let Ok(Some(pres)) = &entry.presentation else { return Cell::Empty };
    let Some(pool) = &pres.portrait else { return Cell::Empty };
    let mut culture_pool: Vec<String> = Vec::new();
    if pool.cached.is_none() {
        let Some(culture) = pool.culture.as_deref().and_then(|b| std::str::from_utf8(b).ok()) else {
            return Cell::Empty;
        };
        let gender = if pres.gender == 0 { "m" } else { "f" };
        for index in 0..256 {
            let candidate = format!("GFX_{culture}_ace_{gender}_{index}");
            match definitions.sprite(&candidate) {
                Ok(Some(_)) => culture_pool.push(candidate),
                Ok(None) => break,
                Err(_) => return Cell::Empty,
            }
        }
    }
    if culture_pool.is_empty() {
        let Some(key) = pool.cached.as_deref().or(pool.fallback.as_deref()).and_then(|b| std::str::from_utf8(b).ok()) else {
            return Cell::Empty;
        };
        if matches!(definitions.sprite(key), Ok(Some(_))) {
            Cell::Art(dataset::art::sprite(key, tag))
        } else {
            Cell::Empty
        }
    } else {
        let index = pres.pool_index % (culture_pool.len() as i32);
        match usize::try_from(index).ok().and_then(|at| culture_pool.get(at)) {
            Some(key) => Cell::Art(dataset::art::sprite(key, tag)),
            None => Cell::Empty,
        }
    }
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
    shown: Shown<u64>,
    designs: Designs,
    fields: Fields,
    aces: BTreeMap<u64, AceEntry>,
    first_seen: Kept<u64, i32>,
    wing_equipment: HashMap<u64, BTreeMap<u32, u64>>,
    seen_holders: u64,
    aces_stale: bool,
    equip_stale: bool,
    refused: bool,
    told: Scalars,
}

const SCALARS: u8 = handover::OWN;
const FIRST_SEEN: u8 = handover::OWN + 1;

fn put_hour(hour: &i32, w: &mut Writer) {
    w.i64(i64::from(*hour));
}

fn hour_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

impl Aces {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            designs: Designs::new(Arc::clone(&names), Arc::clone(&definitions), DESIGNS_AT),
            names,
            definitions,
            shown: Shown::new(state_columns()),
            fields: Fields::new(),
            aces: BTreeMap::new(),
            first_seen: Kept::new(),
            wing_equipment: HashMap::new(),
            seen_holders: u64::MAX,
            aces_stale: true,
            equip_stale: true,
            refused: false,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.bool(self.refused))
    }

    fn reset_stretch(&mut self) {
        self.aces.clear();
        self.first_seen.clear();
        self.wing_equipment.clear();
        self.designs.forget();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(None);
        self.seen_holders = u64::MAX;
        self.aces_stale = true;
        self.equip_stale = true;
        self.refused = false;
    }

    fn read_ace(&self, input: &In<'_>, slot: u32) -> AceEntry {
        let f = &self.fields.ace;
        let death = match input.opaque::<Option<AceDeath>>(f[3], slot) {
            Some(Ok(death)) => Ok(death),
            Some(Err(error)) => Err(format!("Ace death record does not decode: {error}")),
            None => Ok(None),
        };
        let presentation = match input.opaque::<Option<AirAcePresentation>>(f[7], slot) {
            Some(Ok(pres)) => Ok(pres),
            Some(Err(error)) => Err(format!("Ace presentation does not decode: {error}")),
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
                self.aces.insert(id, self.read_ace(input, slot));
                if !self.first_seen.contains_key(&id) {
                    self.first_seen.insert(id, hour);
                }
            }
            self.aces_stale = false;
            changed = true;
        } else {
            for &(_, key) in input.deleted() {
                changed |= self.aces.remove(&(key as u64)).is_some();
            }
            for (slot, key) in input.touched() {
                let id = key as u64;
                let next = self.read_ace(input, slot);
                if !self.first_seen.contains_key(&id) {
                    self.first_seen.insert(id, hour);
                }
                if self.aces.get(&id) != Some(&next) {
                    self.aces.insert(id, next);
                    changed = true;
                }
            }
        }
        changed
    }

    fn update_equipment(&mut self, input: &In<'_>) -> bool {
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
                changed |= entries.remove(&ordinal).is_some();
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
            if entry.insert(ordinal, variant) != Some(variant) {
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
            return known_text("No wing");
        }
        if !wings.complete() {
            return TextValue::NotRecorded(reason(&wings.refusal(TableId::AirWings)));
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
            Some(Err(error)) => TextValue::NotRecorded(reason(&format!("Air wing name does not decode: {error}"))),
        }
    }

    fn resolve_aircraft(&mut self, at: &Hour<'_>, holders: &Holders, wings: &In<'_>, equip: &In<'_>, wing_id: u64) -> (TextValue, Cell) {
        if wing_id == 0 {
            return (known_text("None"), Cell::Empty);
        }
        if !equip.complete() {
            return (TextValue::NotRecorded(reason(&equip.refusal(TableId::WingEquipment))), Cell::Empty);
        }
        if !wings.complete() {
            return (TextValue::NotRecorded(reason(&wings.refusal(TableId::AirWings))), Cell::Empty);
        }
        if wings.find(u128::from(wing_id)).is_none() {
            return (TextValue::NotRecorded(reason(NO_WING_ROW)), Cell::Empty);
        }
        let variants: Vec<u64> = match self.wing_equipment.get(&wing_id) {
            Some(by_ord) if !by_ord.is_empty() => by_ord.values().copied().collect(),
            _ => return (known_text("None"), Cell::Empty),
        };
        let mut names: Vec<String> = Vec::with_capacity(variants.len());
        let mut partial_why: Option<String> = None;
        let mut missing_why: Option<String> = None;
        let mut first_art = Cell::Empty;
        for (index, variant) in variants.into_iter().enumerate() {
            let design = self.designs.design(at, holders, variant);
            if index == 0 {
                first_art = design.art_cell();
            }
            match design.name {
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
            TextValue::NotRecorded(reason(missing_why.as_deref().unwrap_or("Aircraft not recorded")))
        } else if let Some(why) = missing_why.or(partial_why) {
            partial_text(&names.join(" · "), &why)
        } else {
            known_text(&names.join(" · "))
        };
        (text, first_art)
    }

    fn resolve_killer(&self, at: &Hour<'_>, holders: &Holders, entry: &AceEntry, names_by_id: &HashMap<u64, TextValue>) -> Cell {
        if entry.alive {
            return Cell::Empty;
        }
        let death = match &entry.death {
            Ok(Some(death)) => death,
            Ok(None) => return Cell::Empty,
            Err(why) => return Cell::Text(TextValue::NotRecorded(reason(why))),
        };
        let ace_part = if death.killer_ace != 0 {
            match names_by_id.get(&death.killer_ace).and_then(TextValue::text) {
                Some(text) => Some(Ok(text.as_str().to_owned())),
                None => Some(Err("Killer ace is not on the roster at this hour".to_owned())),
            }
        } else {
            None
        };
        let country_part = if death.killer_country != 0 {
            match self.resolve_country(at, holders, death.killer_country) {
                Ok((Cell::Text(text), _, _)) => text.text().map(|t| Ok(t.as_str().to_owned())).or_else(|| Some(Err("Killer country name is not recorded".to_owned()))),
                Ok(_) => Some(Err("Killer country name is not recorded".to_owned())),
                Err(why) => Some(Err(why)),
            }
        } else {
            None
        };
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

    fn refuse(&mut self, why: &str) {
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

impl Fold for Aces {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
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
        let equip_changed = self.update_equipment(&equip_in);
        let wings_changed = wings_in.whole || wings_in.moved || !wings_in.quiet();

        let refusal = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!aces_in.complete()).then(|| format!("Aces are not known at this hour: {}", aces_in.refusal(TableId::AirAces))));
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

        let dirty = recovered || aces_changed || equip_changed || wings_changed || holders_changed || design_changes.all || !design_changes.variants.is_empty();
        if !dirty {
            return;
        }

        let live: BTreeSet<u64> = self.aces.keys().copied().collect();
        let gone: Vec<u64> = self.shown.ids().filter(|id| !live.contains(id)).collect();
        for id in gone {
            self.shown.remove(id);
        }

        let entries: Vec<(u64, AceEntry)> = self.aces.iter().map(|(&id, entry)| (id, entry.clone())).collect();
        let names_by_id: HashMap<u64, TextValue> = entries.iter().map(|(id, entry)| (*id, full_name(&entry.name, &entry.surname, &self.names))).collect();
        let mut unplaced = 0_u32;

        for (id, entry) in &entries {
            let name = names_by_id.get(id).cloned().unwrap_or_else(|| TextValue::NotRecorded(reason("Ace name is not recorded")));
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
            let portrait = ace_portrait(tag, entry, &self.definitions);
            let wing = Cell::Text(self.resolve_wing_name(&wings_in, entry.assigned_wing));
            let (aircraft, aircraft_art) = self.resolve_aircraft(at, held, &wings_in, &equip_in, entry.assigned_wing);
            let since = match self.first_seen.get(id) {
                Some(&hour) => Cell::Value(Value::known(Fixed::from(i64::from(hour)))),
                None => Cell::Value(Value::NotRecorded(reason("First sighting not recorded"))),
            };
            let status = Cell::Text(known_text(if entry.alive { "Alive" } else { "Killed" }));
            let killer = self.resolve_killer(at, held, entry, &names_by_id);

            self.shown.set(
                *id,
                RowKey::new(format!("ace#{id}")),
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
                    killer,
                ],
            );
        }

        let refused_pop = (unplaced > 0).then(|| reason(UNPLACED_WHY));
        self.shown.populate(Population { refused: refused_pop, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.reset_stretch();
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.first_seen.settle();
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.first_seen.settle();
        self.shown.settle()

    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.first_seen.export(FIRST_SEEN, out, put_hour)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, FIRST_SEEN])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the aces' loose fields are not one record".to_owned());
        };
        self.refused = handover::read("aces' fields", bytes, |r| r.bool())?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.first_seen.import(FIRST_SEEN, records, hour_of)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let first_seen = self.first_seen.changed(FIRST_SEEN, out, put_hour);
        scalars && shown && first_seen
    }
}

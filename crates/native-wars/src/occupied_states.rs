use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::{OccupationGroupLaw, TableId};
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};

const fn percent(key: &'static str, label: &'static str, meaning: &'static str) -> ColumnSpec {
    ColumnSpec::new(key, CellKind::Value, meaning).label(label).unit("%").decimals(5)
}

pub const NAME: ColumnSpec = ColumnSpec::new("name", CellKind::Text, "The state's name: the custom name the game stored for it, else the name its owner gave it, else the localised template name from the recording's state definitions, or that name's key where the recording's localisation has no entry for it; otherwise State and its recorded id, partial, with why");
pub const OWNER: ColumnSpec = ColumnSpec::new("owner", CellKind::Text, "The name of the country that owns the state at the hour, from the recording's own content and identities").label("Owner");
pub const OWNER_ART: ColumnSpec = ColumnSpec::new("owner-art", CellKind::Art, "The owner's recorded flag chain at the hour");
pub const RESISTANCE: ColumnSpec = percent("resistance", "Resistance", "The state's resistance in percent; the recording holds hundred-thousandths of a percent");
pub const COMPLIANCE: ColumnSpec = percent("compliance", "Compliance", "The state's compliance in percent; the recording holds hundred-thousandths of a percent");
pub const OCCUPIER: ColumnSpec = ColumnSpec::new("occupier", CellKind::Text, "The name of the country that controls the state at the hour, from the recording's own content and identities").label("Occupier");
pub const OCCUPIER_ART: ColumnSpec = ColumnSpec::new("occupier-art", CellKind::Art, "The occupier's recorded flag chain at the hour");
pub const LAW: ColumnSpec = ColumnSpec::new("law", CellKind::Text, "The occupation law in force in the state, localised from its recorded token: the state's own law, else the law the occupier set for the occupied country, else the fallback law when the occupier set none for it, else the occupier's default law where its admission rules, read from the recording's content and DLC set and the occupier's ruling party, allow it; not recorded naming why when those rules name any other condition").label("Occupation Law");
pub const GARRISON: ColumnSpec = ColumnSpec::new("garrison", CellKind::Value, "The garrison the state requires, from StateGarrisons.garrison_required in hundred-thousandths; not applicable, naming why, when the occupier's complete garrison records hold none for the state").label("Garrison").decimals(5);
pub const STRENGTH: ColumnSpec = ColumnSpec::new("garrison-strength", CellKind::Value, "The garrison's strength in percent, from the derived GarrisonStrengths figure (hundred-thousandths of the whole); not recorded naming why the derivation could not give it").label("Garrison Strength").unit("%").decimals(5);
pub const REQUIRED: ColumnSpec = ColumnSpec::new("required-manpower", CellKind::Value, "The manpower the garrison requires, from StateGarrisons.required_manpower").label("Required Manpower");
pub const ASSIGNED: ColumnSpec = ColumnSpec::new("assigned-manpower", CellKind::Value, "The manpower assigned to the garrison: the sum of the state's StateAssignedManpower amounts, zero where it has none").label("Assigned Manpower");
pub const RESISTANCE_SPEED: ColumnSpec = ColumnSpec::new("resistance-speed", CellKind::Value, "The daily change of the state's resistance in percentage points; the recording holds hundred-thousandths").label("Resistance Speed").unit("pp Per Day").decimals(5);
pub const COMPLIANCE_SPEED: ColumnSpec = ColumnSpec::new("compliance-speed", CellKind::Value, "The daily change of the state's compliance in percentage points; the recording holds hundred-thousandths").label("Compliance Speed").unit("pp Per Day").decimals(5);
pub const OCCUPIED: ColumnSpec = ColumnSpec::new("occupied", CellKind::Text, "The name of the occupied country the state's resistance acts for, from StateResistance.country, which can differ from the owner").label("Occupied Country");
pub const OCCUPIER_KEY: ColumnSpec = ColumnSpec::new("occupier-key", CellKind::Text, "The occupier's tag#slot at the hour, the key a country filter matches");
pub const OCCUPIED_KEY: ColumnSpec = ColumnSpec::new("occupied-key", CellKind::Text, "The occupied country's tag#slot at the hour, the key a country filter matches");

pub static OCCUPIED_STATES: Descriptor = Descriptor {
    name: "wars.occupied-states",
    version: 1,
    title: "Occupied states",
    shape: Shape::Table,
    key: "The state's recorded id (state#id); one row for every state whose resistance is active against an occupied country at the hour",
    columns: &[NAME, OWNER, OWNER_ART, RESISTANCE, COMPLIANCE, OCCUPIER, OCCUPIER_ART, LAW, GARRISON, STRENGTH, REQUIRED, ASSIGNED, RESISTANCE_SPEED, COMPLIANCE_SPEED, OCCUPIED, OCCUPIER_KEY, OCCUPIED_KEY],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An owner or occupier the recording cannot name is not recorded with why (no country link, no holder, or who holds each tag not known); a state without recorded custom_name or owner_name resolves through the recording's state definitions and names, showing State <id> as partial with why when missing; a state that States does not hold is not shown and is counted, and the table says so; the hour is refused, naming why, while StateResistance, States or CountryLinks is not complete",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &OCCUPIED_STATES,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::StateResistance, columns: &["country", "level", "speed", "compliance", "compliance_speed", "active"], keyed: true },
        Input { table: TableId::States, columns: &["owner", "controller", "custom_name", "owner_name"], keyed: true },
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
        Input { table: TableId::StateOccupationLaws, columns: &["name"], keyed: true },
        Input { table: TableId::OccupationSettings, columns: &["default_law_present", "law", "group_laws", "fallback_law"], keyed: true },
        Input { table: TableId::StateGarrisons, columns: &["occupied", "required_manpower", "garrison_required"], keyed: true },
        Input { table: TableId::GarrisonStrengths, columns: &["strength", "reason"], keyed: true },
        Input { table: TableId::StateAssignedManpower, columns: &["occupied", "amount"], keyed: true },
        Input { table: TableId::PoliticalParties, columns: &["is_ruling", "token"], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(OccupiedStates::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)), facts, DATASET.inputs),
};

const RESISTANCE_AT: usize = 2;
const STATES_AT: usize = 3;
const LINKS_AT: usize = 4;
const JOINS_AT: [usize; 6] = [5, 6, 7, 8, 9, 10];
const UNSCALED: &str = "The recorded figure does not fit a number the table can show";

pub use dataset::definitions::{state_name, state_template_name};

pub fn occupied(country: Option<i64>, active: Option<i64>) -> bool {
    active.is_some_and(|active| active != 0) && country.is_some_and(|country| i32::try_from(country).is_ok_and(|country| country > 0))
}

pub fn percent_cell(raw: Option<i64>, missing: &str) -> Cell {
    Cell::Value(match raw {
        Some(raw) => Fixed::new(i128::from(raw), RESISTANCE.decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
        None => Value::NotRecorded(reason(missing)),
    })
}

pub fn unplaced(count: usize) -> Population {
    let refused = match count {
        0 => None,
        1 => Some(reason("1 occupied state is not shown: States holds no row for it at this hour")),
        n => Some(reason(&format!("{n} occupied states are not shown: States holds no row for them at this hour"))),
    };
    Population { refused, unplaced: 0, breakdown: None }
}

#[derive(Clone, Copy)]
struct Fields {
    country: usize,
    level: usize,
    speed: usize,
    compliance: usize,
    compliance_speed: usize,
    active: usize,
    owner: usize,
    controller: usize,
    custom: usize,
    named: usize,
    canonical: usize,
    law: usize,
    group_laws: usize,
    fallback: usize,
    default_present: usize,
    default_law: usize,
    garrison_occupied: usize,
    required: usize,
    garrison: usize,
    strength: usize,
    strength_reason: usize,
    assigned_occupied: usize,
    amount: usize,
    ruling: usize,
    party: usize,
}

const KNOWN_STRENGTH: i64 = 0;
const DEFAULT_LAW: &str = "The occupier's default law applies to this state where its admission rules allow it, and those name conditions other than the recorded DLC set and the occupier's government, which are not evaluated here";
const NO_GOVERNMENT: &str = "The occupier's default law is admitted by its government, and its ruling party is not recorded at this hour";
const NO_DEFAULT: &str = "The occupier set no law for this occupied country and its default law was not recorded";
const UNRESOLVED_KEY: &str = "The controller or occupied-country link is unresolved; the state's occupation-law key cannot be established";
const NO_GARRISON: &str = "The game keeps no garrison for this state at this hour: its occupier's complete garrison records hold none for it";
const GARRISON_UNREAD: &str = "The state's garrison figure was not recorded at this hour";

type Key = (u32, u32, u32);

#[derive(Default)]
struct Joins {
    overrides: HashMap<Key, Vec<u8>>,
    overrides_missing: Option<String>,
    fallbacks: HashMap<u32, Result<Vec<u8>, String>>,
    defaults: HashMap<u32, Option<Vec<u8>>>,
    governments: HashMap<u32, String>,
    governments_missing: Option<String>,
    settled: HashSet<u32>,
    settings_missing: Option<String>,
    failures: HashMap<u32, String>,
    groups: HashMap<(u32, u32), Option<Vec<u8>>>,
    garrisons: HashMap<Key, (u32, Option<i64>, Option<i64>)>,
    garrisons_missing: Option<String>,
    strengths: HashMap<(u32, u32), (Option<i64>, Option<i64>)>,
    strengths_missing: Option<String>,
    assigned: HashMap<Key, i64>,
    unresolved_assigned: HashSet<u32>,
    assigned_missing: Option<String>,
}

fn canonical(links: &In<'_>, f: &Fields, raw: Option<i64>) -> Option<u32> {
    let row = links.find(u128::try_from(raw.filter(|&raw| raw != 0)?).ok()?)?;
    links.number(f.canonical, row).and_then(|slot| u32::try_from(slot).ok())
}

fn missing(table: &In<'_>, id: TableId) -> Option<String> {
    (!table.complete()).then(|| table.refusal(id))
}

fn high(key: u128) -> u128 {
    key >> 64 & 0xffff_ffff
}

fn middle(key: u128) -> u128 {
    key >> 32 & 0xffff_ffff
}

impl Joins {
    fn read(f: &Fields, links: &In<'_>, tables: &[In<'_>; 6]) -> Joins {
        let [laws, settings, garrisons, strengths, assigned, parties] = tables;
        let slot = |raw: u128| canonical(links, f, i64::try_from(raw).ok());
        let mut joins = Joins {
            overrides_missing: missing(laws, TableId::StateOccupationLaws),
            settings_missing: missing(settings, TableId::OccupationSettings),
            garrisons_missing: missing(garrisons, TableId::StateGarrisons),
            strengths_missing: missing(strengths, TableId::GarrisonStrengths),
            assigned_missing: missing(assigned, TableId::StateAssignedManpower),
            governments_missing: missing(parties, TableId::PoliticalParties),
            ..Joins::default()
        };
        for (row, key) in parties.rows() {
            let ruling = parties.number(f.ruling, row).is_some_and(|ruling| ruling != 0);
            let (true, Some(country), Some(token)) = (ruling, slot(key >> 32), parties.text(f.party, row).and_then(|token| std::str::from_utf8(token).ok())) else { continue };
            joins.governments.insert(country, token.to_owned());
        }
        for (row, key) in laws.rows() {
            let (Some(controller), Some(occupied)) = (slot(high(key)), slot(middle(key))) else { continue };
            joins.overrides.insert((controller, occupied, key as u32), laws.text(f.law, row).unwrap_or_default().to_vec());
        }
        for (row, key) in settings.rows() {
            let Some(controller) = slot(key) else { continue };
            if !joins.settled.insert(controller) {
                joins.failures.insert(controller, "Occupation settings hold two rows for one country".to_owned());
                continue;
            }
            let fallback = match settings.recorded(f.fallback, row).then(|| settings.opaque::<Option<Vec<u8>>>(f.fallback, row)).flatten() {
                Some(Ok(Some(bytes))) => Ok(bytes),
                Some(Ok(None)) => Err("The native database fallback-law capture failed".to_owned()),
                Some(Err(_)) | None => Err("The native database fallback law is not recorded".to_owned()),
            };
            joins.fallbacks.insert(controller, fallback);
            let default = (settings.number(f.default_present, row) == Some(1)).then(|| settings.text(f.default_law, row).unwrap_or_default().to_vec()).filter(|law| !law.is_empty());
            joins.defaults.insert(controller, default);
            let laws = match settings.recorded(f.group_laws, row).then(|| settings.opaque::<Option<Vec<OccupationGroupLaw>>>(f.group_laws, row)).flatten() {
                Some(Ok(Some(laws))) => laws,
                Some(Ok(None)) => {
                    joins.failures.insert(controller, "The occupied-country law inventory capture failed".to_owned());
                    continue;
                }
                Some(Err(_)) | None => {
                    joins.failures.insert(controller, "The law set for this occupied country is not recorded".to_owned());
                    continue;
                }
            };
            for group in laws {
                let Some(occupied) = slot(u128::from(group.occupied)) else {
                    joins.failures.insert(controller, "The occupied-country law inventory has an unresolved country link".to_owned());
                    continue;
                };
                if joins.groups.insert((controller, occupied), group.law).is_some() {
                    joins.failures.insert(controller, "The occupied-country law inventory has duplicate canonical country links".to_owned());
                }
            }
        }
        for (row, key) in garrisons.rows() {
            let raw = middle(key) as u32;
            let occupied = garrisons.number(f.garrison_occupied, row).and_then(|raw| slot(u128::try_from(raw).ok()?));
            let (Some(controller), Some(occupied)) = (slot(u128::from(raw)), occupied) else { continue };
            joins.garrisons.insert((controller, occupied, key as u32), (raw, garrisons.number(f.required, row), garrisons.number(f.garrison, row)));
        }
        for (row, key) in strengths.rows() {
            let strength = strengths.recorded(f.strength, row).then(|| strengths.number(f.strength, row)).flatten();
            joins.strengths.insert((middle(key) as u32, key as u32), (strength, strengths.number(f.strength_reason, row)));
        }
        for (row, key) in assigned.rows() {
            let state = middle(key) as u32;
            let occupied = assigned.number(f.assigned_occupied, row).and_then(|raw| slot(u128::try_from(raw).ok()?));
            let (Some(controller), Some(occupied)) = (slot(high(key)), occupied) else {
                joins.unresolved_assigned.insert(state);
                continue;
            };
            *joins.assigned.entry((controller, occupied, state)).or_default() += assigned.number(f.amount, row).unwrap_or_default();
        }
        joins
    }

    fn law(&self, key: Option<Key>, names: &Names, definitions: &Definitions) -> TextValue {
        let token = |bytes: &[u8]| match std::str::from_utf8(bytes) {
            Ok(token) => names.text(token),
            Err(_) => TextValue::NotRecorded(reason("The recorded occupation-law key is not UTF-8")),
        };
        let not = |why: &str| TextValue::NotRecorded(reason(why));
        let Some(key @ (controller, occupied, _)) = key else { return not(UNRESOLVED_KEY) };
        let group = match (&self.settings_missing, self.failures.get(&controller), self.groups.get(&(controller, occupied))) {
            (Some(why), ..) | (None, Some(why), _) => Err(why.as_str()),
            (None, None, Some(law)) => Ok(Some(law.as_deref())),
            (None, None, None) if self.settled.contains(&controller) => Ok(None),
            (None, None, None) => Err("The occupier's occupation settings are missing"),
        };
        if matches!(group, Ok(None)) {
            return match self.fallbacks.get(&controller) {
                Some(Ok(bytes)) => token(bytes),
                Some(Err(why)) => not(why),
                None => not("The native database fallback law is missing"),
            };
        }
        if let Some(why) = &self.overrides_missing {
            return not(why);
        }
        if let Some(bytes) = self.overrides.get(&key) {
            return token(bytes);
        }
        match group {
            Ok(Some(Some(bytes))) => token(bytes),
            Err(why) => not(why),
            Ok(Some(None) | None) => match self.defaults.get(&controller) {
                Some(Some(bytes)) => match std::str::from_utf8(bytes).map(|law| definitions.occupation_law(law)) {
                    Ok(Ok(Some(law))) => match (law.admission.of(self.governments.get(&controller).map(String::as_str)), &law.admission) {
                        (Some(true), _) => token(bytes),
                        (None, dataset::definitions::Admission::Governments(_)) => not(self.governments_missing.as_deref().unwrap_or(NO_GOVERNMENT)),
                        (Some(false), _) => match self.fallbacks.get(&controller) {
                            Some(Ok(bytes)) => token(bytes),
                            Some(Err(why)) => not(why),
                            None => not("The native database fallback law is missing"),
                        },
                        (None, _) => not(DEFAULT_LAW),
                    },
                    Ok(Ok(None)) => not("The occupier's default law is not defined in the recording's content"),
                    Ok(Err(why)) => not(&why),
                    Err(_) => not("The recorded occupation-law key is not UTF-8"),
                },
                Some(None) => not(NO_DEFAULT),
                None => not("The occupier's occupation settings are missing"),
            },
        }
    }

    fn garrison(&self, key: Option<Key>) -> [Cell; 4] {
        let not = |why: &str| Cell::Value(Value::NotRecorded(reason(why)));
        let assigned = match (&self.assigned_missing, key) {
            (Some(why), _) => not(why),
            (None, Some((_, _, state))) if self.unresolved_assigned.contains(&state) => not("An assigned manpower row names a country with no recorded country link"),
            (None, Some(key)) => Cell::Value(Value::known(Fixed::from(self.assigned.get(&key).copied().unwrap_or_default()))),
            (None, None) => not(UNRESOLVED_KEY),
        };
        if let Some(why) = &self.garrisons_missing {
            return [not(why), not(why), not(why), assigned];
        }
        let Some((key, &(raw, required, garrison))) = key.and_then(|key| Some((key, self.garrisons.get(&key)?))) else {
            if key.is_none() {
                return [not(UNRESOLVED_KEY), not(UNRESOLVED_KEY), not(UNRESOLVED_KEY), assigned];
            }
            let none = || Cell::Value(Value::NotApplicable(reason(NO_GARRISON)));
            return [none(), none(), none(), assigned];
        };
        let strength = match (&self.strengths_missing, self.strengths.get(&(raw, key.2))) {
            (Some(why), _) => not(why),
            (None, Some(&(Some(strength), reason))) if reason.is_none_or(|reason| reason == KNOWN_STRENGTH) => percent_cell(strength.checked_mul(100), "The garrison's strength was not recorded at this hour"),
            (None, Some(_)) => not("Garrison strength needs complete equipment operands, assigned manpower and the recorded content strength factors"),
            (None, None) => not("The recording holds no garrison strength for this state at this hour"),
        };
        let fixed = |raw: Option<i64>, decimals: u8| match raw {
            Some(raw) => Fixed::new(i128::from(raw), decimals).map_or_else(|_| Value::NotRecorded(reason(UNSCALED)), Value::known),
            None => Value::NotRecorded(reason(GARRISON_UNREAD)),
        };
        [Cell::Value(fixed(garrison, GARRISON.decimals)), strength, Cell::Value(fixed(required, 0)), assigned]
    }
}

pub struct OccupiedStates {
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    state_names: HashMap<u32, TextValue>,
    shown: Shown<u32>,
    fields: Fields,
    joins: Joins,
    unplaced: BTreeSet<u32>,
    unheld: Option<String>,
    refused: bool,
}

impl Default for OccupiedStates {
    fn default() -> Self {
        Self::new(Arc::new(Names::default()), Arc::new(Definitions::default()))
    }
}

impl OccupiedStates {
    pub fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        let speed = Format::Number(NumberFormat::new(RESISTANCE_SPEED.decimals).signed().unit("pp Per Day"));
        let columns = OCCUPIED_STATES.columns.iter().map(|c| {
            let format = match c.key {
                _ if c.kind != CellKind::Value => None,
                "garrison" => Some(Format::Amount),
                "required-manpower" | "assigned-manpower" => Some(Format::Integer),
                "resistance-speed" | "compliance-speed" => Some(speed.clone()),
                _ => Some(Format::Percent2),
            };
            let column = Column::new(c.key, c.label);
            format.map_or(column.clone(), |format| column.format(format))
        });
        let (resistance, states) = (TableId::StateResistance, TableId::States);
        let fields = Fields {
            country: fold::column(resistance, "country"),
            level: fold::column(resistance, "level"),
            speed: fold::column(resistance, "speed"),
            compliance: fold::column(resistance, "compliance"),
            compliance_speed: fold::column(resistance, "compliance_speed"),
            active: fold::column(resistance, "active"),
            owner: fold::column(states, "owner"),
            controller: fold::column(states, "controller"),
            custom: fold::column(states, "custom_name"),
            named: fold::column(states, "owner_name"),
            canonical: fold::column(TableId::CountryLinks, "canonical_slot"),
            law: fold::column(TableId::StateOccupationLaws, "name"),
            group_laws: fold::column(TableId::OccupationSettings, "group_laws"),
            fallback: fold::column(TableId::OccupationSettings, "fallback_law"),
            default_present: fold::column(TableId::OccupationSettings, "default_law_present"),
            default_law: fold::column(TableId::OccupationSettings, "law"),
            garrison_occupied: fold::column(TableId::StateGarrisons, "occupied"),
            required: fold::column(TableId::StateGarrisons, "required_manpower"),
            garrison: fold::column(TableId::StateGarrisons, "garrison_required"),
            strength: fold::column(TableId::GarrisonStrengths, "strength"),
            strength_reason: fold::column(TableId::GarrisonStrengths, "reason"),
            assigned_occupied: fold::column(TableId::StateAssignedManpower, "occupied"),
            amount: fold::column(TableId::StateAssignedManpower, "amount"),
            ruling: fold::column(TableId::PoliticalParties, "is_ruling"),
            party: fold::column(TableId::PoliticalParties, "token"),
        };
        Self {
            names,
            definitions,
            state_names: HashMap::new(),
            shown: Shown::new(columns.collect()),
            fields,
            joins: Joins::default(),
            unplaced: BTreeSet::new(),
            unheld: None,
            refused: false,
        }
    }

    fn resolve_state_name(&mut self, state: u32, custom: Option<&[u8]>, owner: Option<&[u8]>) -> TextValue {
        if custom.is_some_and(|name| !name.is_empty()) || owner.is_some_and(|name| !name.is_empty()) {
            return state_name(state, custom, owner, &self.names, &self.definitions);
        }
        if let Some(cached) = self.state_names.get(&state) {
            return cached.clone();
        }
        let resolved = state_template_name(state, &self.names, &self.definitions);
        self.state_names.insert(state, resolved.clone());
        resolved
    }

    fn who(&self, slot: Option<u32>, held: &Holders, role: &str) -> [Cell; 3] {
        let missing = |why: &str| {
            let why = TextValue::NotRecorded(reason(why));
            [Cell::Text(why.clone()), Cell::Empty, Cell::Text(why)]
        };
        if let Some(why) = &self.unheld {
            return missing(why);
        }
        let Some(slot) = slot else {
            return missing(&format!("The {role} names no recorded country link"));
        };
        match held.country(slot) {
            Some(country) => {
                let key = Text::new(country.key.as_str()).map_or_else(|_| TextValue::NotRecorded(reason("The recording holds no tag for this country")), TextValue::Known);
                [country.cells[0].clone(), country.cells[2].clone(), Cell::Text(key)]
            }
            None => missing(&format!("No country holds the {role}'s slot at this hour")),
        }
    }

    fn row(&mut self, state: u32, resistance: &In<'_>, states: &In<'_>, links: &In<'_>, held: &Holders) {
        let f = self.fields;
        let at = resistance.find(u128::from(state)).filter(|&row| occupied(resistance.number(f.country, row), resistance.number(f.active, row)));
        let Some(row) = at else {
            self.unplaced.remove(&state);
            self.shown.remove(state);
            return;
        };
        let Some(place) = states.find(u128::from(state)) else {
            self.unplaced.insert(state);
            self.shown.remove(state);
            return;
        };
        self.unplaced.remove(&state);
        let (owner, controller) = (states.number(f.owner, place), states.number(f.controller, place));
        let name = self.resolve_state_name(state, states.text(f.custom, place), states.text(f.named, place));
        let (level, compliance) = (resistance.number(f.level, row), resistance.number(f.compliance, row));
        let (controller, occupied) = (canonical(links, &f, controller), canonical(links, &f, resistance.number(f.country, row)));
        let [owner_name, owner_art, _] = self.who(canonical(links, &f, owner), held, "owner");
        let [occupier_name, occupier_art, occupier_key] = self.who(controller, held, "occupier");
        let [occupied_name, _, occupied_key] = self.who(occupied, held, "occupied country");
        let key = controller.zip(occupied).map(|(controller, occupied)| (controller, occupied, state));
        let law = self.joins.law(key, &self.names, &self.definitions);
        let [garrison, strength, required, assigned] = self.joins.garrison(key);
        let cells = vec![
            Cell::Text(name),
            owner_name,
            owner_art,
            percent_cell(level, "The state's resistance was not recorded at this hour"),
            percent_cell(compliance, "The state's compliance was not recorded at this hour"),
            occupier_name,
            occupier_art,
            Cell::Text(law),
            garrison,
            strength,
            required,
            assigned,
            percent_cell(resistance.number(f.speed, row), "The state's resistance speed was not recorded at this hour"),
            percent_cell(resistance.number(f.compliance_speed, row), "The state's compliance speed was not recorded at this hour"),
            occupied_name,
            occupier_key,
            occupied_key,
        ];
        self.shown.set(state, RowKey::new(format!("state#{state}")), cells);
    }

    fn refuse(&mut self, why: &str) {
        self.unplaced.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why)));
        self.refused = true;
    }
}

fn changed(table: &In<'_>, into: &mut BTreeSet<u32>) {
    into.extend(table.deleted().iter().map(|&(_, key)| key as u32));
    into.extend(table.touched().into_iter().map(|(_, key)| key as u32));
}

impl Fold for OccupiedStates {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let (resistance, states, links) = (at.input(RESISTANCE_AT), at.input(STATES_AT), at.input(LINKS_AT));
        let inputs = [(&resistance, TableId::StateResistance), (&states, TableId::States), (&links, TableId::CountryLinks)];
        if let Some((table, id)) = inputs.iter().find(|(table, _)| !table.complete()) {
            if !self.refused || inputs.iter().any(|(table, _)| table.moved) {
                self.refuse(&format!("Occupied states are not known at this hour: {}", table.refusal(*id)));
            }
            return;
        }
        let unheld = held.holding().refused().map(str::to_owned);
        let mut all = self.refused || unheld != self.unheld || held.whole() || held.renamed() || !held.changed().is_empty();
        all |= inputs.iter().any(|(table, _)| table.whole || table.moved) || !links.quiet();
        let joined = JOINS_AT.map(|index| at.input(index));
        if all || joined.iter().any(|table| table.whole || table.moved || !table.quiet()) {
            self.joins = Joins::read(&self.fields, &links, &joined);
            all = true;
        }
        self.unheld = unheld;
        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
        }
        let mut ids: BTreeSet<u32> = BTreeSet::new();
        if all {
            ids.extend(resistance.rows().into_iter().map(|(_, key)| key as u32));
            ids.extend(self.shown.ids());
            ids.extend(self.unplaced.iter().copied());
        } else {
            changed(&resistance, &mut ids);
            changed(&states, &mut ids);
        }
        let before = self.unplaced.len();
        for state in ids {
            self.row(state, &resistance, &states, &links, held);
        }
        if all || before != self.unplaced.len() {
            self.shown.populate(unplaced(self.unplaced.len()));
        }
    }

    fn gap(&mut self, why: &str) {
        self.unheld = None;
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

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
}

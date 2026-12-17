use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::chart_read::Source;
use dataset::definitions::{Definitions, LEXICON, Lexicon};
use dataset::fold::{self, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, Child, Filter, IndexAdd, LogOut, Occurrence};
use dataset::log_read::{self, Ask, Page};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::{HourSpan, NavalBattleKey, OccurrenceId};
use game_model::naval_battle::{
    FLEETS_NOT_RECORDED, LOCATION_NOT_RECORDED, NavalBattleDetail, NavalBattleStatus, NavalCourseRead, NavalFleetRead,
    NavalFleetSide, NavalNamedShip, SinkingSummary, decode_country_side, decode_fleet_side, encode_country_side,
    encode_fleet_side,
};
use replay_data::rows::{NavalCombatSideDetails, NavalResultObservationRow, Recorded, SunkShipEntry, TableId};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Text, TextValue};

use crate::sinkings_log;

pub const COL_KEY: usize = 0;
pub const COL_COMBAT: usize = 1;
pub const COL_RESULT: usize = 2;
pub const COL_START: usize = 3;
pub const COL_END: usize = 4;
pub const COL_END_SEEN: usize = 5;
pub const COL_PROVINCE: usize = 6;
pub const COL_PORT_STRIKE: usize = 7;
pub const COL_PLACE: usize = 8;
pub const COL_STATUS: usize = 9;
pub const COL_ATTACKERS: usize = 10;
pub const COL_DEFENDERS: usize = 11;
pub const COL_SHIP_READ: usize = 12;

const CHILD_COURSE: &str = "course";
const CHILD_WHO: &str = "who";
const CHILD_FLEETS: &str = "fleets";
const CHILD_SHIP: &str = "ship";

const SUNK_FLAG: i64 = 0x20;
const NO_PROVINCE_OR_ROSTER: &str = "Fleet identities not recorded";

pub static BATTLE_DETAILS: Descriptor = Descriptor {
    name: "naval.battle-details",
    version: 4,
    title: "Naval battle details",
    shape: Shape::Log,
    key: "One occurrence per live naval combat incarnation or standalone naval result per stretch, with dated course, country, fleet-roster and named-ship children",
    columns: &[
        ColumnSpec::new("key", CellKind::Text, "Canonical naval battle key (combat:<combat>:<first_hour> or result:<id>)"),
        ColumnSpec::new("combat", CellKind::Value, "Naval combat handles belonging to this battle or its result sources, indexed for lookup").indexed(),
        ColumnSpec::new("result", CellKind::Value, "Naval result id linked to this battle, indexed for lookup").indexed(),
        ColumnSpec::new("start", CellKind::Value, "Battle first hour, or result hour for a standalone result"),
        ColumnSpec::new("end", CellKind::Value, "Battle result hour when known; empty while ongoing or unknown"),
        ColumnSpec::new("end_seen", CellKind::Value, "1 when disappearance or result was witnessed, 0 while ongoing"),
        ColumnSpec::new("province", CellKind::Value, "Recorded sea province id when known"),
        ColumnSpec::new("port_strike", CellKind::Value, "1 when flagged as a port strike, 0 otherwise"),
        ColumnSpec::new("place", CellKind::Text, "Recorded sea zone name (with port-strike prefix when flagged) or partial fallback"),
        ColumnSpec::new("status", CellKind::Text, "Battle status: Ongoing, Attacker Won, Defender Won, or Ended"),
        ColumnSpec::new("attackers", CellKind::Text, "Encoded attacker canonical country slots and missing reason"),
        ColumnSpec::new("defenders", CellKind::Text, "Encoded defender canonical country slots and missing reason"),
        ColumnSpec::new("ship_read", CellKind::Value, "First hour at or after battle start where SunkShips was complete; set once, empty until then"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Hours where NavalBattles or NavalResults is incomplete, or recording gaps, are marked dark; missing ancillary tables withhold only the affected figures, fleets or named ships by name",
};

const BATTLES_AT: usize = 0;
const RESULTS_AT: usize = 1;
const COMBATS_AT: usize = 2;
const PARTICIPANTS_AT: usize = 3;
const COMBAT_SHIPS_AT: usize = 4;
const VARIANT_STATS_AT: usize = 5;
const OBSERVATIONS_AT: usize = 6;
const RESULT_COUNTRIES_AT: usize = 7;
const RESULT_SOURCES_AT: usize = 8;
const LINKS_AT: usize = 9;
const COMBAT_DETAILS_AT: usize = 10;
const TASK_FORCES_AT: usize = 11;
const FLEETS_AT: usize = 12;
const SUNK_SHIPS_AT: usize = 13;
const LEXICON_AT: usize = 14;

const INPUTS: [Input; 15] = [
    Input { table: TableId::NavalBattles, columns: &["first_hour", "attacker_sunk", "defender_sunk", "attacker_convoys_sunk", "defender_convoys_sunk"], keyed: false },
    Input { table: TableId::NavalResults, columns: &["province", "result_hour", "flag_a", "winning_side"], keyed: false },
    Input { table: TableId::NavalCombats, columns: &["province"], keyed: true },
    Input { table: TableId::NavalCombatParticipants, columns: &["ship", "owner", "state"], keyed: false },
    Input { table: TableId::NavalCombatShips, columns: &["variant"], keyed: true },
    Input { table: TableId::VariantStats, columns: &["values[9]"], keyed: true },
    Input {
        table: TableId::NavalResultObservations,
        columns: &[
            "refusal",
            "combat",
            "first_hour",
            "attacker_ships",
            "attacker_convoys",
            "attacker_sunk",
            "attacker_convoys_sunk",
            "defender_ships",
            "defender_convoys",
            "defender_sunk",
            "defender_convoys_sunk",
        ],
        keyed: true,
    },
    Input { table: TableId::NavalResultCountries, columns: &["ordinal"], keyed: false },
    Input { table: TableId::NavalResultSources, columns: &["result", "combat", "combat_created_hour"], keyed: false },
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::NavalCombatDetails, columns: &["sides"], keyed: true },
    Input { table: TableId::TaskForces, columns: &["fleet"], keyed: true },
    Input { table: TableId::Fleets, columns: &["name"], keyed: true },
    Input { table: TableId::SunkShips, columns: &["entries"], keyed: false },
    LEXICON,
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLE_DETAILS,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(NavalBattleDetailsFold::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions)))
}

struct Fields {
    battle_first_hour: usize,
    battle_atk_sunk: usize,
    battle_def_sunk: usize,
    battle_atk_conv_sunk: usize,
    battle_def_conv_sunk: usize,
    res_province: usize,
    res_hour: usize,
    res_flag_a: usize,
    res_winner: usize,
    combat_province: usize,
    part_ship: usize,
    part_owner: usize,
    part_state: usize,
    cship_variant: usize,
    vstat_ic: usize,
    obs_refusal: usize,
    obs_combat: usize,
    obs_first_hour: usize,
    obs_atk_ships: usize,
    obs_atk_convoys: usize,
    obs_atk_sunk: usize,
    obs_atk_conv_sunk: usize,
    obs_def_ships: usize,
    obs_def_convoys: usize,
    obs_def_sunk: usize,
    obs_def_conv_sunk: usize,
    rc_ordinal: usize,
    src_result: usize,
    src_combat: usize,
    src_created_hour: usize,
    link_slot: usize,
    detail_sides: usize,
    tf_fleet: usize,
    fleet_name: usize,
    sunk_entries: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            battle_first_hour: fold::column(TableId::NavalBattles, "first_hour"),
            battle_atk_sunk: fold::column(TableId::NavalBattles, "attacker_sunk"),
            battle_def_sunk: fold::column(TableId::NavalBattles, "defender_sunk"),
            battle_atk_conv_sunk: fold::column(TableId::NavalBattles, "attacker_convoys_sunk"),
            battle_def_conv_sunk: fold::column(TableId::NavalBattles, "defender_convoys_sunk"),
            res_province: fold::column(TableId::NavalResults, "province"),
            res_hour: fold::column(TableId::NavalResults, "result_hour"),
            res_flag_a: fold::column(TableId::NavalResults, "flag_a"),
            res_winner: fold::column(TableId::NavalResults, "winning_side"),
            combat_province: fold::column(TableId::NavalCombats, "province"),
            part_ship: fold::column(TableId::NavalCombatParticipants, "ship"),
            part_owner: fold::column(TableId::NavalCombatParticipants, "owner"),
            part_state: fold::column(TableId::NavalCombatParticipants, "state"),
            cship_variant: fold::column(TableId::NavalCombatShips, "variant"),
            vstat_ic: fold::column(TableId::VariantStats, "values[9]"),
            obs_refusal: fold::column(TableId::NavalResultObservations, "refusal"),
            obs_combat: fold::column(TableId::NavalResultObservations, "combat"),
            obs_first_hour: fold::column(TableId::NavalResultObservations, "first_hour"),
            obs_atk_ships: fold::column(TableId::NavalResultObservations, "attacker_ships"),
            obs_atk_convoys: fold::column(TableId::NavalResultObservations, "attacker_convoys"),
            obs_atk_sunk: fold::column(TableId::NavalResultObservations, "attacker_sunk"),
            obs_atk_conv_sunk: fold::column(TableId::NavalResultObservations, "attacker_convoys_sunk"),
            obs_def_ships: fold::column(TableId::NavalResultObservations, "defender_ships"),
            obs_def_convoys: fold::column(TableId::NavalResultObservations, "defender_convoys"),
            obs_def_sunk: fold::column(TableId::NavalResultObservations, "defender_sunk"),
            obs_def_conv_sunk: fold::column(TableId::NavalResultObservations, "defender_convoys_sunk"),
            rc_ordinal: fold::column(TableId::NavalResultCountries, "ordinal"),
            src_result: fold::column(TableId::NavalResultSources, "result"),
            src_combat: fold::column(TableId::NavalResultSources, "combat"),
            src_created_hour: fold::column(TableId::NavalResultSources, "combat_created_hour"),
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            detail_sides: fold::column(TableId::NavalCombatDetails, "sides"),
            tf_fleet: fold::column(TableId::TaskForces, "fleet"),
            fleet_name: fold::column(TableId::Fleets, "name"),
            sunk_entries: fold::column(TableId::SunkShips, "entries"),
        }
    }
}

pub(crate) fn clean_text(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let raw = std::str::from_utf8(bytes).ok()?;
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            let _ = chars.next();
            continue;
        }
        out.push(c);
    }
    let trimmed = out.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn stored_text(bytes: &[u8], names: &Names) -> Option<String> {
    let raw = clean_text(bytes)?;
    if names.is_withheld(&raw) {
        return Some(dataset::WITHHELD_LABEL.to_owned());
    }
    if let Ok(Some(localised)) = names.get(&raw)
        && let Some(clean) = clean_text(localised.as_bytes())
    {
        return Some(clean);
    }
    Some(raw)
}

fn known_cell(s: &str) -> Cell {
    match Text::new(s) {
        Ok(t) => Cell::Text(TextValue::Known(t)),
        Err(_) => Cell::Empty,
    }
}

const NO_LOCATION: u8 = 0;

fn location_key(province: Option<u32>, port_strike: bool) -> NameKey {
    NameKey::List(vec![province.map_or(NameKey::Code(NO_LOCATION), |province| NameKey::Id(u64::from(province))), NameKey::Code(u8::from(port_strike))])
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [province, NameKey::Code(port_strike)] = key?.list() else { return None };
    let province = match province {
        NameKey::Code(NO_LOCATION) => None,
        NameKey::Id(province) => Some(u32::try_from(*province).ok()?),
        _ => return None,
    };
    Some(Named::Cells(vec![place_cell(province, *port_strike != 0, &facts.names, &facts.definitions)]))
}

fn place_cell(province: Option<u32>, port_strike: bool, names: &Names, definitions: &Definitions) -> Cell {
    let Some(province) = province.filter(|&p| p != 0) else {
        return Cell::Text(TextValue::NotRecorded(reason(LOCATION_NOT_RECORDED)));
    };
    match dataset::definitions::province_region_name(province, names, definitions) {
        Ok(region) => {
            let label = if port_strike { format!("Port strike · {region}") } else { region };
            match Text::new(label) {
                Ok(text) => Cell::Text(TextValue::Known(text)),
                Err(_) => Cell::Text(TextValue::NotRecorded(reason(LOCATION_NOT_RECORDED))),
            }
        }
        Err(why) => {
            let label = if port_strike { format!("Port strike · Sea zone {province}") } else { format!("Sea zone {province}") };
            Cell::Text(TextValue::Partial {
                text: Text::new(label).expect("province label non-empty"),
                reason: reason(&why),
                bound: Bound::Partial,
            })
        }
    }
}

fn push_unique(list: &mut Vec<u32>, slot: u32) {
    if !list.contains(&slot) {
        list.push(slot);
    }
}

fn u32_of(table: &In<'_>, col: usize, slot: u32) -> Option<u32> {
    table.number(col, slot).and_then(|v| u32::try_from(v).ok())
}

fn compute_ic(lost: &BTreeMap<u128, Option<i64>>, sunk: [Option<u32>; 2]) -> [Option<i64>; 2] {
    std::array::from_fn(|side| {
        let (count, sum) = lost
            .iter()
            .filter(|(key, _)| ((*key >> 32) & 1) as usize == side)
            .fold((0_u32, Some(0_i128)), |(count, sum), (_, cost)| {
                (count + 1, sum.zip(*cost).map(|(sum, cost)| sum + i128::from(cost)))
            });
        (sunk[side] == Some(count)).then_some(sum).flatten().and_then(|sum| i64::try_from(sum).ok())
    })
}

#[derive(Clone, PartialEq, Eq)]
struct CourseSnapshot {
    status: NavalBattleStatus,
    resulted: bool,
    ships: [Option<u32>; 2],
    convoys: [Option<u32>; 2],
    ships_sunk: [Option<u32>; 2],
    convoys_sunk: [Option<u32>; 2],
    ic: [Option<i64>; 2],
}

impl CourseSnapshot {
    fn child(&self, hour: i32) -> Child {
        let opt_u32 = |v: Option<u32>| v.map_or(Cell::Empty, |n| Cell::Int(i64::from(n)));
        let opt_i64 = |v: Option<i64>| v.map_or(Cell::Empty, Cell::Int);
        Child {
            hour,
            cells: vec![
                Cell::Key(RowKey::new(CHILD_COURSE)),
                known_cell(self.status.as_str()),
                Cell::Int(i64::from(u8::from(self.resulted))),
                opt_u32(self.ships[0]),
                opt_u32(self.ships[1]),
                opt_u32(self.convoys[0]),
                opt_u32(self.convoys[1]),
                opt_u32(self.ships_sunk[0]),
                opt_u32(self.ships_sunk[1]),
                opt_u32(self.convoys_sunk[0]),
                opt_u32(self.convoys_sunk[1]),
                opt_i64(self.ic[0]),
                opt_i64(self.ic[1]),
            ],
            named: None,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct WhoSnapshot {
    countries: [Vec<u32>; 2],
    missing: [Option<String>; 2],
}

impl WhoSnapshot {
    fn child(&self, hour: i32) -> Child {
        let mut cells = vec![Cell::Empty; BATTLE_DETAILS.columns.len()];
        cells[0] = Cell::Key(RowKey::new(CHILD_WHO));
        cells[1] = known_cell(&encode_country_side(&self.countries[0], self.missing[0].as_deref()));
        cells[2] = known_cell(&encode_country_side(&self.countries[1], self.missing[1].as_deref()));
        Child { hour, cells, named: None }
    }
}

const CHILD_FLEETS_KEY: u8 = 0;
const CHILD_SHIP_KEY: u8 = 1;
const NO_SPELLING: u8 = 0;
const FLEETS_NAMED: &[&str] = &["combat", "result"];
const SHIP_NAMED: &[&str] = &["result", "start", "end"];

fn localised(raw: &str, names: &Names) -> String {
    if names.is_withheld(raw) {
        return dataset::WITHHELD_LABEL.to_owned();
    }
    match names.get(raw) {
        Ok(Some(localised)) => clean_text(localised.as_bytes()).unwrap_or_else(|| raw.to_owned()),
        _ => raw.to_owned(),
    }
}

fn side_key(side: &NavalFleetSide) -> NameKey {
    NameKey::List(vec![
        NameKey::List(side.names.iter().map(|name| NameKey::Recorded(Arc::from(name.as_str()))).collect()),
        side.unknown.as_deref().map_or(NameKey::Code(0), |note| NameKey::Recorded(Arc::from(note))),
    ])
}

fn side_of(key: &NameKey, names: &Names) -> Option<NavalFleetSide> {
    let [NameKey::List(held), unknown] = key.list() else { return None };
    let names = held.iter().map(|name| name.text().map(|raw| localised(raw, names))).collect::<Option<Vec<_>>>()?;
    let unknown = match unknown {
        NameKey::Code(0) => None,
        NameKey::Recorded(note) => Some(note.to_string()),
        _ => return None,
    };
    Some(NavalFleetSide { names, unknown })
}

fn class_key(token_spelling: Option<&str>, recorded: &[u8]) -> NameKey {
    NameKey::List(vec![token_spelling.map_or(NameKey::Code(NO_SPELLING), |spelling| NameKey::Spelling(Arc::from(spelling))), NameKey::Bytes(Arc::from(recorded))])
}

fn class_label(key: &NameKey, names: &Names) -> Option<Option<String>> {
    let [spelling, NameKey::Bytes(recorded)] = key.list() else { return None };
    let recorded = clean_text(recorded);
    Some(match spelling {
        NameKey::Code(NO_SPELLING) => recorded,
        NameKey::Spelling(spelling) if names.is_withheld(spelling) => Some(dataset::WITHHELD_LABEL.to_owned()),
        NameKey::Spelling(spelling) => match names.get(spelling) {
            Ok(Some(localised)) if clean_text(localised.as_bytes()).is_some() => clean_text(localised.as_bytes()),
            _ => recorded.or_else(|| Some(spelling.to_string())),
        },
        _ => return None,
    })
}

fn cause_text(key: &NameKey, names: &Names) -> Option<TextValue> {
    let [NameKey::Id(cause_record), NameKey::Bytes(attribution), killer, NameKey::Id(aircraft)] = key.list() else { return None };
    let attr_text = stored_text(attribution, names);
    if *cause_record != 0 {
        return Some(match attr_text.and_then(|t| Text::new(t).ok()) {
            Some(t) => TextValue::Known(t),
            None => TextValue::NotRecorded(reason(sinkings_log::CAUSE_MISSING)),
        });
    }
    let killer_class = match killer {
        NameKey::Code(NO_SPELLING) => None,
        class => class_label(class, names)?,
    };
    let label = if *aircraft != 0 {
        match (attr_text, killer_class) {
            (Some(carrier), Some(class)) => Some(format!("Aircraft from {carrier} ({class})")),
            (Some(carrier), None) => Some(format!("Aircraft from {carrier}")),
            (None, _) => Some("Air attack".to_owned()),
        }
    } else {
        attr_text.map(|ship| match killer_class {
            Some(class) => format!("Sunk by {ship} ({class})"),
            None => format!("Sunk by {ship}"),
        })
    };
    Some(match label.and_then(|t| Text::new(t).ok()) {
        Some(t) => TextValue::Known(t),
        None => TextValue::NotRecorded(reason(sinkings_log::CAUSE_MISSING)),
    })
}

pub fn child_columns(key: &NameKey) -> Option<&'static [&'static str]> {
    match key.list().first()? {
        NameKey::Code(CHILD_FLEETS_KEY) => Some(FLEETS_NAMED),
        NameKey::Code(CHILD_SHIP_KEY) => Some(SHIP_NAMED),
        _ => None,
    }
}

pub fn child_named(facts: &Facts, key: &NameKey) -> Option<Vec<Cell>> {
    child_cells(&facts.names, key)
}

fn child_cells(names: &Names, key: &NameKey) -> Option<Vec<Cell>> {
    match key.list() {
        [NameKey::Code(CHILD_FLEETS_KEY), attackers, defenders] => {
            Some(vec![known_cell(&encode_fleet_side(&side_of(attackers, names)?)), known_cell(&encode_fleet_side(&side_of(defenders, names)?))])
        }
        [NameKey::Code(CHILD_SHIP_KEY), NameKey::Bytes(ship), class, cause] => Some(vec![
            stored_text(ship, names).as_deref().map_or(Cell::Empty, known_cell),
            class_label(class, names)?.as_deref().map_or(Cell::Empty, known_cell),
            Cell::Text(cause_text(cause, names)?),
        ]),
        _ => None,
    }
}

fn fleets_child(hour: i32, sides: &[NavalFleetSide; 2], names: &Names) -> Child {
    let named = NameKey::List(vec![NameKey::Code(CHILD_FLEETS_KEY), side_key(&sides[0]), side_key(&sides[1])]);
    let mut cells = vec![Cell::Empty; BATTLE_DETAILS.columns.len()];
    cells[0] = Cell::Key(RowKey::new(CHILD_FLEETS));
    for (at, side) in [(1, &sides[0]), (2, &sides[1])] {
        let shown = NavalFleetSide { names: side.names.iter().map(|raw| localised(raw, names)).collect(), unknown: side.unknown.clone() };
        cells[at] = known_cell(&encode_fleet_side(&shown));
    }
    Child { hour, cells, named: Some(named) }
}

fn ship_child(hour: i32, sink_hour: i32, named: NameKey, names: &Names) -> Child {
    let mut cells = vec![Cell::Empty; BATTLE_DETAILS.columns.len()];
    cells[0] = Cell::Key(RowKey::new(CHILD_SHIP));
    cells[1] = Cell::Int(i64::from(sink_hour));
    if let Some([name, class, cause]) = child_cells(names, &named).and_then(|cells| <[Cell; 3]>::try_from(cells).ok()) {
        [cells[2], cells[3], cells[4]] = [name, class, cause];
    }
    Child { hour, cells, named: Some(named) }
}

#[derive(Clone, PartialEq)]
struct TrackedNaval {
    key: NavalBattleKey,
    born: i32,
    start_hour: i32,
    end_hour: Option<i32>,
    end_seen: bool,
    province: Option<u32>,
    port_strike: bool,
    status: NavalBattleStatus,
    result_id: Option<u64>,
    countries: [Vec<u32>; 2],
    countries_missing: [Option<String>; 2],
    ships: [Option<u32>; 2],
    convoys: [Option<u32>; 2],
    sunk: [Option<u32>; 2],
    convoys_sunk: [Option<u32>; 2],
    lost_members: BTreeMap<u128, Option<i64>>,
    ic: [Option<i64>; 2],
    ship_read: Option<i32>,
    source_combats: BTreeMap<u64, (i32, i32)>,
    desired_combats: BTreeSet<u64>,
    desired_results: BTreeSet<u64>,
    indexed_combats: BTreeSet<u64>,
    indexed_results: BTreeSet<u64>,
    last_course: Option<CourseSnapshot>,
    last_who: Option<WhoSnapshot>,
    last_fleets: Option<[NavalFleetSide; 2]>,
    pending_children: Vec<Child>,
    last_digest: Option<[u8; 16]>,
}

fn cells_digest(cells: &[Cell]) -> [u8; 16] {
    let mut w = Writer::default();
    put_cells(&mut w, cells);
    dataset::digest16(&w.bytes)
}

impl TrackedNaval {
    fn cells(&self, names: &Names, definitions: &Definitions) -> Vec<Cell> {
        vec![
            Cell::Key(RowKey::new(self.key.encode())),
            Cell::Empty,
            Cell::Empty,
            Cell::Int(i64::from(self.start_hour)),
            self.end_hour.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
            Cell::Int(i64::from(u8::from(self.end_seen))),
            self.province.map_or(Cell::Empty, |p| Cell::Int(i64::from(p))),
            Cell::Int(i64::from(u8::from(self.port_strike))),
            place_cell(self.province, self.port_strike, names, definitions),
            known_cell(self.status.as_str()),
            known_cell(&encode_country_side(&self.countries[0], self.countries_missing[0].as_deref())),
            known_cell(&encode_country_side(&self.countries[1], self.countries_missing[1].as_deref())),
            self.ship_read.map_or(Cell::Empty, |h| Cell::Int(i64::from(h))),
        ]
    }
}

const SCALARS: u8 = handover::OWN;
const LIVE_IDS: u8 = handover::OWN + 1;
const RESULT_IDS: u8 = handover::OWN + 2;
const BATTLES: u8 = handover::OWN + 3;
const ACTIVE_LIVE: u8 = handover::OWN + 4;
const SEEN_SINKINGS: u8 = handover::OWN + 5;
const EMITTED_SHIPS: u8 = handover::OWN + 6;

type ShipKey = (u64, i32, u32, u64);

fn put_i32(w: &mut Writer, value: &i32) {
    w.i64(i64::from(*value));
}

fn i32_read(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u32(w: &mut Writer, value: &u32) {
    w.u64(u64::from(*value));
}

fn u32_read(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u64(w: &mut Writer, value: &u64) {
    w.u64(*value);
}

fn string_read(r: &mut Reader<'_>) -> Result<String, CodecError> {
    Ok(r.str()?.to_string())
}

fn put_pair(w: &mut Writer, pair: &[Option<u32>; 2]) {
    w.opt(&pair[0], put_u32);
    w.opt(&pair[1], put_u32);
}

fn pair_read(r: &mut Reader<'_>) -> Result<[Option<u32>; 2], CodecError> {
    Ok([r.opt(u32_read)?, r.opt(u32_read)?])
}

fn put_ic(w: &mut Writer, ic: &[Option<i64>; 2]) {
    w.opt(&ic[0], |w, value| w.i64(*value));
    w.opt(&ic[1], |w, value| w.i64(*value));
}

fn ic_read(r: &mut Reader<'_>) -> Result<[Option<i64>; 2], CodecError> {
    Ok([r.opt(|r| r.i64())?, r.opt(|r| r.i64())?])
}

fn put_status(w: &mut Writer, status: NavalBattleStatus) {
    w.u8(match status {
        NavalBattleStatus::Ongoing => 0,
        NavalBattleStatus::AttackerWon => 1,
        NavalBattleStatus::DefenderWon => 2,
        NavalBattleStatus::Unknown => 3,
    });
}

fn status_read(r: &mut Reader<'_>) -> Result<NavalBattleStatus, CodecError> {
    Ok(match r.u8()? {
        0 => NavalBattleStatus::Ongoing,
        1 => NavalBattleStatus::AttackerWon,
        2 => NavalBattleStatus::DefenderWon,
        3 => NavalBattleStatus::Unknown,
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_sides(w: &mut Writer, countries: &[Vec<u32>; 2], missing: &[Option<String>; 2]) {
    for side in [0, 1] {
        w.list(&countries[side], put_u32);
        w.opt(&missing[side], |w, why| w.str(why));
    }
}

fn sides_read(r: &mut Reader<'_>) -> Result<([Vec<u32>; 2], [Option<String>; 2]), CodecError> {
    let attacker = (r.list(u32_read)?, r.opt(string_read)?);
    let defender = (r.list(u32_read)?, r.opt(string_read)?);
    Ok(([attacker.0, defender.0], [attacker.1, defender.1]))
}

fn put_course(w: &mut Writer, course: &CourseSnapshot) {
    put_status(w, course.status);
    w.bool(course.resulted);
    put_pair(w, &course.ships);
    put_pair(w, &course.convoys);
    put_pair(w, &course.ships_sunk);
    put_pair(w, &course.convoys_sunk);
    put_ic(w, &course.ic);
}

fn course_read(r: &mut Reader<'_>) -> Result<CourseSnapshot, CodecError> {
    Ok(CourseSnapshot {
        status: status_read(r)?,
        resulted: r.bool()?,
        ships: pair_read(r)?,
        convoys: pair_read(r)?,
        ships_sunk: pair_read(r)?,
        convoys_sunk: pair_read(r)?,
        ic: ic_read(r)?,
    })
}

fn put_fleets(w: &mut Writer, fleets: &[NavalFleetSide; 2]) {
    for side in fleets {
        w.list(&side.names, |w, name| w.str(name));
        w.opt(&side.unknown, |w, why| w.str(why));
    }
}

fn fleets_read(r: &mut Reader<'_>) -> Result<[NavalFleetSide; 2], CodecError> {
    let attacker = NavalFleetSide { names: r.list(string_read)?, unknown: r.opt(string_read)? };
    let defender = NavalFleetSide { names: r.list(string_read)?, unknown: r.opt(string_read)? };
    Ok([attacker, defender])
}

fn put_cells(w: &mut Writer, cells: &[Cell]) {
    w.list(cells, |w, cell| cell.encode(w));
}

fn cells_read(r: &mut Reader<'_>) -> Result<Vec<Cell>, CodecError> {
    r.list(Cell::decode)
}

fn put_battle(state: &TrackedNaval, w: &mut Writer) {
    match state.key {
        NavalBattleKey::Live { combat, first_hour } => {
            w.u8(0);
            w.u64(combat);
            put_i32(w, &first_hour);
        }
        NavalBattleKey::Result { id } => {
            w.u8(1);
            w.u64(id);
        }
    }
    put_i32(w, &state.born);
    put_i32(w, &state.start_hour);
    w.opt(&state.end_hour, put_i32);
    w.bool(state.end_seen);
    w.opt(&state.province, put_u32);
    w.bool(state.port_strike);
    put_status(w, state.status);
    w.opt(&state.result_id, put_u64);
    put_sides(w, &state.countries, &state.countries_missing);
    put_pair(w, &state.ships);
    put_pair(w, &state.convoys);
    put_pair(w, &state.sunk);
    put_pair(w, &state.convoys_sunk);
    w.usize(state.lost_members.len());
    for (member, cost) in &state.lost_members {
        w.uv(*member);
        w.opt(cost, |w, cost| w.i64(*cost));
    }
    put_ic(w, &state.ic);
    w.opt(&state.ship_read, put_i32);
    w.usize(state.source_combats.len());
    for (combat, (start, end)) in &state.source_combats {
        w.u64(*combat);
        put_i32(w, start);
        put_i32(w, end);
    }
    for set in [&state.desired_combats, &state.desired_results, &state.indexed_combats, &state.indexed_results] {
        w.usize(set.len());
        set.iter().for_each(|value| put_u64(w, value));
    }
    w.opt(&state.last_course, put_course);
    w.opt(&state.last_who, |w, who| put_sides(w, &who.countries, &who.missing));
    w.opt(&state.last_fleets, put_fleets);
    w.list(&state.pending_children, |w, child| {
        put_i32(w, &child.hour);
        put_cells(w, &child.cells);
        w.opt(&child.named, |w, key| key.put(w));
    });
    match &state.last_digest {
        None => w.u8(0),
        Some(digest) => {
            w.u8(2);
            w.bytes.extend_from_slice(digest);
        }
    }
}

fn battle_of(r: &mut Reader<'_>) -> Result<TrackedNaval, CodecError> {
    let key = match r.u8()? {
        0 => NavalBattleKey::Live { combat: r.u64()?, first_hour: i32_read(r)? },
        1 => NavalBattleKey::Result { id: r.u64()? },
        tag => return Err(CodecError::BadTag(tag)),
    };
    let born = i32_read(r)?;
    let start_hour = i32_read(r)?;
    let end_hour = r.opt(i32_read)?;
    let end_seen = r.bool()?;
    let province = r.opt(u32_read)?;
    let port_strike = r.bool()?;
    let status = status_read(r)?;
    let result_id = r.opt(|r| r.u64())?;
    let (countries, countries_missing) = sides_read(r)?;
    let ships = pair_read(r)?;
    let convoys = pair_read(r)?;
    let sunk = pair_read(r)?;
    let convoys_sunk = pair_read(r)?;
    let lost_members = r.list(|r| Ok((r.uv()?, r.opt(|r| r.i64())?)))?.into_iter().collect();
    let ic = ic_read(r)?;
    let ship_read = r.opt(i32_read)?;
    let source_combats = r.list(|r| Ok((r.u64()?, (i32_read(r)?, i32_read(r)?))))?.into_iter().collect();
    let desired_combats = r.list(|r| r.u64())?.into_iter().collect();
    let desired_results = r.list(|r| r.u64())?.into_iter().collect();
    let indexed_combats = r.list(|r| r.u64())?.into_iter().collect();
    let indexed_results = r.list(|r| r.u64())?.into_iter().collect();
    let last_course = r.opt(course_read)?;
    let last_who = r.opt(|r| sides_read(r).map(|(countries, missing)| WhoSnapshot { countries, missing }))?;
    let last_fleets = r.opt(fleets_read)?;
    let pending_children = r.list(|r| Ok(Child { hour: i32_read(r)?, cells: cells_read(r)?, named: r.opt(NameKey::take)? }))?;
    let last_digest = match r.u8()? {
        0 => None,
        1 => Some(cells_digest(&cells_read(r)?)),
        2 => {
            let mut digest = [0u8; 16];
            for slot in &mut digest {
                *slot = r.u8()?;
            }
            Some(digest)
        }
        tag => return Err(CodecError::BadTag(tag)),
    };
    Ok(TrackedNaval {
        key,
        born,
        start_hour,
        end_hour,
        end_seen,
        province,
        port_strike,
        status,
        result_id,
        countries,
        countries_missing,
        ships,
        convoys,
        sunk,
        convoys_sunk,
        lost_members,
        ic,
        ship_read,
        source_combats,
        desired_combats,
        desired_results,
        indexed_combats,
        indexed_results,
        last_course,
        last_who,
        last_fleets,
        pending_children,
        last_digest,
    })
}

fn put_id(id: &u64, w: &mut Writer) {
    w.u64(*id);
}

fn id_of(r: &mut Reader<'_>) -> Result<u64, CodecError> {
    r.u64()
}

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

fn put_sinkings(sinkings: &Vec<SunkShipEntry>, w: &mut Writer) {
    w.list(sinkings, crate::sunk_classes::put_sunk);
}

fn sinkings_of(r: &mut Reader<'_>) -> Result<Vec<SunkShipEntry>, CodecError> {
    r.list(crate::sunk_classes::sunk_of)
}

fn put_ship_names(names: &Vec<Vec<u8>>, w: &mut Writer) {
    w.list(names, |w, name| w.list(name, |w, byte| w.u8(*byte)));
}

fn ship_names_of(r: &mut Reader<'_>) -> Result<Vec<Vec<u8>>, CodecError> {
    r.list(|r| r.list(|r| r.u8()))
}

struct NavalBattleDetailsFold {
    out: LogOut,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    lexicon: Lexicon,
    fields: Fields,
    next_id: u64,
    live_ids: Kept<(u64, i32), u64>,
    result_ids: Kept<u64, u64>,
    battles: Kept<u64, TrackedNaval>,
    active_live: Kept<(u64, i32), ()>,
    seen_sinkings: Kept<i32, Vec<SunkShipEntry>>,
    emitted_ships: Kept<ShipKey, Vec<Vec<u8>>>,
    unread: BTreeSet<u64>,
    by_combat: HashMap<u64, BTreeSet<u64>>,
    told: handover::Scalars,
    keyed: Keyed,
}

impl NavalBattleDetailsFold {
    fn new(names: Arc<Names>, definitions: Arc<Definitions>) -> Self {
        Self {
            out: LogOut::new(&BATTLE_DETAILS),
            names,
            definitions,
            lexicon: Lexicon::default(),
            fields: Fields::new(),
            next_id: 0,
            live_ids: Kept::new(),
            result_ids: Kept::new(),
            battles: Kept::new(),
            active_live: Kept::new(),
            seen_sinkings: Kept::new(),
            emitted_ships: Kept::new(),
            unread: BTreeSet::new(),
            by_combat: HashMap::new(),
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.u64(self.next_id))
    }

    fn settle_kept(&mut self) {
        self.live_ids.settle();
        self.result_ids.settle();
        self.battles.settle();
        self.active_live.settle();
        self.seen_sinkings.settle();
        self.emitted_ships.settle();
    }

    fn reset(&mut self) {
        self.next_id = 0;
        self.live_ids.clear();
        self.result_ids.clear();
        self.battles.clear();
        self.active_live.clear();
        self.seen_sinkings.clear();
        self.emitted_ships.clear();
        self.unread.clear();
        self.by_combat.clear();
        self.lexicon.forget();
    }

    fn resolve_slot(&self, links: &In<'_>, raw: u32) -> Result<u32, String> {
        if !links.complete() {
            return Err(links.refusal().to_string());
        }
        let Some(row_slot) = links.find(u128::from(raw)) else {
            return Err("This owner's country is not known".to_owned());
        };
        links
            .number(self.fields.link_slot, row_slot)
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| "This owner's country is not known".to_owned())
    }

    fn lookup_ic(&self, combat_ships: &In<'_>, variant_stats: &In<'_>, member_key: u128) -> Option<i64> {
        if !combat_ships.complete() || !variant_stats.complete() {
            return None;
        }
        let ship_slot = combat_ships.find(member_key)?;
        let variant = combat_ships.number(self.fields.cship_variant, ship_slot).and_then(|v| u64::try_from(v).ok())?;
        if variant == 0 {
            return None;
        }
        let stat_slot = variant_stats.find(u128::from(variant))?;
        variant_stats.number(self.fields.vstat_ic, stat_slot)
    }

    fn read_fleets(
        &self,
        combat: u64,
        details: &In<'_>,
        task_forces: &In<'_>,
        fleets: &In<'_>,
    ) -> [NavalFleetSide; 2] {
        let unknown = |why: &str| [NavalFleetSide::unknown(why), NavalFleetSide::unknown(why)];
        if !details.complete() || !task_forces.complete() || !fleets.complete() {
            return unknown(NO_PROVINCE_OR_ROSTER);
        }
        let Some(detail_slot) = details.find(u128::from(combat)) else {
            return unknown(NO_PROVINCE_OR_ROSTER);
        };
        let Some(Ok(sides)) = details.opaque::<[NavalCombatSideDetails; 2]>(self.fields.detail_sides, detail_slot) else {
            return unknown(NO_PROVINCE_OR_ROSTER);
        };
        std::array::from_fn(|side_idx| {
            let mut names = Vec::new();
            let mut seen = BTreeSet::new();
            let mut missing = 0usize;
            for &unit in &sides[side_idx].units {
                let Some(tf_slot) = task_forces.find(u128::from(unit)) else {
                    missing += 1;
                    continue;
                };
                let Some(fleet_id) = task_forces.number(self.fields.tf_fleet, tf_slot).and_then(|v| u64::try_from(v).ok()) else {
                    missing += 1;
                    continue;
                };
                if !seen.insert(fleet_id) {
                    continue;
                }
                let Some(fleet_slot) = fleets.find(u128::from(fleet_id)) else {
                    missing += 1;
                    continue;
                };
                match fleets.opaque::<Recorded<Option<Vec<u8>>>>(self.fields.fleet_name, fleet_slot) {
                    Some(Ok(Recorded::Value(Some(bytes)))) => match clean_text(&bytes) {
                        Some(name) => names.push(name),
                        None => missing += 1,
                    },
                    _ => missing += 1,
                }
            }
            let unknown_note = (missing != 0).then(|| format!("{missing} fleet names not recorded"));
            NavalFleetSide { names, unknown: unknown_note }
        })
    }

    fn class_key(&self, tokens: &In<'_>, token: u32, recorded_bytes: &[u8]) -> NameKey {
        let spelling = if token == 0 { None } else { self.lexicon.spelling(tokens, token).ok().flatten().filter(|spelling| !spelling.is_empty()) };
        class_key(spelling, recorded_bytes)
    }

    fn ship_key(&self, tokens: &In<'_>, entry: &SunkShipEntry) -> NameKey {
        let killer = if entry.attribution_class_present != 0 { self.class_key(tokens, entry.attribution_class_token, &entry.attribution_class_name) } else { NameKey::Code(NO_SPELLING) };
        let cause = NameKey::List(vec![NameKey::Id(u64::from(entry.cause_record)), NameKey::Bytes(Arc::from(entry.attribution_name.as_slice())), killer, NameKey::Id(u64::from(entry.damage_source_reference != 0))]);
        NameKey::List(vec![NameKey::Code(CHILD_SHIP_KEY), NameKey::Bytes(Arc::from(entry.ship_name.as_slice())), self.class_key(tokens, entry.class_token, &entry.class_name), cause])
    }

    fn publish(&mut self, id: u64) {
        let Some(state) = self.battles.get_mut(&id) else { return };
        let cells = state.cells(&self.names, &self.definitions);
        self.keyed.set(&RowKey::new(id.to_string()), location_key(state.province, state.port_strike));
        let children = std::mem::take(&mut state.pending_children);
        let new_combats: Vec<u64> = state.desired_combats.difference(&state.indexed_combats).copied().collect();
        let new_results: Vec<u64> = state.desired_results.difference(&state.indexed_results).copied().collect();

        let digest = cells_digest(&cells);
        if state.last_digest.is_none() {
            let mut index = Vec::with_capacity(new_combats.len() + new_results.len());
            for c in &new_combats {
                index.push((COL_COMBAT as u8, *c));
                state.indexed_combats.insert(*c);
            }
            for r in &new_results {
                index.push((COL_RESULT as u8, *r));
                state.indexed_results.insert(*r);
            }
            state.last_digest = Some(digest);
            self.out.born(Birth { id, index, cells, children });
            return;
        }

        let changed = state.last_digest != Some(digest);
        if !changed && children.is_empty() && new_combats.is_empty() && new_results.is_empty() {
            return;
        }
        let prior_combats: Vec<u64> = state.indexed_combats.iter().copied().collect();
        let prior_results: Vec<u64> = state.indexed_results.iter().copied().collect();
        let index: Vec<IndexAdd> = IndexAdd::of(COL_COMBAT as u8, &prior_combats, &new_combats).into_iter().chain(IndexAdd::of(COL_RESULT as u8, &prior_results, &new_results)).collect();
        state.indexed_combats.extend(new_combats.iter().copied());
        state.indexed_results.extend(new_results.iter().copied());
        state.last_digest = Some(digest);
        self.out.amend(Amendment { index, born: state.born, id, cells, children });
    }
}

impl Stream for NavalBattleDetailsFold {
    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.out.joined(seam);
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(&mut self.keyed)
    }

    fn hour(&mut self, at: &Hour<'_>) {
        self.keyed.clear();
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
        }
        let battles_in = at.input(BATTLES_AT);
        let results_in = at.input(RESULTS_AT);
        if !battles_in.complete() || !results_in.complete() {
            let why = if !battles_in.complete() {
                battles_in.refused("Naval battles are")
            } else {
                results_in.refused("Naval results are")
            };
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        self.out.lit();

        let combats_in = at.input(COMBATS_AT);
        let participants_in = at.input(PARTICIPANTS_AT);
        let combat_ships_in = at.input(COMBAT_SHIPS_AT);
        let variant_stats_in = at.input(VARIANT_STATS_AT);
        let observations_in = at.input(OBSERVATIONS_AT);
        let res_countries_in = at.input(RESULT_COUNTRIES_AT);
        let res_sources_in = at.input(RESULT_SOURCES_AT);
        let links_in = at.input(LINKS_AT);
        let details_in = at.input(COMBAT_DETAILS_AT);
        let task_forces_in = at.input(TASK_FORCES_AT);
        let fleets_in = at.input(FLEETS_AT);
        let sunk_in = at.input(SUNK_SHIPS_AT);
        let tokens_in = at.input(LEXICON_AT);
        self.lexicon.hour(&tokens_in);

        let mut parts_by_combat: HashMap<u64, Vec<(u128, u32)>> = HashMap::new();
        if participants_in.complete() {
            let mut rows = participants_in.rows();
            rows.sort_unstable_by_key(|&(_, key)| key);
            for (row_slot, key) in rows {
                let combat = (key >> 33) as u64;
                parts_by_combat.entry(combat).or_default().push((key, row_slot));
            }
        }

        let mut current_live = BTreeSet::new();
        let mut live_rows = battles_in.rows();
        live_rows.sort_unstable_by_key(|&(_, key)| key);
        let mut touched_ids = BTreeSet::new();

        for (row_slot, key) in live_rows {
            let combat = key as u64;
            let Some(first_hour) = battles_in.number(self.fields.battle_first_hour, row_slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let live_key = (combat, first_hour);
            current_live.insert(live_key);

            let id = match self.live_ids.get(&live_key).copied() {
                Some(id) => id,
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    self.live_ids.insert(live_key, id);
                    self.unread.insert(id);
                    self.by_combat.entry(combat).or_default().insert(id);
                    let mut desired_combats = BTreeSet::new();
                    desired_combats.insert(combat);
                    self.battles.insert(
                        id,
                        TrackedNaval {
                            key: NavalBattleKey::Live { combat, first_hour },
                            born: at.hour,
                            start_hour: first_hour,
                            end_hour: None,
                            end_seen: false,
                            province: None,
                            port_strike: false,
                            status: NavalBattleStatus::Ongoing,
                            result_id: None,
                            countries: [Vec::new(), Vec::new()],
                            countries_missing: [None, None],
                            ships: [None, None],
                            convoys: [None, None],
                            sunk: [None, None],
                            convoys_sunk: [None, None],
                            lost_members: BTreeMap::new(),
                            ic: [None, None],
                            ship_read: None,
                            source_combats: BTreeMap::new(),
                            desired_combats,
                            desired_results: BTreeSet::new(),
                            indexed_combats: BTreeSet::new(),
                            indexed_results: BTreeSet::new(),
                            last_course: None,
                            last_who: None,
                            last_fleets: None,
                            pending_children: Vec::new(),
                            last_digest: None,
                        },
                    );
                    id
                }
            };

            if self.battles.get(&id).is_some_and(|b| b.result_id.is_some()) {
                continue;
            }

            let province = if combats_in.complete() {
                combats_in.find(u128::from(combat)).and_then(|s| u32_of(&combats_in, self.fields.combat_province, s))
            } else {
                None
            };
            let sunk = [
                u32_of(&battles_in, self.fields.battle_atk_sunk, row_slot),
                u32_of(&battles_in, self.fields.battle_def_sunk, row_slot),
            ];
            let convoys_sunk = [
                u32_of(&battles_in, self.fields.battle_atk_conv_sunk, row_slot),
                u32_of(&battles_in, self.fields.battle_def_conv_sunk, row_slot),
            ];

            let (ships, convoys, countries, countries_missing, newly_sunk) = if participants_in.complete() {
                let mut ships = [Some(0_u32); 2];
                let mut convoys = [Some(0_u32); 2];
                let mut countries = [Vec::new(), Vec::new()];
                let mut missing = [None, None];
                let mut sunk_costs = Vec::new();
                if let Some(roster) = parts_by_combat.get(&combat) {
                    for &(member_key, p_slot) in roster {
                        let side = ((member_key >> 32) & 1) as usize;
                        match participants_in.number(self.fields.part_ship, p_slot) {
                            Some(0) => {
                                if let Some(n) = &mut convoys[side] {
                                    *n += 1;
                                }
                            }
                            Some(_) => {
                                if let Some(n) = &mut ships[side] {
                                    *n += 1;
                                }
                                if participants_in.number(self.fields.part_state, p_slot).is_some_and(|st| st & SUNK_FLAG != 0) {
                                    sunk_costs.push((member_key, self.lookup_ic(&combat_ships_in, &variant_stats_in, member_key)));
                                }
                            }
                            None => {
                                ships[side] = None;
                                convoys[side] = None;
                            }
                        }
                        match u32_of(&participants_in, self.fields.part_owner, p_slot) {
                            Some(owner) => match self.resolve_slot(&links_in, owner) {
                                Ok(slot) => push_unique(&mut countries[side], slot),
                                Err(why) => {
                                    if missing[side].is_none() {
                                        missing[side] = Some(why);
                                    }
                                }
                            },
                            None => {
                                if missing[side].is_none() {
                                    missing[side] = Some("Participant owner was not recorded".to_owned());
                                }
                            }
                        }
                    }
                }
                (ships, convoys, countries, missing, sunk_costs)
            } else {
                let why = participants_in.refusal().to_string();
                ([None, None], [None, None], [Vec::new(), Vec::new()], [Some(why.clone()), Some(why)], Vec::new())
            };

            let fleet_sides = self.read_fleets(combat, &details_in, &task_forces_in, &fleets_in);

            if let Some(state) = self.battles.get_mut(&id) {
                if province.is_some() {
                    state.province = province;
                }
                state.ships = ships;
                state.convoys = convoys;
                state.sunk = sunk;
                state.convoys_sunk = convoys_sunk;
                for (side, (side_countries, side_missing)) in countries.into_iter().zip(countries_missing).enumerate() {
                    if !side_countries.is_empty() || state.countries[side].is_empty() {
                        state.countries[side] = side_countries;
                        state.countries_missing[side] = side_missing;
                    }
                }
                for (member_key, cost) in newly_sunk {
                    state.lost_members.entry(member_key).or_insert(cost);
                }
                state.ic = compute_ic(&state.lost_members, state.sunk);
                state.status = NavalBattleStatus::Ongoing;

                let course = CourseSnapshot {
                    status: state.status,
                    resulted: false,
                    ships: state.ships,
                    convoys: state.convoys,
                    ships_sunk: state.sunk,
                    convoys_sunk: state.convoys_sunk,
                    ic: state.ic,
                };
                if state.last_course.as_ref() != Some(&course) {
                    state.pending_children.push(course.child(at.hour));
                    state.last_course = Some(course);
                }
                let who = WhoSnapshot {
                    countries: state.countries.clone(),
                    missing: state.countries_missing.clone(),
                };
                if state.last_who.as_ref() != Some(&who) {
                    state.pending_children.push(who.child(at.hour));
                    state.last_who = Some(who);
                }
                if state.last_fleets.as_ref() != Some(&fleet_sides) {
                    state.pending_children.push(fleets_child(at.hour, &fleet_sides, &self.names));
                    state.last_fleets = Some(fleet_sides);
                }
                touched_ids.insert(id);
            }
        }

        let ended_live: Vec<(u64, i32)> = self.active_live.keys().filter(|live_key| !current_live.contains(*live_key)).copied().collect();
        for live_key in ended_live {
            self.active_live.remove(&live_key);
            if let Some(&id) = self.live_ids.get(&live_key)
                && self.battles.get(&id).is_some_and(|state| state.status == NavalBattleStatus::Ongoing && state.result_id.is_none())
                && let Some(state) = self.battles.get_mut(&id)
            {
                state.status = NavalBattleStatus::Unknown;
                state.end_seen = true;
                let course = CourseSnapshot {
                    status: state.status,
                    resulted: false,
                    ships: state.ships,
                    convoys: state.convoys,
                    ships_sunk: state.sunk,
                    convoys_sunk: state.convoys_sunk,
                    ic: state.ic,
                };
                if state.last_course.as_ref() != Some(&course) {
                    state.pending_children.push(course.child(at.hour));
                    state.last_course = Some(course);
                }
                touched_ids.insert(id);
            }
        }
        for live_key in current_live {
            if !self.active_live.contains_key(&live_key) {
                self.active_live.insert(live_key, ());
            }
        }

        let mut rc_by_result: HashMap<u64, Vec<(u8, u32, u32)>> = HashMap::new();
        if res_countries_in.complete() {
            for (r_slot, key) in res_countries_in.rows() {
                let result = (key >> 40) as u64;
                let list = (key >> 32) as u8;
                let country = key as u32;
                let ordinal = u32_of(&res_countries_in, self.fields.rc_ordinal, r_slot).unwrap_or(u32::MAX);
                rc_by_result.entry(result).or_default().push((list, ordinal, country));
            }
            for list in rc_by_result.values_mut() {
                list.sort_unstable_by_key(|&(side, ord, raw)| (side, ord, raw));
            }
        }

        let mut sources_by_result: HashMap<u64, Vec<(u64, i32)>> = HashMap::new();
        if res_sources_in.complete() {
            for (s_slot, _) in res_sources_in.rows() {
                let Some(result) = res_sources_in.number(self.fields.src_result, s_slot).and_then(|v| u64::try_from(v).ok()) else {
                    continue;
                };
                let Some(combat) = res_sources_in.number(self.fields.src_combat, s_slot).and_then(|v| u64::try_from(v).ok()) else {
                    continue;
                };
                let created = res_sources_in
                    .number(self.fields.src_created_hour, s_slot)
                    .and_then(|v| i32::try_from(v).ok())
                    .unwrap_or(at.hour);
                sources_by_result.entry(result).or_default().push((combat, created));
            }
        }

        let mut result_rows = results_in.rows();
        result_rows.sort_unstable_by_key(|&(_, key)| key);
        for (r_slot, key) in result_rows {
            let result_id = key as u64;
            let Some(result_hour) = results_in.number(self.fields.res_hour, r_slot).and_then(|v| i32::try_from(v).ok()) else {
                continue;
            };
            let province = u32_of(&results_in, self.fields.res_province, r_slot);
            let port_strike = results_in.number(self.fields.res_flag_a, r_slot).is_some_and(|f| f != 0);
            let status = match results_in.number(self.fields.res_winner, r_slot) {
                Some(1) => NavalBattleStatus::AttackerWon,
                Some(2) => NavalBattleStatus::DefenderWon,
                _ => NavalBattleStatus::Unknown,
            };

            let obs_slot = if observations_in.complete() {
                observations_in.find(u128::from(result_id)).filter(|&s| {
                    observations_in.number(self.fields.obs_refusal, s) == Some(i64::from(NavalResultObservationRow::OBSERVED))
                })
            } else {
                None
            };

            let linked_live = obs_slot.and_then(|s| {
                let combat = observations_in.number(self.fields.obs_combat, s).and_then(|v| u64::try_from(v).ok())?;
                let first_hour = observations_in.number(self.fields.obs_first_hour, s).and_then(|v| i32::try_from(v).ok())?;
                self.live_ids.get(&(combat, first_hour)).copied()
            });

            let id = if let Some(existing) = self.result_ids.get(&result_id).copied() {
                existing
            } else if let Some(live_id) = linked_live {
                self.result_ids.insert(result_id, live_id);
                live_id
            } else {
                let id = self.next_id;
                self.next_id += 1;
                self.result_ids.insert(result_id, id);
                self.unread.insert(id);
                let mut desired_results = BTreeSet::new();
                desired_results.insert(result_id);
                self.battles.insert(
                    id,
                    TrackedNaval {
                        key: NavalBattleKey::Result { id: result_id },
                        born: at.hour,
                        start_hour: result_hour,
                        end_hour: Some(result_hour),
                        end_seen: true,
                        province,
                        port_strike,
                        status,
                        result_id: Some(result_id),
                        countries: [Vec::new(), Vec::new()],
                        countries_missing: [None, None],
                        ships: [None, None],
                        convoys: [None, None],
                        sunk: [None, None],
                        convoys_sunk: [None, None],
                        lost_members: BTreeMap::new(),
                        ic: [None, None],
                        ship_read: None,
                        source_combats: BTreeMap::new(),
                        desired_combats: BTreeSet::new(),
                        desired_results,
                        indexed_combats: BTreeSet::new(),
                        indexed_results: BTreeSet::new(),
                        last_course: None,
                        last_who: None,
                        last_fleets: None,
                        pending_children: Vec::new(),
                        last_digest: None,
                    },
                );
                id
            };

            let (res_countries, res_missing) = if res_countries_in.complete() {
                let mut countries = [Vec::new(), Vec::new()];
                let mut missing = [None, None];
                if let Some(entries) = rc_by_result.get(&result_id) {
                    for &(list, _, raw) in entries {
                        let side = match list {
                            0 => 0,
                            1 => 1,
                            _ => continue,
                        };
                        match self.resolve_slot(&links_in, raw) {
                            Ok(slot) => push_unique(&mut countries[side], slot),
                            Err(why) => {
                                if missing[side].is_none() {
                                    missing[side] = Some(why);
                                }
                            }
                        }
                    }
                }
                (countries, missing)
            } else {
                let why = res_countries_in.refusal().to_string();
                ([Vec::new(), Vec::new()], [Some(why.clone()), Some(why)])
            };

            let obs_counts = obs_slot.map(|s| {
                (
                    [u32_of(&observations_in, self.fields.obs_atk_ships, s), u32_of(&observations_in, self.fields.obs_def_ships, s)],
                    [u32_of(&observations_in, self.fields.obs_atk_convoys, s), u32_of(&observations_in, self.fields.obs_def_convoys, s)],
                    [u32_of(&observations_in, self.fields.obs_atk_sunk, s), u32_of(&observations_in, self.fields.obs_def_sunk, s)],
                    [u32_of(&observations_in, self.fields.obs_atk_conv_sunk, s), u32_of(&observations_in, self.fields.obs_def_conv_sunk, s)],
                )
            });

            if let Some(state) = self.battles.get_mut(&id) {
                state.desired_results.insert(result_id);
                state.result_id = Some(result_id);
                state.end_hour = Some(result_hour);
                state.end_seen = true;
                if province.is_some() {
                    state.province = province;
                }
                state.port_strike |= port_strike;
                state.status = status;
                if let Some(srcs) = sources_by_result.get(&result_id) {
                    for &(combat, created) in srcs {
                        state.desired_combats.insert(combat);
                        self.by_combat.entry(combat).or_default().insert(id);
                        state.source_combats.entry(combat).and_modify(|(s, e)| {
                            *s = (*s).min(created);
                            *e = (*e).max(result_hour);
                        }).or_insert((created, result_hour));
                    }
                }
                if let Some((ships, convoys, sunk, convoys_sunk)) = obs_counts {
                    state.ships = ships;
                    state.convoys = convoys;
                    state.sunk = sunk;
                    state.convoys_sunk = convoys_sunk;
                    state.ic = compute_ic(&state.lost_members, state.sunk);
                }
                for (side, (side_countries, side_missing)) in res_countries.into_iter().zip(res_missing).enumerate() {
                    if !side_countries.is_empty() || state.countries[side].is_empty() {
                        state.countries[side] = side_countries;
                        state.countries_missing[side] = side_missing;
                    }
                }
                let course = CourseSnapshot {
                    status: state.status,
                    resulted: true,
                    ships: state.ships,
                    convoys: state.convoys,
                    ships_sunk: state.sunk,
                    convoys_sunk: state.convoys_sunk,
                    ic: state.ic,
                };
                if state.last_course.as_ref() != Some(&course) {
                    state.pending_children.push(course.child(at.hour));
                    state.last_course = Some(course);
                }
                let who = WhoSnapshot {
                    countries: state.countries.clone(),
                    missing: state.countries_missing.clone(),
                };
                if state.last_who.as_ref() != Some(&who) {
                    state.pending_children.push(who.child(at.hour));
                    state.last_who = Some(who);
                }
                touched_ids.insert(id);
            }
        }

        if sunk_in.complete() {
            let entries = match sunk_in.rows().first() {
                None => Vec::new(),
                Some(&(slot, _)) => match sunk_in.opaque::<Vec<SunkShipEntry>>(self.fields.sunk_entries, slot) {
                    Some(Ok(list)) => list,
                    _ => Vec::new(),
                },
            };
            let mut newly_seen = Vec::new();
            for entry in entries {
                if !self.seen_sinkings.get(&entry.sink_hour).is_some_and(|bucket| bucket.contains(&entry)) {
                    self.seen_sinkings.get_or_insert_with(entry.sink_hour, Vec::new).push(entry.clone());
                    newly_seen.push(entry);
                }
            }
            let reading: Vec<u64> = self.unread.iter().copied().filter(|id| self.battles.get(id).is_some_and(|state| state.start_hour <= at.hour)).collect();
            for id in reading {
                self.unread.remove(&id);
                if let Some(state) = self.battles.get_mut(&id) {
                    state.ship_read = Some(at.hour);
                    touched_ids.insert(id);
                }
            }
            for entry in &newly_seen {
                if entry.battle == 0 {
                    continue;
                }
                let named = self.ship_key(&tokens_in, entry);
                let matching: Vec<u64> = self
                    .by_combat
                    .get(&entry.battle)
                    .into_iter()
                    .flatten()
                    .filter_map(|id| self.battles.get(id).map(|state| (id, state)))
                    .filter(|(_, state)| match state.key {
                        NavalBattleKey::Live { combat, first_hour } => {
                            combat == entry.battle
                                && entry.sink_hour >= first_hour
                                && state.end_hour.is_none_or(|end| entry.sink_hour <= end)
                        }
                        NavalBattleKey::Result { .. } => state
                            .source_combats
                            .get(&entry.battle)
                            .is_some_and(|&(s, e)| entry.sink_hour >= s && entry.sink_hour <= e),
                    })
                    .map(|(&id, _)| id)
                    .collect();
                for id in matching {
                    let ship: ShipKey = (id, entry.sink_hour, entry.victim_country, entry.battle);
                    if self.emitted_ships.get(&ship).is_some_and(|names| names.contains(&entry.ship_name)) {
                        continue;
                    }
                    self.emitted_ships.get_or_insert_with(ship, Vec::new).push(entry.ship_name.clone());
                    if let Some(state) = self.battles.get_mut(&id) {
                        state.pending_children.push(ship_child(at.hour, entry.sink_hour, named.clone(), &self.names));
                        touched_ids.insert(id);
                    }
                }
            }
        }

        for id in touched_ids {
            self.publish(id);
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.settle_kept();
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out)
            && self.live_ids.export(LIVE_IDS, out, put_id)
            && self.result_ids.export(RESULT_IDS, out, put_id)
            && self.battles.export(BATTLES, out, put_battle)
            && self.active_live.export(ACTIVE_LIVE, out, put_unit)
            && self.seen_sinkings.export(SEEN_SINKINGS, out, put_sinkings)
            && self.emitted_ships.export(EMITTED_SHIPS, out, put_ship_names)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, LIVE_IDS, RESULT_IDS, BATTLES, ACTIVE_LIVE, SEEN_SINKINGS, EMITTED_SHIPS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the naval battle details' loose fields are not one record".to_owned());
        };
        self.next_id = handover::read("naval battle details' fields", bytes, |r| r.u64())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.live_ids.import(LIVE_IDS, records, id_of)?;
        self.result_ids.import(RESULT_IDS, records, id_of)?;
        self.battles.import(BATTLES, records, battle_of)?;
        self.active_live.import(ACTIVE_LIVE, records, unit_of)?;
        self.seen_sinkings.import(SEEN_SINKINGS, records, sinkings_of)?;
        self.emitted_ships.import(EMITTED_SHIPS, records, ship_names_of)?;
        self.unread.clear();
        self.by_combat.clear();
        for (&id, state) in self.battles.iter() {
            if state.ship_read.is_none() {
                self.unread.insert(id);
            }
            if let NavalBattleKey::Live { combat, .. } = state.key {
                self.by_combat.entry(combat).or_default().insert(id);
            }
            for &combat in state.source_combats.keys() {
                self.by_combat.entry(combat).or_default().insert(id);
            }
        }
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let live_ids = self.live_ids.changed(LIVE_IDS, out, put_id);
        let result_ids = self.result_ids.changed(RESULT_IDS, out, put_id);
        let battles = self.battles.changed(BATTLES, out, put_battle);
        let active_live = self.active_live.changed(ACTIVE_LIVE, out, put_unit);
        let seen_sinkings = self.seen_sinkings.changed(SEEN_SINKINGS, out, put_sinkings);
        let emitted_ships = self.emitted_ships.changed(EMITTED_SHIPS, out, put_ship_names);
        scalars && log && live_ids && result_ids && battles && active_live && seen_sinkings && emitted_ships
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }

    fn next_wake(&self) -> Option<i32> {
        let mut wake: Option<i32> = None;
        for id in &self.unread {
            if let Some(state) = self.battles.get(id) {
                wake = Some(wake.map_or(state.start_hour, |w| w.min(state.start_hour)));
            }
        }
        wake
    }
}

fn dark_runs_of(page: &Page) -> Vec<HourSpan> {
    page.gaps.iter().filter_map(|run| HourSpan::new(run.first, run.last)).collect()
}

fn split_text_cell(cell: &Cell) -> (Option<String>, Option<String>) {
    match cell {
        Cell::Text(TextValue::Known(t)) => (Some(t.as_str().to_owned()), None),
        Cell::Text(TextValue::Partial { text, reason, .. }) => (Some(text.as_str().to_owned()), Some(reason.as_str().to_owned())),
        Cell::Text(TextValue::NotRecorded(why)) | Cell::Text(TextValue::NotApplicable(why)) | Cell::Text(TextValue::Pending(why)) => {
            (None, Some(why.as_str().to_owned()))
        }
        _ => (None, None),
    }
}

fn cell_str(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(t) => t.text().map(|s| s.as_str()),
        Cell::Key(k) => Some(k.as_str()),
        _ => None,
    }
}

fn cell_u32(cell: &Cell) -> Option<u32> {
    match cell {
        Cell::Int(n) => u32::try_from(*n).ok(),
        _ => None,
    }
}

fn cell_i64(cell: &Cell) -> Option<i64> {
    match cell {
        Cell::Int(n) => Some(*n),
        _ => None,
    }
}

fn decode_detail(occurrences: &[Occurrence], key: NavalBattleKey, as_of_hour: i32, dark_runs: &[HourSpan]) -> Option<NavalBattleDetail> {
    let last = occurrences.last()?;
    let cells = &last.cells;
    let start_hour = match cells.get(COL_START) {
        Some(Cell::Int(h)) => i32::try_from(*h).unwrap_or(as_of_hour),
        _ => as_of_hour,
    };
    let end_hour = match cells.get(COL_END) {
        Some(Cell::Int(h)) => i32::try_from(*h).ok(),
        _ => None,
    };
    let end_seen = matches!(cells.get(COL_END_SEEN), Some(Cell::Int(1)));
    let province = occurrences.iter().rev().find_map(|o| match o.cells.get(COL_PROVINCE) {
        Some(Cell::Int(p)) => u32::try_from(*p).ok().filter(|&p| p != 0),
        _ => None,
    });
    let port_strike = matches!(cells.get(COL_PORT_STRIKE), Some(Cell::Int(1)));
    let (place, place_missing) = split_text_cell(cells.get(COL_PLACE).unwrap_or(&Cell::Empty));
    let status = cell_str(cells.get(COL_STATUS).unwrap_or(&Cell::Empty))
        .map(NavalBattleStatus::parse)
        .unwrap_or(NavalBattleStatus::Unknown);
    let (att_slots, att_miss) = cell_str(cells.get(COL_ATTACKERS).unwrap_or(&Cell::Empty))
        .and_then(decode_country_side)
        .unwrap_or_else(|| (Vec::new(), None));
    let (def_slots, def_miss) = cell_str(cells.get(COL_DEFENDERS).unwrap_or(&Cell::Empty))
        .and_then(decode_country_side)
        .unwrap_or_else(|| (Vec::new(), None));
    let ship_read = occurrences.iter().rev().find_map(|o| match o.cells.get(COL_SHIP_READ) {
        Some(Cell::Int(h)) => i32::try_from(*h).ok().filter(|&h| h <= as_of_hour),
        _ => None,
    });

    let mut reads: Vec<NavalCourseRead> = Vec::new();
    let mut fleet_reads: Vec<NavalFleetRead> = Vec::new();
    let mut named_ships: Vec<NavalNamedShip> = Vec::new();
    let mut cur_countries = [att_slots.clone(), def_slots.clone()];
    let mut cur_missing = [att_miss.clone(), def_miss.clone()];

    for occ in occurrences {
        for child in &occ.children {
            if child.hour > as_of_hour {
                continue;
            }
            let Some(tag) = child.cells.first().and_then(Cell::key).map(|k| k.as_str()) else {
                continue;
            };
            match tag {
                CHILD_WHO => {
                    if let Some((a, am)) = cell_str(child.cells.get(1).unwrap_or(&Cell::Empty)).and_then(decode_country_side) {
                        cur_countries[0] = a;
                        cur_missing[0] = am;
                    }
                    if let Some((d, dm)) = cell_str(child.cells.get(2).unwrap_or(&Cell::Empty)).and_then(decode_country_side) {
                        cur_countries[1] = d;
                        cur_missing[1] = dm;
                    }
                    if let Some(last_read) = reads.last_mut()
                        && last_read.hour == child.hour
                    {
                        last_read.countries = cur_countries.clone();
                        last_read.countries_missing = cur_missing.clone();
                    }
                }
                CHILD_COURSE => {
                    let st = cell_str(child.cells.get(1).unwrap_or(&Cell::Empty))
                        .map(NavalBattleStatus::parse)
                        .unwrap_or(NavalBattleStatus::Unknown);
                    let resulted = matches!(child.cells.get(2), Some(Cell::Int(1)));
                    reads.push(NavalCourseRead {
                        hour: child.hour,
                        status: st,
                        resulted,
                        ships: [
                            cell_u32(child.cells.get(3).unwrap_or(&Cell::Empty)),
                            cell_u32(child.cells.get(4).unwrap_or(&Cell::Empty)),
                        ],
                        convoys: [
                            cell_u32(child.cells.get(5).unwrap_or(&Cell::Empty)),
                            cell_u32(child.cells.get(6).unwrap_or(&Cell::Empty)),
                        ],
                        ships_sunk: [
                            cell_u32(child.cells.get(7).unwrap_or(&Cell::Empty)),
                            cell_u32(child.cells.get(8).unwrap_or(&Cell::Empty)),
                        ],
                        convoys_sunk: [
                            cell_u32(child.cells.get(9).unwrap_or(&Cell::Empty)),
                            cell_u32(child.cells.get(10).unwrap_or(&Cell::Empty)),
                        ],
                        ic_fixed5: [
                            cell_i64(child.cells.get(11).unwrap_or(&Cell::Empty)),
                            cell_i64(child.cells.get(12).unwrap_or(&Cell::Empty)),
                        ],
                        countries: cur_countries.clone(),
                        countries_missing: cur_missing.clone(),
                    });
                }
                CHILD_FLEETS => {
                    let a = cell_str(child.cells.get(1).unwrap_or(&Cell::Empty))
                        .and_then(decode_fleet_side)
                        .unwrap_or_else(|| NavalFleetSide::unknown(FLEETS_NOT_RECORDED));
                    let d = cell_str(child.cells.get(2).unwrap_or(&Cell::Empty))
                        .and_then(decode_fleet_side)
                        .unwrap_or_else(|| NavalFleetSide::unknown(FLEETS_NOT_RECORDED));
                    fleet_reads.push(NavalFleetRead { hour: child.hour, sides: [a, d] });
                }
                CHILD_SHIP => {
                    let sink_hour = match child.cells.get(1) {
                        Some(Cell::Int(h)) => i32::try_from(*h).unwrap_or(child.hour),
                        _ => child.hour,
                    };
                    let name = cell_str(child.cells.get(2).unwrap_or(&Cell::Empty)).map(str::to_owned);
                    let class_name = cell_str(child.cells.get(3).unwrap_or(&Cell::Empty)).map(str::to_owned);
                    let (cause, cause_missing) = split_text_cell(child.cells.get(4).unwrap_or(&Cell::Empty));
                    named_ships.push(NavalNamedShip {
                        sink_hour,
                        known_at: child.hour,
                        name,
                        class_name,
                        cause,
                        cause_missing,
                    });
                }
                _ => {}
            }
        }
    }

    reads.sort_by_key(|r| (r.hour, r.resulted));
    fleet_reads.sort_by_key(|r| r.hour);
    named_ships.sort_by(|a, b| a.sink_hour.cmp(&b.sink_hour).then_with(|| a.name.cmp(&b.name)));

    let course_end = end_hour.unwrap_or(as_of_hour).min(as_of_hour);
    let gaps = dark_runs
        .iter()
        .filter_map(|g| HourSpan::new(g.first.max(start_hour), g.last.min(course_end)))
        .collect();
    let result_hour = reads.iter().rev().find(|r| r.resulted).map(|r| r.hour).or(end_hour);

    Some(NavalBattleDetail {
        key,
        start_hour,
        end_hour,
        end_seen,
        province,
        port_strike,
        place,
        place_missing,
        status,
        result_hour,
        final_countries: [att_slots, def_slots],
        final_countries_missing: [att_miss, def_miss],
        reads,
        fleet_reads,
        named_ships,
        ship_read,
        gaps,
        unavailable: None,
    })
}

pub fn read_detail_with<F>(read: &mut F, key: NavalBattleKey, as_of_hour: i32) -> Result<Option<NavalBattleDetail>, String>
where
    F: FnMut(i32, Ask) -> Result<Page, String>,
{
    let filter = match key {
        NavalBattleKey::Live { combat, .. } => Filter::one(COL_COMBAT as u8, combat),
        NavalBattleKey::Result { id } => Filter::one(COL_RESULT as u8, id),
    };
    let page = read(as_of_hour, Ask { offset: 0, limit: u32::MAX, filter: Some(filter), sift: Default::default() })?;
    let dark_runs = dark_runs_of(&page);
    let want = key.encode();
    let mut matched: Vec<Occurrence> = page
        .rows
        .into_iter()
        .map(|row| row.occurrence)
        .filter(|occ| match key {
            NavalBattleKey::Live { .. } => occ.cells.get(COL_KEY).and_then(Cell::key).is_some_and(|k| k.as_str() == want),
            NavalBattleKey::Result { .. } => true,
        })
        .collect();
    matched.sort_by_key(|occ| (occ.born, occ.id));
    Ok(decode_detail(&matched, key, as_of_hour, &dark_runs))
}

pub fn read_detail(source: &mut dyn Source, key: NavalBattleKey, as_of_hour: i32) -> Result<Option<NavalBattleDetail>, String> {
    read_detail_with(&mut |hour, ask| log_read::page(source, hour, ask), key, as_of_hour)
}

pub fn summary_from_sinking(occ: &Occurrence) -> SinkingSummary {
    let sink_hour = sinkings_log::sink_hour(occ).unwrap_or(occ.born);
    let (ship, ship_missing) = split_text_cell(occ.cells.get(sinkings_log::COL_SHIP).unwrap_or(&Cell::Empty));
    let (class_name, class_missing) = split_text_cell(occ.cells.get(sinkings_log::COL_CLASS).unwrap_or(&Cell::Empty));
    let (victim_slot, victim_missing) = match occ.cells.get(sinkings_log::COL_VICTIM) {
        Some(Cell::Int(slot)) => (u32::try_from(*slot).ok(), None),
        Some(other) => (None, split_text_cell(other).1),
        None => (None, None),
    };
    let (killer_slot, killer_missing) = match occ.cells.get(sinkings_log::COL_ATTACKER) {
        Some(Cell::Int(slot)) => (u32::try_from(*slot).ok(), None),
        Some(other) => (None, split_text_cell(other).1),
        None => (None, None),
    };
    let (sea_zone, sea_zone_missing) = split_text_cell(occ.cells.get(sinkings_log::COL_SEA_ZONE).unwrap_or(&Cell::Empty));
    let (cause, cause_missing) = split_text_cell(occ.cells.get(sinkings_log::COL_CAUSE).unwrap_or(&Cell::Empty));
    let (combat_ref, battle_missing) = match sinkings_log::combat_ref(occ) {
        Ok(r) => (Some(r.0), None),
        Err(why) => (None, Some(why)),
    };
    SinkingSummary {
        occurrence: OccurrenceId { born: occ.born, id: occ.id },
        sink_hour,
        ship,
        ship_missing,
        class_name,
        class_missing,
        victim_slot,
        victim_missing,
        killer_slot,
        killer_missing,
        sea_zone,
        sea_zone_missing,
        cause,
        cause_missing,
        combat_ref,
        battle_missing,
    }
}

pub fn read_sinking_summary_with<F>(
    read: &mut F,
    occurrence: OccurrenceId,
    as_of_hour: i32,
) -> Result<Option<(SinkingSummary, Occurrence)>, String>
where
    F: FnMut(i32, Ask) -> Result<Page, String>,
{
    if occurrence.born > as_of_hour {
        return Ok(None);
    }
    let page = read(occurrence.born, Ask { offset: 0, limit: 512, filter: None, sift: Default::default() })?;
    for row in page.rows {
        if row.occurrence.born == occurrence.born && row.occurrence.id == occurrence.id {
            let summary = summary_from_sinking(&row.occurrence);
            return Ok(Some((summary, row.occurrence)));
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use dataset::Registration;
    use dataset::testing::{Campaign, recording, snapshot};
    use game_model::land_battle::Figure;
    use replay_data::rows::{
        CountryLinkRow, FleetRow, LexicalTokenRow, NavalBattleRow, NavalCombatDetailsRow, NavalCombatParticipantRow,
        NavalCombatRow, NavalCombatShipRow, NavalCombatSideDetails, NavalResultCountryRow, NavalResultObservationRow,
        NavalResultRow, NavalResultSourceRow, Recorded, SunkShipEntry, SunkShipsRow, TableId, TaskForceRow, VariantStatsRow,
    };
    use timeline::Span;

    use super::*;

    fn battle_campaign() -> Campaign {
        let sunk_entry = SunkShipEntry {
            ship_name: b"BNS Valkor".to_vec(),
            attribution_name: b"ANS Spear".to_vec(),
            class_name: b"Destroyer".to_vec(),
            victim_country: 200,
            attacker_country: 100,
            sink_hour: 1,
            province: 500,
            province_present: 1,
            battle: 77,
            ..Default::default()
        };
        let rec = recording(1, move |s, h| {
            if h > 3 {
                return;
            }
            snapshot(
                s,
                TableId::CountryLinks,
                &[CountryLinkRow { id: 100, canonical_slot: 1 }, CountryLinkRow { id: 200, canonical_slot: 2 }],
            );
            let mut stats = VariantStatsRow { variant: 50, ..Default::default() };
            stats.values[VariantStatsRow::BUILD_COST_IC] = Some(350_000);
            snapshot(s, TableId::VariantStats, &[stats]);
            snapshot(
                s,
                TableId::Fleets,
                &[
                    FleetRow {
                        id: 901,
                        owner: 100,
                        home_base: 1,
                        name: Recorded::Value(Some(b"First Battle Fleet".to_vec())),
                        leader: Recorded::Value(None),
                    },
                    FleetRow {
                        id: 902,
                        owner: 200,
                        home_base: 2,
                        name: Recorded::Value(Some(b"Home Defence Squadron".to_vec())),
                        leader: Recorded::Value(None),
                    },
                ],
            );
            snapshot(
                s,
                TableId::TaskForces,
                &[
                    TaskForceRow {
                        id: 801,
                        fleet: 901,
                        roster_owner: 100,
                        logical_owner: 100,
                        expeditionary_owner: 0,
                        province: 500,
                        mission: 0,
                        route_count: 0,
                        combat_references: 1,
                    },
                    TaskForceRow {
                        id: 802,
                        fleet: 902,
                        roster_owner: 200,
                        logical_owner: 200,
                        expeditionary_owner: 0,
                        province: 500,
                        mission: 0,
                        route_count: 0,
                        combat_references: 1,
                    },
                ],
            );
            snapshot::<LexicalTokenRow>(s, TableId::LexicalTokens, &[]);

            match h {
                0 => {
                    snapshot::<NavalBattleRow>(s, TableId::NavalBattles, &[]);
                    snapshot::<NavalResultRow>(s, TableId::NavalResults, &[]);
                    snapshot::<NavalCombatRow>(s, TableId::NavalCombats, &[]);
                    snapshot::<NavalCombatParticipantRow>(s, TableId::NavalCombatParticipants, &[]);
                    snapshot::<NavalCombatShipRow>(s, TableId::NavalCombatShips, &[]);
                    snapshot::<NavalCombatDetailsRow>(s, TableId::NavalCombatDetails, &[]);
                    snapshot::<NavalResultObservationRow>(s, TableId::NavalResultObservations, &[]);
                    snapshot::<NavalResultCountryRow>(s, TableId::NavalResultCountries, &[]);
                    snapshot::<NavalResultSourceRow>(s, TableId::NavalResultSources, &[]);
                    snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries: vec![] }]);
                }
                1 => {
                    let mut side_a = NavalCombatSideDetails::default();
                    side_a.units = vec![801];
                    let mut side_d = NavalCombatSideDetails::default();
                    side_d.units = vec![802];
                    snapshot(
                        s,
                        TableId::NavalBattles,
                        &[NavalBattleRow {
                            combat: 77,
                            first_hour: 1,
                            attacker_sunk: Recorded::Value(0),
                            defender_sunk: Recorded::Value(1),
                            attacker_convoys_sunk: Recorded::Value(0),
                            defender_convoys_sunk: Recorded::Value(0),
                            ..Default::default()
                        }],
                    );
                    snapshot::<NavalResultRow>(s, TableId::NavalResults, &[]);
                    snapshot(s, TableId::NavalCombats, &[NavalCombatRow { id: 77, province: 500, ..Default::default() }]);
                    snapshot(
                        s,
                        TableId::NavalCombatParticipants,
                        &[
                            NavalCombatParticipantRow { combat: 77, side: 0, battle_slot: 0, ship: 501, owner: 100, state: 0 },
                            NavalCombatParticipantRow { combat: 77, side: 1, battle_slot: 0, ship: 601, owner: 200, state: SUNK_FLAG as u32 },
                        ],
                    );
                    snapshot(
                        s,
                        TableId::NavalCombatShips,
                        &[NavalCombatShipRow {
                            combat: 77,
                            side: 1,
                            battle_slot: 0,
                            ship: 601,
                            owner: 200,
                            state: SUNK_FLAG as u32,
                            variant: 50,
                            ..Default::default()
                        }],
                    );
                    snapshot(
                        s,
                        TableId::NavalCombatDetails,
                        &[NavalCombatDetailsRow {
                            combat: 77,
                            province: 500,
                            day: 1,
                            duration: 1,
                            progress: 0,
                            sides: [side_a, side_d],
                            custom_sea: None,
                            custom_sea_error: 0,
                        }],
                    );
                    snapshot::<NavalResultObservationRow>(s, TableId::NavalResultObservations, &[]);
                    snapshot::<NavalResultCountryRow>(s, TableId::NavalResultCountries, &[]);
                    snapshot::<NavalResultSourceRow>(s, TableId::NavalResultSources, &[]);
                    snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries: vec![sunk_entry.clone()] }]);
                }
                _ => {
                    snapshot::<NavalBattleRow>(s, TableId::NavalBattles, &[]);
                    snapshot(
                        s,
                        TableId::NavalResults,
                        &[NavalResultRow { id: 900, province: 500, result_hour: 2, winning_side: 1, ..Default::default() }],
                    );
                    snapshot::<NavalCombatRow>(s, TableId::NavalCombats, &[]);
                    snapshot::<NavalCombatParticipantRow>(s, TableId::NavalCombatParticipants, &[]);
                    snapshot::<NavalCombatShipRow>(s, TableId::NavalCombatShips, &[]);
                    snapshot::<NavalCombatDetailsRow>(s, TableId::NavalCombatDetails, &[]);
                    snapshot(
                        s,
                        TableId::NavalResultObservations,
                        &[NavalResultObservationRow {
                            result: 900,
                            refusal: NavalResultObservationRow::OBSERVED,
                            combat: 77,
                            first_hour: Recorded::Value(1),
                            attacker_ships: Recorded::Value(1),
                            attacker_convoys: Recorded::Value(0),
                            attacker_sunk: Recorded::Value(0),
                            attacker_convoys_sunk: Recorded::Value(0),
                            defender_ships: Recorded::Value(1),
                            defender_convoys: Recorded::Value(2),
                            defender_sunk: Recorded::Value(1),
                            defender_convoys_sunk: Recorded::Value(1),
                            ..Default::default()
                        }],
                    );
                    snapshot(
                        s,
                        TableId::NavalResultCountries,
                        &[
                            NavalResultCountryRow { result: 900, list: 0, country: 100, ordinal: 0 },
                            NavalResultCountryRow { result: 900, list: 1, country: 200, ordinal: 0 },
                        ],
                    );
                    snapshot::<NavalResultSourceRow>(s, TableId::NavalResultSources, &[]);
                    snapshot(s, TableId::SunkShips, &[SunkShipsRow { entries: vec![sunk_entry.clone()] }]);
                }
            }
        });
        Campaign {
            facts: Facts::default(),
            recording: rec,
            stretches: vec![(0, 0, 3)],
            span: Span::new(0, 3).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn naval_battle_details_records_course_fleets_named_ships_and_sinking_summary() {
        let campaign = battle_campaign();
        let reg = Registration::Stream(&DATASET);
        let instance = BATTLE_DETAILS.instance(BATTLE_DETAILS.defaults());
        let mut baked = dataset_fixtures::log(&campaign, reg, &instance);

        let key = NavalBattleKey::Live { combat: 77, first_hour: 1 };
        let detail = read_detail_with(&mut |hour, ask| Ok(baked.page(hour, ask)), key, 3)
            .expect("read")
            .expect("detail present");
        assert_eq!(detail.status, NavalBattleStatus::AttackerWon);
        assert_eq!(detail.end_hour, Some(2));
        let (_, fleets) = detail.fleets_at(1, false, 3);
        assert_eq!(fleets[0].names, vec!["First Battle Fleet".to_owned()]);
        assert_eq!(fleets[1].names, vec!["Home Defence Squadron".to_owned()]);
        let (_, ships) = detail.named_ships_at(3, true, 3);
        assert_eq!(ships.len(), 1);
        assert_eq!(ships[0].name.as_deref(), Some("BNS Valkor"));
        let figs = detail.figures_at(3, true, 3);
        assert_eq!(figs[1].ships_sunk, Figure::Known { value: 1, so_far: false });
        assert_eq!(figs[1].convoys_sunk, Figure::Known { value: 1, so_far: false });
        assert_eq!(figs[1].ic_fixed5, Figure::Known { value: 350_000, so_far: false });

        let sunk_inst = sinkings_log::SINKINGS_LOG.instance(sinkings_log::SINKINGS_LOG.defaults());
        let mut sunk_baked = dataset_fixtures::log(&campaign, Registration::Stream(&sinkings_log::DATASET), &sunk_inst);
        let (summary, _) = read_sinking_summary_with(&mut |hour, ask| Ok(sunk_baked.page(hour, ask)), OccurrenceId { born: 1, id: 0 }, 3)
            .expect("sinking read")
            .expect("sinking present");
        assert_eq!(summary.ship.as_deref(), Some("BNS Valkor"));
        assert_eq!(summary.combat_ref, Some(77));
        assert_eq!(summary.sink_hour, 1);
    }

    #[test]
    fn naval_battle_details_satisfies_stream_and_carry_invariants() {
        let campaign = battle_campaign();
        let reg = Registration::Stream(&DATASET);
        let instance = BATTLE_DETAILS.instance(BATTLE_DETAILS.defaults());
        dataset_fixtures::shapes::property(&campaign, reg, &instance, 16).unwrap();
    }
}

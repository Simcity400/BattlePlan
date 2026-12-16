use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use dataset::chart_read::Source;
use dataset::definitions::{Definitions, province_terrain_name};
use dataset::designs::{self, Designs};
use dataset::fold::{self, HOLDER_TABLES, Holders, Hour, In, Input, Seed};
use dataset::handover::{self, Kept};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, Child, Filter, LogOut, Occurrence};
use dataset::log_read::{self, Ask, Page};
use dataset::rows::{label, reason};
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Identities, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::{HourSpan, LandBattleKey, PLACE_NOT_RECORDED, clamp_open_span};
use game_model::land_battle::{
    BattleResult, CASUALTIES_NOT_RECORDED, CourseRun, END_HOUR_MISSING, EquipmentEntry, IC_UNRECORDED, LandBattleCourse, LossRead,
    MEN_PARTIAL_REASON, MEN_UNREAD, NO_EQUIPMENT_READ, PROGRESS_NOT_RECORDED, ProgressRead, RESULT_NOT_RECORDED, RESULT_ONLY_MEN,
    TERRAIN_PROVINCE_MISSING, decode_equipment_entries, design_ic_fixed5, encode_equipment_entries, total_ic_fixed5,
};
use game_model::land_combat_progress::land_progress;
use replay_data::rows::{DivisionManpowerContributor, LandBattleEndRow, LandEquipmentLoss, TableId, TagHolderRow};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Text, TextValue};

use crate::battles_log::{ATTACKER_WON, DEFENDER_WON, ONGOING};
use crate::combat_edges::{self, Count, Owners, Rosters};
use crate::division_log::{PlaceQuery, PlaceTables, place_key, place_name, place_of_key, place_query};
use crate::template;

pub const COL_KEY: usize = 0;
pub const COL_COMBAT: usize = 1;
pub const COL_START: usize = 2;
pub const COL_START_EXACT: usize = 3;
pub const COL_END: usize = 4;
pub const COL_END_SEEN: usize = 5;
pub const COL_PROVINCE: usize = 6;
pub const COL_PLACE: usize = 7;
pub const COL_TERRAIN: usize = 8;
pub const COL_RESULT: usize = 9;
pub const COL_ATTACKERS: usize = 10;
pub const COL_DEFENDERS: usize = 11;
pub const COL_PEAK_DIVISIONS: usize = 12;
pub const COL_MISSING_NOTES: usize = 13;
const COLUMN_COUNT: usize = 14;

const CHILD_RUN: &str = "run";
const CHILD_RUN_CLOSE: &str = "run-close";
const CHILD_LOSS: &str = "loss";
const CHILD_TERMINAL: &str = "terminal";
const CHILD_PROGRESS: &str = "progress";

const SIDES_NOT_RECORDED: &str = "Participants on this side were not recorded";
const SIDES_PARTIAL: &str = "Some participants on this side were not recorded";
const ENDED_WITHOUT_RESULT: &str = "Battle ended without a recorded result";
const ENDING_KIND_MISSING: &str = "Ending kind not recorded";
const ENDING_NOT_RECORDED: &str = "Ending not recorded";
const PARTICIPANTS_UNREAD: &str = "Progress not recorded: the battle's participants were not read";
const BUILD_COST_FIELD: &str = stringify!(values[9]);

pub static BATTLE_DETAILS: Descriptor = Descriptor {
    name: "land.battle-details",
    version: 6,
    title: "Land battle details",
    shape: Shape::Log,
    key: "One occurrence per land battle incarnation (land:<combat>:<start> or land:<combat>:<start>:<written>) indexed by combat handle, with dated child rows for division/manpower runs, live or terminal casualty and equipment-design reads, and the attacker's progress derived from every participant's organisation; a battle seen only by its result takes its sides from the combat's opening roster and exits in LandCombatEdges, each division named for its owner in Divisions, and its peak divisions from them when no division joined after the opening",
    columns: &[
        ColumnSpec::new("key", CellKind::Text, "Canonical land battle key matching land.battles-log and land.battle-links"),
        ColumnSpec::new("combat", CellKind::Value, "Recorded land combat handle, indexed for direct lookup").indexed(),
        ColumnSpec::new("start", CellKind::Value, "Battle start hour from LandBattles or LandBattleEnds"),
        ColumnSpec::new("start_exact", CellKind::Value, "1 when battle start hour was observed directly, 0 when already under way"),
        ColumnSpec::new("end", CellKind::Value, "Recorded battle end hour from LandBattleEnds when known, or not recorded with its reason"),
        ColumnSpec::new("end_seen", CellKind::Value, "1 when battle end or disappearance was witnessed, 0 while ongoing"),
        ColumnSpec::new("province", CellKind::Value, "Recorded province id from LandCombats or LandBattleEnds, or not recorded"),
        ColumnSpec::new("place", CellKind::Text, "Battle place name resolved through recorded place tables and definitions"),
        ColumnSpec::new("terrain", CellKind::Text, "Province terrain title resolved through the recording's map definitions and localisation"),
        ColumnSpec::new("result", CellKind::Text, "Ongoing, Attacker Won, Defender Won, or not recorded with its reason"),
        ColumnSpec::new("attackers", CellKind::Text, "Latest or final attacker canonical holder slots"),
        ColumnSpec::new("defenders", CellKind::Text, "Latest or final defender canonical holder slots"),
        ColumnSpec::new("peak_divisions", CellKind::Text, "Recorded peak divisions for attacker and defender sides; for a battle seen only by its result, its opening roster when every division that left it was in the opening"),
        ColumnSpec::new("missing_notes", CellKind::Text, "Battle-wide missing reasons for manpower or IC reads when unavailable"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "Hours where LandBattles or LandBattleEnds is incomplete, or recording gaps, are dark and break course runs; missing DivisionLandInputs, VariantStats, LandCombats, LandCombatSides, LandCombatProgress, Divisions or terrain definitions withhold only the affected operands by name, and a participant without a Divisions organisation withholds that hour's progress naming it; a battle seen only by its result has no sides or peak divisions from LandCombatEdges when its combat's opening and exits were not read whole since the line was last dark",
};

const END_FIELDS: [&str; 20] = [
    "kind",
    "end_hour",
    "start_exact",
    "province",
    "peak_attackers",
    "peak_defenders",
    "attacker_manpower",
    "defender_manpower",
    "attackers",
    "defenders",
    "countries_unknown",
    "result_read",
    "winners",
    "attacker_terminal",
    "defender_terminal",
    "result_attackers",
    "result_defenders",
    "result_unknown",
    "attacker_terminal_equipment",
    "defender_terminal_equipment",
];

const FIRST_DESIGN: usize = HOLDER_TABLES.len();
const LINKS_AT: usize = FIRST_DESIGN + 3;
const PROVINCES_AT: usize = FIRST_DESIGN + designs::INPUTS.len();
const PROVINCE_NAMES_AT: usize = PROVINCES_AT + 1;
const STATES_AT: usize = PROVINCES_AT + 2;
const VARIANT_STATS_AT: usize = PROVINCES_AT + 3;
const BATTLES_AT: usize = PROVINCES_AT + 4;
const ENDS_AT: usize = PROVINCES_AT + 5;
const COMBATS_AT: usize = PROVINCES_AT + 6;
const SIDES_AT: usize = PROVINCES_AT + 7;
const PROGRESS_AT: usize = PROVINCES_AT + 8;
const LAND_INPUTS_AT: usize = PROVINCES_AT + 9;
const DIVISIONS_AT: usize = PROVINCES_AT + 10;
const EDGES_AT: usize = PROVINCES_AT + 11;

const INPUTS: [Input; 26] = [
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
    Input { table: TableId::Provinces, columns: &["state"], keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
    Input { table: TableId::States, columns: &["owner", "custom_name", "owner_name"], keyed: true },
    Input { table: TableId::VariantStats, columns: &[BUILD_COST_FIELD], keyed: true },
    Input { table: TableId::LandBattles, columns: &["start_hour", "start_exact", "peak_attackers", "peak_defenders"], keyed: false },
    Input { table: TableId::LandBattleEnds, columns: &END_FIELDS, keyed: false },
    Input { table: TableId::LandCombats, columns: &["province", "attackers", "defenders"], keyed: true },
    Input { table: TableId::LandCombatSides, columns: &["attacker_primary", "attacker_secondary", "defender_primary", "defender_secondary"], keyed: true },
    Input {
        table: TableId::LandCombatProgress,
        columns: &["attacker_manpower_loss", "defender_manpower_loss", "attacker_equipment_losses", "defender_equipment_losses"],
        keyed: true,
    },
    Input { table: TableId::DivisionLandInputs, columns: &["manpower"], keyed: true },
    Input { table: TableId::Divisions, columns: &["organisation", "roster_owner", "expeditionary_owner"], keyed: true },
    combat_edges::EDGES,
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLE_DETAILS,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(LandBattleDetailsFold::new(facts))
}

fn decode_end_key(key: u128) -> (u64, bool, i32) {
    ((key >> 33) as u64, ((key >> 32) & 1) == 1, key as u32 as i32)
}

fn read_side(cell: &Cell) -> bool {
    matches!(cell, Cell::Text(TextValue::Known(_) | TextValue::Partial { .. }))
}

fn slots_cell(slots: &[u32], unknown: bool) -> Cell {
    if slots.is_empty() {
        return Cell::Text(TextValue::NotRecorded(reason(SIDES_NOT_RECORDED)));
    }
    let joined = slots.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
    let Ok(text) = Text::new(joined) else {
        return Cell::Text(TextValue::NotRecorded(reason(SIDES_NOT_RECORDED)));
    };
    if unknown {
        Cell::Text(TextValue::Partial { text, reason: reason(SIDES_PARTIAL), bound: Bound::Partial })
    } else {
        Cell::Text(TextValue::Known(text))
    }
}

fn parse_slots_cell(cell: &Cell) -> (Vec<u32>, bool) {
    match cell {
        Cell::Text(TextValue::Known(text)) => {
            let slots = text.as_str().split(',').filter_map(|p| p.parse::<u32>().ok()).collect();
            (slots, false)
        }
        Cell::Text(TextValue::Partial { text, .. }) => {
            let slots = text.as_str().split(',').filter_map(|p| p.parse::<u32>().ok()).collect();
            (slots, true)
        }
        _ => (Vec::new(), true),
    }
}

fn dedup_slots(raw: impl IntoIterator<Item = u32>, mut map_slot: impl FnMut(u32) -> Option<u32>) -> (Vec<u32>, bool) {
    let mut out = Vec::new();
    let mut unknown = false;
    for id in raw {
        match map_slot(id).filter(|&s| s != TagHolderRow::NONE) {
            Some(slot) => {
                if !out.contains(&slot) {
                    out.push(slot);
                }
            }
            None => unknown = true,
        }
    }
    (out, unknown)
}

fn distinct_handles(list: Option<&[u64]>) -> Option<Vec<u64>> {
    let mut items = list?.to_vec();
    items.sort_unstable();
    items.dedup();
    Some(items)
}

fn battle_progress(members: [Option<&[u64]>; 2], divisions: &In<'_>, col_organisation: usize) -> Result<i64, String> {
    if !divisions.complete() {
        return Err(format!("{PROGRESS_NOT_RECORDED}: {}", divisions.refusal()));
    }
    let [Some(attackers), Some(defenders)] = members else {
        return Err(PARTICIPANTS_UNREAD.to_owned());
    };
    land_progress(attackers, defenders, |member| divisions.find(u128::from(member)).and_then(|slot| divisions.number(col_organisation, slot)))
        .map_err(|member| format!("{PROGRESS_NOT_RECORDED}: participant {member} has no recorded organisation in Divisions at this hour"))
}

fn side_men(handles: Option<&[u64]>, land_inputs: &In<'_>, col_manpower: usize) -> Result<i64, String> {
    if !land_inputs.complete() {
        return Err(format!("{MEN_UNREAD}: {}", land_inputs.refusal()));
    }
    let Some(handles) = handles else {
        return Err(MEN_PARTIAL_REASON.to_owned());
    };
    let mut total = 0_i64;
    for &division in handles {
        let Some(slot) = land_inputs.find(u128::from(division)).filter(|&slot| land_inputs.witnessed(slot)) else {
            return Err(MEN_PARTIAL_REASON.to_owned());
        };
        let Some(Ok(parts)) = land_inputs.opaque::<Vec<DivisionManpowerContributor>>(col_manpower, slot) else {
            return Err(MEN_PARTIAL_REASON.to_owned());
        };
        for part in parts {
            total = total.checked_add(i64::from(part.amount)).ok_or_else(|| "Division manpower overflow".to_owned())?;
        }
    }
    Ok(total)
}

fn resolve_pool(
    pool: Option<&[LandEquipmentLoss]>,
    stats: &In<'_>,
    build_cost_col: usize,
    designs: &mut Designs,
    at: &Hour<'_>,
    holders: &Holders,
) -> (Result<i64, String>, Result<Vec<EquipmentEntry>, String>) {
    let Some(pool) = pool else {
        return (Err(IC_UNRECORDED.to_owned()), Err(NO_EQUIPMENT_READ.to_owned()));
    };
    let mut entries = Vec::with_capacity(pool.len());
    let mut pairs = Vec::with_capacity(pool.len());
    let stats_complete = stats.complete();
    for item in pool {
        let design = designs.design(at, holders, item.variant);
        let (name, name_missing) = match design.name {
            TextValue::Known(t) => (Some(t.as_str().to_owned()), None),
            TextValue::Partial { text, reason, .. } => (Some(text.as_str().to_owned()), Some(reason.as_str().to_owned())),
            TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why) => (None, Some(why.as_str().to_owned())),
        };
        let cost = stats_complete
            .then(|| stats.find(u128::from(item.variant)).and_then(|row| stats.number(build_cost_col, row)))
            .flatten();
        let ic_fixed5 = cost.and_then(|price| design_ic_fixed5(item.amount_raw, price));
        pairs.push((item.amount_raw, cost));
        entries.push(EquipmentEntry {
            variant: item.variant,
            name,
            name_missing,
            amount_raw: item.amount_raw,
            ic_fixed5,
        });
    }
    let ic = if !stats_complete && pool.iter().any(|item| item.amount_raw != 0) {
        Err(String::from("IC lost not recorded"))
    } else {
        total_ic_fixed5(&pairs).ok_or_else(|| IC_UNRECORDED.to_owned())
    };
    (ic, Ok(entries))
}

fn encode_peak(peak: [Option<u32>; 2]) -> Cell {
    let a = peak[0].map_or(String::new(), |n| n.to_string());
    let d = peak[1].map_or(String::new(), |n| n.to_string());
    if a.is_empty() && d.is_empty() {
        return Cell::Empty;
    }
    Cell::Text(TextValue::Known(Text::new(format!("{a},{d}")).expect("peak text non-empty")))
}

fn decode_peak(cell: &Cell) -> [Option<u32>; 2] {
    let Some(text) = cell.text().and_then(|t| t.text()).map(|t| t.as_str()) else {
        return [None, None];
    };
    let Some((a, d)) = text.split_once(',') else {
        return [None, None];
    };
    [a.parse().ok(), d.parse().ok()]
}

fn encode_missing_notes(men: Option<&str>, ic: Option<&str>) -> Cell {
    if men.is_none() && ic.is_none() {
        return Cell::Empty;
    }
    let text = format!("m:{}|i:{}", men.unwrap_or(""), ic.unwrap_or(""));
    Cell::Text(TextValue::Known(Text::new(text).expect("notes non-empty")))
}

fn decode_missing_notes(cell: &Cell) -> (Option<String>, Option<String>) {
    let Some(text) = cell.text().and_then(|t| t.text()).map(|t| t.as_str()) else {
        return (None, None);
    };
    let Some((m, i)) = text.split_once("|i:") else {
        return (None, None);
    };
    let men = m.strip_prefix("m:").filter(|s| !s.is_empty()).map(str::to_owned);
    let ic = (!i.is_empty()).then(|| i.to_owned());
    (men, ic)
}

fn int_or_reason(result: &Result<i64, String>) -> Cell {
    match result {
        Ok(v) => Cell::Int(*v),
        Err(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
    }
}

fn decode_int_or_reason(cell: &Cell, fallback: &str) -> Result<i64, String> {
    match cell {
        Cell::Int(v) => Ok(*v),
        Cell::Text(TextValue::NotRecorded(why)) => Err(why.as_str().to_owned()),
        _ => Err(fallback.to_owned()),
    }
}

fn equipment_cell(result: &Result<Vec<EquipmentEntry>, String>) -> Cell {
    match result {
        Ok(entries) => Cell::Text(TextValue::Known(Text::new(encode_equipment_entries(entries)).expect("equipment text non-empty"))),
        Err(why) => Cell::Text(TextValue::NotRecorded(reason(why))),
    }
}

fn decode_equipment_cell(cell: &Cell) -> Result<Vec<EquipmentEntry>, String> {
    match cell {
        Cell::Text(TextValue::Known(text)) => decode_equipment_entries(text.as_str()).ok_or_else(|| "Equipment data is malformed".to_owned()),
        Cell::Text(TextValue::NotRecorded(why)) => Err(why.as_str().to_owned()),
        _ => Err(NO_EQUIPMENT_READ.to_owned()),
    }
}

const NO_PROVINCE: u8 = 0;

fn detail_key(query: Option<&PlaceQuery>, province: Option<u32>) -> NameKey {
    NameKey::List(vec![place_key(query), province.map_or(NameKey::Code(NO_PROVINCE), |province| NameKey::Id(u64::from(province)))])
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let [place, province] = key?.list() else { return None };
    let province = match province {
        NameKey::Code(NO_PROVINCE) => None,
        NameKey::Id(province) => Some(u32::try_from(*province).ok()?),
        _ => return None,
    };
    let place = place_name(place_of_key(place)?.as_ref(), &facts.names, &facts.definitions);
    Some(Named::Cells(vec![Cell::Text(place), resolve_terrain_cell(province, &facts.names, &facts.definitions)]))
}

fn resolve_terrain_cell(province: Option<u32>, names: &Names, definitions: &Definitions) -> Cell {
    let Some(province) = province.filter(|&p| p != 0) else {
        return Cell::Text(TextValue::NotRecorded(label(TERRAIN_PROVINCE_MISSING)));
    };
    Cell::Text(province_terrain_name(province, names, definitions))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RunSnapshot {
    divisions: [Option<u32>; 2],
    men: [Result<i64, String>; 2],
    countries: [Vec<u32>; 2],
    countries_unknown: [bool; 2],
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct LossSnapshot {
    manpower: [Result<i64, String>; 2],
    ic_fixed5: [Result<i64, String>; 2],
    equipment: [Result<Vec<EquipmentEntry>, String>; 2],
}

fn run_child(hour: i32, snap: &RunSnapshot) -> Child {
    let mut cells = vec![Cell::Empty; COLUMN_COUNT];
    cells[0] = Cell::Key(RowKey::new(CHILD_RUN));
    cells[1] = snap.divisions[0].map_or(Cell::Empty, |n| Cell::Int(i64::from(n)));
    cells[2] = snap.divisions[1].map_or(Cell::Empty, |n| Cell::Int(i64::from(n)));
    cells[3] = int_or_reason(&snap.men[0]);
    cells[4] = int_or_reason(&snap.men[1]);
    cells[5] = slots_cell(&snap.countries[0], snap.countries_unknown[0]);
    cells[6] = slots_cell(&snap.countries[1], snap.countries_unknown[1]);
    Child { hour, cells, named: None }
}

fn run_close_child(hour: i32, last_live_hour: i32) -> Child {
    let mut cells = vec![Cell::Empty; COLUMN_COUNT];
    cells[0] = Cell::Key(RowKey::new(CHILD_RUN_CLOSE));
    cells[1] = Cell::Int(i64::from(last_live_hour));
    Child { hour, cells, named: None }
}

fn progress_child(hour: i32, progress: &Result<i64, String>) -> Child {
    let mut cells = vec![Cell::Empty; COLUMN_COUNT];
    cells[0] = Cell::Key(RowKey::new(CHILD_PROGRESS));
    cells[1] = int_or_reason(progress);
    Child { hour, cells, named: None }
}

fn loss_child(hour: i32, terminal: bool, snap: &LossSnapshot) -> Child {
    let mut cells = vec![Cell::Empty; COLUMN_COUNT];
    cells[0] = Cell::Key(RowKey::new(if terminal { CHILD_TERMINAL } else { CHILD_LOSS }));
    cells[1] = int_or_reason(&snap.manpower[0]);
    cells[2] = int_or_reason(&snap.manpower[1]);
    cells[3] = int_or_reason(&snap.ic_fixed5[0]);
    cells[4] = int_or_reason(&snap.ic_fixed5[1]);
    cells[5] = equipment_cell(&snap.equipment[0]);
    cells[6] = equipment_cell(&snap.equipment[1]);
    Child { hour, cells, named: None }
}

struct Fields {
    link_slot: usize,
    province_state: usize,
    province_name: usize,
    state_owner_country: usize,
    state_custom: usize,
    state_owner: usize,
    build_cost: usize,
    battle_start: usize,
    battle_exact: usize,
    battle_peak_a: usize,
    battle_peak_d: usize,
    end_kind: usize,
    end_hour: usize,
    end_exact: usize,
    end_province: usize,
    end_peak_a: usize,
    end_peak_d: usize,
    end_mp_a: usize,
    end_mp_d: usize,
    end_attackers: usize,
    end_defenders: usize,
    end_unknown: usize,
    end_result_read: usize,
    end_winners: usize,
    end_term_a: usize,
    end_term_d: usize,
    end_res_attackers: usize,
    end_res_defenders: usize,
    end_res_unknown: usize,
    end_eq_a: usize,
    end_eq_d: usize,
    combat_province: usize,
    combat_attackers: usize,
    combat_defenders: usize,
    sides_ap: usize,
    sides_as: usize,
    sides_dp: usize,
    sides_ds: usize,
    prog_mp_a: usize,
    prog_mp_d: usize,
    prog_eq_a: usize,
    prog_eq_d: usize,
    land_manpower: usize,
    division_organisation: usize,
}

impl Fields {
    fn new() -> Self {
        Self {
            link_slot: fold::column(TableId::CountryLinks, "canonical_slot"),
            province_state: fold::column(TableId::Provinces, "state"),
            province_name: fold::column(TableId::ProvinceNames, "name"),
            state_owner_country: fold::column(TableId::States, "owner"),
            state_custom: fold::column(TableId::States, "custom_name"),
            state_owner: fold::column(TableId::States, "owner_name"),
            build_cost: fold::column(TableId::VariantStats, BUILD_COST_FIELD),
            battle_start: fold::column(TableId::LandBattles, "start_hour"),
            battle_exact: fold::column(TableId::LandBattles, "start_exact"),
            battle_peak_a: fold::column(TableId::LandBattles, "peak_attackers"),
            battle_peak_d: fold::column(TableId::LandBattles, "peak_defenders"),
            end_kind: fold::column(TableId::LandBattleEnds, "kind"),
            end_hour: fold::column(TableId::LandBattleEnds, "end_hour"),
            end_exact: fold::column(TableId::LandBattleEnds, "start_exact"),
            end_province: fold::column(TableId::LandBattleEnds, "province"),
            end_peak_a: fold::column(TableId::LandBattleEnds, "peak_attackers"),
            end_peak_d: fold::column(TableId::LandBattleEnds, "peak_defenders"),
            end_mp_a: fold::column(TableId::LandBattleEnds, "attacker_manpower"),
            end_mp_d: fold::column(TableId::LandBattleEnds, "defender_manpower"),
            end_attackers: fold::column(TableId::LandBattleEnds, "attackers"),
            end_defenders: fold::column(TableId::LandBattleEnds, "defenders"),
            end_unknown: fold::column(TableId::LandBattleEnds, "countries_unknown"),
            end_result_read: fold::column(TableId::LandBattleEnds, "result_read"),
            end_winners: fold::column(TableId::LandBattleEnds, "winners"),
            end_term_a: fold::column(TableId::LandBattleEnds, "attacker_terminal"),
            end_term_d: fold::column(TableId::LandBattleEnds, "defender_terminal"),
            end_res_attackers: fold::column(TableId::LandBattleEnds, "result_attackers"),
            end_res_defenders: fold::column(TableId::LandBattleEnds, "result_defenders"),
            end_res_unknown: fold::column(TableId::LandBattleEnds, "result_unknown"),
            end_eq_a: fold::column(TableId::LandBattleEnds, "attacker_terminal_equipment"),
            end_eq_d: fold::column(TableId::LandBattleEnds, "defender_terminal_equipment"),
            combat_province: fold::column(TableId::LandCombats, "province"),
            combat_attackers: fold::column(TableId::LandCombats, "attackers"),
            combat_defenders: fold::column(TableId::LandCombats, "defenders"),
            sides_ap: fold::column(TableId::LandCombatSides, "attacker_primary"),
            sides_as: fold::column(TableId::LandCombatSides, "attacker_secondary"),
            sides_dp: fold::column(TableId::LandCombatSides, "defender_primary"),
            sides_ds: fold::column(TableId::LandCombatSides, "defender_secondary"),
            prog_mp_a: fold::column(TableId::LandCombatProgress, "attacker_manpower_loss"),
            prog_mp_d: fold::column(TableId::LandCombatProgress, "defender_manpower_loss"),
            prog_eq_a: fold::column(TableId::LandCombatProgress, "attacker_equipment_losses"),
            prog_eq_d: fold::column(TableId::LandCombatProgress, "defender_equipment_losses"),
            land_manpower: fold::column(TableId::DivisionLandInputs, "manpower"),
            division_organisation: fold::column(TableId::Divisions, "organisation"),
        }
    }
}

#[derive(Clone, PartialEq)]
struct TrackedDetail {
    key: LandBattleKey,
    born: i32,
    id: u64,
    start_exact: bool,
    end_cell: Cell,
    end_seen: bool,
    province: Option<u32>,
    place: TextValue,
    terrain: Cell,
    result: TextValue,
    attackers: Cell,
    defenders: Cell,
    peak_divisions: [Option<u32>; 2],
    men_missing: Option<String>,
    ic_missing: Option<String>,
    open_run: Option<RunSnapshot>,
    last_live_hour: Option<i32>,
    pending_close: Option<i32>,
    last_loss: Option<LossSnapshot>,
    last_progress: Option<Result<i64, String>>,
    terminal_emitted: bool,
    last_cells: Option<Vec<Cell>>,
    pending_children: Vec<Child>,
    named: Option<NameKey>,
    last_named: Option<NameKey>,
}

impl TrackedDetail {
    fn cells(&self) -> Vec<Cell> {
        let province = match self.province {
            Some(p) => Cell::Int(i64::from(p)),
            None => Cell::Text(TextValue::NotRecorded(label(PLACE_NOT_RECORDED))),
        };
        vec![
            Cell::Key(RowKey::new(self.key.encode())),
            Cell::Empty,
            Cell::Int(i64::from(self.key.start_hour)),
            Cell::Int(i64::from(u8::from(self.start_exact))),
            self.end_cell.clone(),
            Cell::Int(i64::from(u8::from(self.end_seen))),
            province,
            Cell::Text(self.place.clone()),
            self.terrain.clone(),
            Cell::Text(self.result.clone()),
            self.attackers.clone(),
            self.defenders.clone(),
            encode_peak(self.peak_divisions),
            encode_missing_notes(self.men_missing.as_deref(), self.ic_missing.as_deref()),
        ]
    }
}

type TrackedKey = (u64, i32, u8, i32);

fn tracked_key(key: LandBattleKey) -> TrackedKey {
    match key.result_only_hour {
        None => (key.combat, key.start_hour, 0, 0),
        Some(hour) => (key.combat, key.start_hour, 1, hour),
    }
}

const SCALARS: u8 = handover::OWN;
const TRACKED: u8 = handover::OWN + 1;
const LIVE_KEYS: u8 = handover::OWN + 2;
const SEEN_ENDS: u8 = handover::OWN + 3;
const ACTIVE_RESULT_ONLY: u8 = handover::OWN + 4;
const ROSTERS: u8 = handover::OWN + 5;

fn put_i32(w: &mut Writer, value: &i32) {
    w.i64(i64::from(*value));
}

fn i32_of(r: &mut Reader<'_>) -> Result<i32, CodecError> {
    i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)
}

fn put_u32(w: &mut Writer, value: &u32) {
    w.u64(u64::from(*value));
}

fn u32_of(r: &mut Reader<'_>) -> Result<u32, CodecError> {
    u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)
}

fn string_of(r: &mut Reader<'_>) -> Result<String, CodecError> {
    Ok(r.str()?.to_string())
}

fn put_cells(w: &mut Writer, cells: &[Cell]) {
    w.list(cells, |w, cell| cell.encode(w));
}

fn cells_of(r: &mut Reader<'_>) -> Result<Vec<Cell>, CodecError> {
    r.list(Cell::decode)
}

fn put_read<T>(w: &mut Writer, read: &Result<T, String>, put: impl FnOnce(&mut Writer, &T)) {
    match read {
        Ok(value) => {
            w.u8(0);
            put(w, value);
        }
        Err(why) => {
            w.u8(1);
            w.str(why);
        }
    }
}

fn read_of<T>(r: &mut Reader<'_>, take: impl FnOnce(&mut Reader<'_>) -> Result<T, CodecError>) -> Result<Result<T, String>, CodecError> {
    Ok(match r.u8()? {
        0 => Ok(take(r)?),
        1 => Err(string_of(r)?),
        tag => return Err(CodecError::BadTag(tag)),
    })
}

fn put_men(w: &mut Writer, men: &Result<i64, String>) {
    put_read(w, men, |w, value| w.i64(*value));
}

fn men_of(r: &mut Reader<'_>) -> Result<Result<i64, String>, CodecError> {
    read_of(r, |r| r.i64())
}

fn put_equipment(w: &mut Writer, entries: &Result<Vec<EquipmentEntry>, String>) {
    put_read(w, entries, |w, entries| {
        w.list(entries, |w, entry| {
            w.u64(entry.variant);
            w.opt(&entry.name, |w, name| w.str(name));
            w.opt(&entry.name_missing, |w, why| w.str(why));
            w.i64(entry.amount_raw);
            w.opt(&entry.ic_fixed5, |w, ic| w.i64(*ic));
        });
    });
}

fn equipment_of(r: &mut Reader<'_>) -> Result<Result<Vec<EquipmentEntry>, String>, CodecError> {
    read_of(r, |r| {
        r.list(|r| {
            Ok(EquipmentEntry {
                variant: r.u64()?,
                name: r.opt(string_of)?,
                name_missing: r.opt(string_of)?,
                amount_raw: r.i64()?,
                ic_fixed5: r.opt(|r| r.i64())?,
            })
        })
    })
}

fn put_run(w: &mut Writer, run: &RunSnapshot) {
    for side in [0, 1] {
        w.opt(&run.divisions[side], put_u32);
        put_men(w, &run.men[side]);
        w.list(&run.countries[side], put_u32);
        w.bool(run.countries_unknown[side]);
    }
}

fn run_of(r: &mut Reader<'_>) -> Result<RunSnapshot, CodecError> {
    let a = (r.opt(u32_of)?, men_of(r)?, r.list(u32_of)?, r.bool()?);
    let b = (r.opt(u32_of)?, men_of(r)?, r.list(u32_of)?, r.bool()?);
    Ok(RunSnapshot { divisions: [a.0, b.0], men: [a.1, b.1], countries: [a.2, b.2], countries_unknown: [a.3, b.3] })
}

fn put_loss(w: &mut Writer, loss: &LossSnapshot) {
    for side in [0, 1] {
        put_men(w, &loss.manpower[side]);
        put_men(w, &loss.ic_fixed5[side]);
        put_equipment(w, &loss.equipment[side]);
    }
}

fn loss_of(r: &mut Reader<'_>) -> Result<LossSnapshot, CodecError> {
    let a = (men_of(r)?, men_of(r)?, equipment_of(r)?);
    let b = (men_of(r)?, men_of(r)?, equipment_of(r)?);
    Ok(LossSnapshot { manpower: [a.0, b.0], ic_fixed5: [a.1, b.1], equipment: [a.2, b.2] })
}

fn put_detail(detail: &TrackedDetail, w: &mut Writer) {
    w.u64(detail.key.combat);
    put_i32(w, &detail.key.start_hour);
    w.opt(&detail.key.result_only_hour, put_i32);
    put_i32(w, &detail.born);
    w.u64(detail.id);
    w.bool(detail.start_exact);
    detail.end_cell.encode(w);
    w.bool(detail.end_seen);
    w.opt(&detail.province, put_u32);
    detail.place.encode(w);
    detail.terrain.encode(w);
    detail.result.encode(w);
    detail.attackers.encode(w);
    detail.defenders.encode(w);
    w.opt(&detail.peak_divisions[0], put_u32);
    w.opt(&detail.peak_divisions[1], put_u32);
    w.opt(&detail.men_missing, |w, why| w.str(why));
    w.opt(&detail.ic_missing, |w, why| w.str(why));
    w.opt(&detail.open_run, put_run);
    w.opt(&detail.last_live_hour, put_i32);
    w.opt(&detail.pending_close, put_i32);
    w.opt(&detail.last_loss, put_loss);
    w.opt(&detail.last_progress, put_men);
    w.bool(detail.terminal_emitted);
    w.opt(&detail.last_cells, |w, cells| put_cells(w, cells));
    w.list(&detail.pending_children, |w, child| {
        put_i32(w, &child.hour);
        put_cells(w, &child.cells);
    });
    w.opt(&detail.named, |w, key| key.put(w));
    w.opt(&detail.last_named, |w, key| key.put(w));
}

fn detail_of(r: &mut Reader<'_>) -> Result<TrackedDetail, CodecError> {
    let key = LandBattleKey { combat: r.u64()?, start_hour: i32_of(r)?, result_only_hour: r.opt(i32_of)? };
    Ok(TrackedDetail {
        key,
        born: i32_of(r)?,
        id: r.u64()?,
        start_exact: r.bool()?,
        end_cell: Cell::decode(r)?,
        end_seen: r.bool()?,
        province: r.opt(u32_of)?,
        place: TextValue::decode(r)?,
        terrain: Cell::decode(r)?,
        result: TextValue::decode(r)?,
        attackers: Cell::decode(r)?,
        defenders: Cell::decode(r)?,
        peak_divisions: [r.opt(u32_of)?, r.opt(u32_of)?],
        men_missing: r.opt(string_of)?,
        ic_missing: r.opt(string_of)?,
        open_run: r.opt(run_of)?,
        last_live_hour: r.opt(i32_of)?,
        pending_close: r.opt(i32_of)?,
        last_loss: r.opt(loss_of)?,
        last_progress: r.opt(men_of)?,
        terminal_emitted: r.bool()?,
        last_cells: r.opt(cells_of)?,
        pending_children: r.list(|r| Ok(Child { hour: i32_of(r)?, cells: cells_of(r)?, named: None }))?,
        named: r.opt(NameKey::take)?,
        last_named: r.opt(NameKey::take)?,
    })
}

fn put_unit(_: &(), _: &mut Writer) {}

fn unit_of(_: &mut Reader<'_>) -> Result<(), CodecError> {
    Ok(())
}

struct LandBattleDetailsFold {
    out: LogOut,
    holders: Holders,
    identities: Arc<Identities>,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    designs: Designs,
    fields: Fields,
    next_id: u64,
    tracked: Kept<TrackedKey, TrackedDetail>,
    live_keys: Kept<(u64, i32), ()>,
    seen_ends: Kept<(u64, i32), ()>,
    active_result_only: Kept<(u64, i32), ()>,
    rosters: Rosters,
    edge_columns: combat_edges::Columns,
    last_lit_hour: Option<i32>,
    told: handover::Scalars,
    keyed: Keyed,
}

impl LandBattleDetailsFold {
    fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&BATTLE_DETAILS),
            holders: Holders::default(),
            identities: Arc::clone(&facts.identities),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            designs: Designs::new(Arc::clone(&facts.names), Arc::clone(&facts.definitions), FIRST_DESIGN),
            fields: Fields::new(),
            next_id: 0,
            tracked: Kept::new(),
            live_keys: Kept::new(),
            seen_ends: Kept::new(),
            active_result_only: Kept::new(),
            rosters: Rosters::default(),
            edge_columns: combat_edges::Columns::new(),
            last_lit_hour: None,
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.u64(self.next_id);
            w.opt(&self.last_lit_hour, put_i32);
        })
    }

    fn settle_kept(&mut self) {
        self.tracked.settle();
        self.live_keys.settle();
        self.seen_ends.settle();
        self.active_result_only.settle();
        self.rosters.settle();
    }

    fn reset(&mut self) {
        self.holders.gap();
        self.designs.forget();
        self.next_id = 0;
        self.tracked.clear();
        self.live_keys.clear();
        self.seen_ends.clear();
        self.active_result_only.clear();
        self.rosters.clear();
        self.last_lit_hour = None;
    }

    fn publish(&mut self, key: LandBattleKey, close: bool) {
        let tracked = tracked_key(key);
        let Some(state) = self.tracked.get(&tracked) else { return };
        let cells = state.cells();
        let unchanged = state.last_cells.as_ref() == Some(&cells) && state.last_named == state.named && state.pending_children.is_empty();
        if unchanged {
            if close {
                let (born, id) = (state.born, state.id);
                if state.last_cells.is_some() {
                    self.out.close(born, id);
                }
                self.tracked.remove(&tracked);
            }
            return;
        }
        let Some(state) = self.tracked.get_mut(&tracked) else { return };
        let children = std::mem::take(&mut state.pending_children);
        let is_new = state.last_cells.is_none();
        state.last_cells = Some(cells.clone());
        state.last_named.clone_from(&state.named);
        let (born, id) = (state.born, state.id);
        let closed = close || key.result_only_hour.is_some();
        if is_new {
            let index = vec![(COL_COMBAT as u8, key.combat)];
            let birth = Birth { id, index, cells, children };
            if closed {
                self.out.born_closed(birth);
            } else {
                self.out.born(birth);
            }
        } else {
            self.out.amend(Amendment { index: Vec::new(), born, id, cells, children });
            if closed {
                self.out.close(born, id);
            }
        }
        if closed {
            self.tracked.remove(&tracked);
        }
    }
}

impl Stream for LandBattleDetailsFold {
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
        self.holders.update(&at.input(0), &at.input(1), at.hour, &self.identities);
        let holders_changed = self.holders.whole() || !self.holders.changed().is_empty();
        let _ = self.designs.changes(at, holders_changed);

        let links = at.input(LINKS_AT);
        let provinces = at.input(PROVINCES_AT);
        let province_names = at.input(PROVINCE_NAMES_AT);
        let states = at.input(STATES_AT);
        let stats = at.input(VARIANT_STATS_AT);
        let battles = at.input(BATTLES_AT);
        let ends = at.input(ENDS_AT);
        let combats = at.input(COMBATS_AT);
        let sides = at.input(SIDES_AT);
        let progress = at.input(PROGRESS_AT);
        let land_inputs = at.input(LAND_INPUTS_AT);
        let divisions = at.input(DIVISIONS_AT);
        let edges = at.input(EDGES_AT);

        if !battles.complete() || !ends.complete() {
            self.rosters.clear();
            let prev = self.last_lit_hour.take();
            let open: Vec<TrackedKey> = self.tracked.iter().filter(|(_, state)| state.open_run.is_some()).map(|(&key, _)| key).collect();
            for key in open {
                if let Some(state) = self.tracked.get_mut(&key)
                    && state.open_run.take().is_some()
                    && let Some(last) = state.last_live_hour.or(prev)
                {
                    state.pending_close = Some(last);
                }
            }
            let why = if !battles.complete() {
                battles.refusal()
            } else {
                ends.refusal()
            };
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        self.out.lit();

        let prev_lit = self.last_lit_hour;
        let mut current_live: BTreeMap<(u64, i32), u32> = BTreeMap::new();
        for (row, key) in battles.rows() {
            let combat = key as u64;
            let start = battles.number(self.fields.battle_start, row).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
            current_live.insert((combat, start), row);
        }
        let owners = Owners { divisions: &divisions, links: &links, link: self.fields.link_slot };
        self.rosters.read(at.hour, &edges, &owners, &self.edge_columns);
        for &(combat, _) in current_live.keys() {
            self.rosters.drop(combat);
        }

        let mut new_ends: BTreeMap<(u64, bool, i32), u32> = BTreeMap::new();
        let mut current_result_only: HashSet<(u64, i32)> = HashSet::new();
        for (row, key) in ends.rows() {
            let (combat, result_only, start) = decode_end_key(key);
            if result_only {
                current_result_only.insert((combat, start));
                if !self.active_result_only.contains_key(&(combat, start)) {
                    new_ends.insert((combat, true, start), row);
                }
            } else if !self.seen_ends.contains_key(&(combat, start)) {
                new_ends.insert((combat, false, start), row);
            }
        }
        self.active_result_only.retain(|key, _| current_result_only.contains(key));
        for key in current_result_only {
            if !self.active_result_only.contains_key(&key) {
                self.active_result_only.insert(key, ());
            }
        }

        let ended_live_this_hour: HashSet<(u64, i32)> = new_ends
            .keys()
            .filter(|&&(_, result_only, _)| !result_only)
            .map(|&(combat, _, start)| (combat, start))
            .collect();

        let mut touched: BTreeSet<LandBattleKey> = BTreeSet::new();
        let mut to_close: HashSet<LandBattleKey> = HashSet::new();

        for (&(combat, start), &row) in &current_live {
            if ended_live_this_hour.contains(&(combat, start)) || self.seen_ends.contains_key(&(combat, start)) {
                continue;
            }
            let key = LandBattleKey { combat, start_hour: start, result_only_hour: None };
            let start_exact = battles.number(self.fields.battle_exact, row) == Some(1);
            let peak_a = battles.number(self.fields.battle_peak_a, row).and_then(|v| u32::try_from(v).ok());
            let peak_d = battles.number(self.fields.battle_peak_d, row).and_then(|v| u32::try_from(v).ok());
            let combat_row = combats.complete().then(|| combats.find(u128::from(combat))).flatten();
            let province = combat_row.and_then(|r| combats.number(self.fields.combat_province, r)).and_then(|v| u32::try_from(v).ok()).filter(|&p| p != 0);
            let tkey = tracked_key(key);
            let existing = self.tracked.get(&tkey);
            let created = existing.is_none();
            let need_place = created || (existing.is_some_and(|s| s.province.is_none()) && province.is_some());
            let (place, terrain, named) = if need_place {
                let place_tables = PlaceTables {
                    holding: self.holders.holding(),
                    links: &links,
                    link_col: self.fields.link_slot,
                    provinces: &provinces,
                    province_state_col: self.fields.province_state,
                    province_names: &province_names,
                    province_name_col: self.fields.province_name,
                    states: &states,
                    state_owner_country_col: self.fields.state_owner_country,
                    state_custom_col: self.fields.state_custom,
                    state_owner_col: self.fields.state_owner,
                };
                let query = place_query(province, &place_tables);
                let place = place_name(query.as_ref(), &self.names, &self.definitions);
                let terrain = resolve_terrain_cell(province, &self.names, &self.definitions);
                let named = detail_key(query.as_ref(), province);
                (Some(place), Some(terrain), Some(named))
            } else {
                (None, None, None)
            };

            let map_country = |id: u32| -> Option<u32> {
                if !links.complete() {
                    return None;
                }
                let link_row = links.find(u128::from(id))?;
                links.number(self.fields.link_slot, link_row).and_then(|v| u32::try_from(v).ok())
            };
            let (att_slots, att_unk, def_slots, def_unk) = if sides.complete()
                && let Some(sr) = sides.find(u128::from(combat))
            {
                let ap = sides.u32s(self.fields.sides_ap, sr).and_then(Result::ok).unwrap_or_default();
                let a_sec = sides.u32s(self.fields.sides_as, sr).and_then(Result::ok).unwrap_or_default();
                let dp = sides.u32s(self.fields.sides_dp, sr).and_then(Result::ok).unwrap_or_default();
                let d_sec = sides.u32s(self.fields.sides_ds, sr).and_then(Result::ok).unwrap_or_default();
                let (a, au) = dedup_slots(ap.into_iter().chain(a_sec), map_country);
                let (d, du) = dedup_slots(dp.into_iter().chain(d_sec), map_country);
                (a, au, d, du)
            } else {
                (Vec::new(), true, Vec::new(), true)
            };

            let state = self.tracked.get_or_insert_with(tkey, || {
                let id = self.next_id;
                self.next_id += 1;
                TrackedDetail {
                    key,
                    born: at.hour,
                    id,
                    start_exact,
                    end_cell: Cell::Empty,
                    end_seen: false,
                    province,
                    place: place.clone().expect("place computed on create"),
                    terrain: terrain.clone().expect("terrain computed on create"),
                    result: template::known(ONGOING),
                    attackers: slots_cell(&att_slots, att_unk),
                    defenders: slots_cell(&def_slots, def_unk),
                    peak_divisions: [peak_a, peak_d],
                    men_missing: None,
                    ic_missing: None,
                    open_run: None,
                    last_live_hour: None,
                    pending_close: None,
                    last_loss: None,
                    last_progress: None,
                    terminal_emitted: false,
                    last_cells: None,
                    pending_children: Vec::new(),
                    named: None,
                    last_named: None,
                }
            });

            if let Some(close_at) = state.pending_close.take() {
                state.pending_children.push(run_close_child(at.hour, close_at));
            }
            if state.province.is_none() && province.is_some() {
                state.province = province;
                state.place = place.expect("place computed when province appears");
                state.terrain = terrain.expect("terrain computed when province appears");
                let named = named.expect("named computed when province appears");
                state.named = Some(named.clone());
                self.keyed.set(&RowKey::new(state.id.to_string()), named);
            } else if created {
                let named = named.expect("named computed on create");
                state.named = Some(named.clone());
                self.keyed.set(&RowKey::new(state.id.to_string()), named);
            }
            if peak_a.is_some() {
                state.peak_divisions[0] = peak_a;
            }
            if peak_d.is_some() {
                state.peak_divisions[1] = peak_d;
            }
            if !att_slots.is_empty() || !read_side(&state.attackers) {
                state.attackers = slots_cell(&att_slots, att_unk);
            }
            if !def_slots.is_empty() || !read_side(&state.defenders) {
                state.defenders = slots_cell(&def_slots, def_unk);
            }
            if !land_inputs.complete() {
                state.men_missing = Some(format!("{MEN_UNREAD}: {}", land_inputs.refusal()));
            }
            if !stats.complete() {
                state.ic_missing = Some(String::from("IC lost not recorded"));
            }

            if let Some(cr) = combat_row {
                let members = [self.fields.combat_attackers, self.fields.combat_defenders].map(|column| combats.u64s(column, cr).and_then(Result::ok));
                let members = [members[0].as_deref(), members[1].as_deref()];
                let progress = battle_progress(members, &divisions, self.fields.division_organisation);
                if state.last_progress.as_ref() != Some(&progress) {
                    state.pending_children.push(progress_child(at.hour, &progress));
                    state.last_progress = Some(progress);
                }
                let att_divs = distinct_handles(members[0]);
                let def_divs = distinct_handles(members[1]);
                let snap = RunSnapshot {
                    divisions: [
                        att_divs.as_ref().and_then(|v| u32::try_from(v.len()).ok()),
                        def_divs.as_ref().and_then(|v| u32::try_from(v.len()).ok()),
                    ],
                    men: [
                        side_men(att_divs.as_deref(), &land_inputs, self.fields.land_manpower),
                        side_men(def_divs.as_deref(), &land_inputs, self.fields.land_manpower),
                    ],
                    countries: [att_slots, def_slots],
                    countries_unknown: [att_unk, def_unk],
                };
                let continuous = state.last_live_hour.is_some_and(|last| last.checked_add(1) == Some(at.hour));
                if !continuous
                    && state.open_run.is_some()
                    && let Some(last) = state.last_live_hour
                {
                    state.pending_children.push(run_close_child(at.hour, last));
                    state.open_run = None;
                }
                if state.open_run.as_ref() != Some(&snap) {
                    state.pending_children.push(run_child(at.hour, &snap));
                    state.open_run = Some(snap);
                }
                state.last_live_hour = Some(at.hour);
            } else if state.open_run.take().is_some()
                && let Some(last) = state.last_live_hour.or(prev_lit)
            {
                state.pending_children.push(run_close_child(at.hour, last));
            }

            if progress.complete()
                && let Some(pr) = progress.find(u128::from(combat))
            {
                let mp_a = progress.number(self.fields.prog_mp_a, pr).ok_or_else(|| CASUALTIES_NOT_RECORDED.to_owned());
                let mp_d = progress.number(self.fields.prog_mp_d, pr).ok_or_else(|| CASUALTIES_NOT_RECORDED.to_owned());
                let raw_a = progress.opaque::<Vec<LandEquipmentLoss>>(self.fields.prog_eq_a, pr).and_then(Result::ok);
                let raw_d = progress.opaque::<Vec<LandEquipmentLoss>>(self.fields.prog_eq_d, pr).and_then(Result::ok);
                let (ic_a, eq_a) = resolve_pool(raw_a.as_deref(), &stats, self.fields.build_cost, &mut self.designs, at, &self.holders);
                let (ic_d, eq_d) = resolve_pool(raw_d.as_deref(), &stats, self.fields.build_cost, &mut self.designs, at, &self.holders);
                let loss = LossSnapshot {
                    manpower: [mp_a, mp_d],
                    ic_fixed5: [ic_a, ic_d],
                    equipment: [eq_a, eq_d],
                };
                if state.last_loss.as_ref() != Some(&loss) {
                    state.pending_children.push(loss_child(at.hour, false, &loss));
                    state.last_loss = Some(loss);
                }
            }

            touched.insert(key);
        }

        let ended_by_result: HashSet<u64> = new_ends.keys().filter(|&&(_, result_only, _)| result_only).map(|&(combat, _, _)| combat).collect();
        for ((combat, result_only, start), row) in new_ends {
            if !result_only && !self.seen_ends.contains_key(&(combat, start)) {
                self.seen_ends.insert((combat, start), ());
            }
            let roster = if result_only {
                self.rosters.ended(combat, at.hour)
            } else {
                if !ended_by_result.contains(&combat) {
                    self.rosters.drop(combat);
                }
                None
            };
            let key = LandBattleKey {
                combat,
                start_hour: start,
                result_only_hour: result_only.then_some(at.hour),
            };
            let kind = ends.number(self.fields.end_kind, row).and_then(|v| u8::try_from(v).ok());
            let end_hour = ends.number(self.fields.end_hour, row).and_then(|v| i32::try_from(v).ok());
            let start_exact = ends.number(self.fields.end_exact, row) == Some(1);
            let province = ends.number(self.fields.end_province, row).and_then(|v| u32::try_from(v).ok()).filter(|&p| p != 0);
            let place_tables = PlaceTables {
                holding: self.holders.holding(),
                links: &links,
                link_col: self.fields.link_slot,
                provinces: &provinces,
                province_state_col: self.fields.province_state,
                province_names: &province_names,
                province_name_col: self.fields.province_name,
                states: &states,
                state_owner_country_col: self.fields.state_owner_country,
                state_custom_col: self.fields.state_custom,
                state_owner_col: self.fields.state_owner,
            };
            let query = place_query(province, &place_tables);
            let place = place_name(query.as_ref(), &self.names, &self.definitions);
            let terrain = resolve_terrain_cell(province, &self.names, &self.definitions);
            let named = detail_key(query.as_ref(), province);
            let created = !self.tracked.contains_key(&tracked_key(key));

            let end_cell = match (kind, end_hour) {
                (None, _) => Cell::Text(TextValue::NotRecorded(reason(ENDING_KIND_MISSING))),
                (Some(_), None) => Cell::Text(TextValue::NotRecorded(reason(END_HOUR_MISSING))),
                (Some(LandBattleEndRow::UNKNOWN), _) => Cell::Text(TextValue::NotRecorded(label(ENDING_NOT_RECORDED))),
                (Some(_), Some(hour)) => Cell::Int(i64::from(hour)),
            };
            let resulted = ends.number(self.fields.end_result_read, row) == Some(1) || result_only;
            let winners = ends.number(self.fields.end_winners, row);
            let result_text = match (resulted, winners) {
                (true, Some(1)) => template::known(ATTACKER_WON),
                (true, Some(2)) => template::known(DEFENDER_WON),
                _ => TextValue::NotRecorded(reason(RESULT_NOT_RECORDED)),
            };

            let base_unk = ends.number(self.fields.end_unknown, row).unwrap_or(0) as u8;
            let (mut att_slots, mut att_unk) = dedup_slots(ends.u32s(self.fields.end_attackers, row).and_then(Result::ok).unwrap_or_default(), Some);
            att_unk |= base_unk & 1 != 0;
            let (mut def_slots, mut def_unk) = dedup_slots(ends.u32s(self.fields.end_defenders, row).and_then(Result::ok).unwrap_or_default(), Some);
            def_unk |= base_unk & 2 != 0;
            if resulted {
                let res_unk = ends.number(self.fields.end_res_unknown, row).unwrap_or(0) as u8;
                let (ra, rau) = dedup_slots(ends.u32s(self.fields.end_res_attackers, row).and_then(Result::ok).unwrap_or_default(), Some);
                let (rd, rdu) = dedup_slots(ends.u32s(self.fields.end_res_defenders, row).and_then(Result::ok).unwrap_or_default(), Some);
                if !ra.is_empty() || att_slots.is_empty() {
                    att_slots = ra;
                }
                att_unk = rau || res_unk & LandBattleEndRow::ATTACKERS_UNKNOWN != 0;
                if !rd.is_empty() || def_slots.is_empty() {
                    def_slots = rd;
                }
                def_unk = rdu || res_unk & LandBattleEndRow::DEFENDERS_UNKNOWN != 0;
            }
            let mut peak_a = ends.number(self.fields.end_peak_a, row).and_then(|v| u32::try_from(v).ok());
            let mut peak_d = ends.number(self.fields.end_peak_d, row).and_then(|v| u32::try_from(v).ok());
            if let Some(roster) = &roster {
                let sides = [(&mut att_slots, &mut att_unk, &mut peak_a), (&mut def_slots, &mut def_unk, &mut peak_d)];
                for (side, (slots, unknown, peak)) in sides.into_iter().enumerate() {
                    let seen = roster.side(side);
                    if !seen.countries.is_empty() {
                        for &country in seen.countries {
                            if !slots.contains(&country) {
                                slots.push(country);
                            }
                        }
                        *unknown = seen.unknown;
                    }
                    if let (None, Count::MostAtOnce(n)) = (*peak, seen.divisions) {
                        *peak = Some(n);
                    }
                }
            }

            let state = self.tracked.get_or_insert_with(tracked_key(key), || {
                let id = self.next_id;
                self.next_id += 1;
                TrackedDetail {
                    key,
                    born: at.hour,
                    id,
                    start_exact,
                    end_cell: end_cell.clone(),
                    end_seen: true,
                    province,
                    place: place.clone(),
                    terrain: terrain.clone(),
                    result: result_text.clone(),
                    attackers: slots_cell(&att_slots, att_unk),
                    defenders: slots_cell(&def_slots, def_unk),
                    peak_divisions: [peak_a, peak_d],
                    men_missing: result_only.then(|| RESULT_ONLY_MEN.to_owned()),
                    ic_missing: None,
                    open_run: None,
                    last_live_hour: None,
                    pending_close: None,
                    last_loss: None,
                    last_progress: None,
                    terminal_emitted: false,
                    last_cells: None,
                    pending_children: Vec::new(),
                    named: None,
                    last_named: None,
                }
            });

            if let Some(close_at) = state.pending_close.take() {
                state.pending_children.push(run_close_child(at.hour, close_at));
            }
            if state.open_run.take().is_some()
                && let Some(last) = state.last_live_hour.or(prev_lit)
            {
                state.pending_children.push(run_close_child(at.hour, last));
            }
            state.end_seen = true;
            state.end_cell = end_cell;
            state.result = result_text;
            if !att_slots.is_empty() || !read_side(&state.attackers) {
                state.attackers = slots_cell(&att_slots, att_unk);
            }
            if !def_slots.is_empty() || !read_side(&state.defenders) {
                state.defenders = slots_cell(&def_slots, def_unk);
            }
            if province.is_some() || created {
                state.named = Some(named.clone());
                self.keyed.set(&RowKey::new(state.id.to_string()), named);
            }
            if province.is_some() {
                state.province = province;
                state.place = place;
                state.terrain = terrain;
            }
            if peak_a.is_some() {
                state.peak_divisions[0] = peak_a;
            }
            if peak_d.is_some() {
                state.peak_divisions[1] = peak_d;
            }
            if result_only && state.men_missing.is_none() {
                state.men_missing = Some(RESULT_ONLY_MEN.to_owned());
            }

            let term_a = ends.number(self.fields.end_term_a, row);
            let term_d = ends.number(self.fields.end_term_d, row);
            let raw_eq_a = ends.opaque::<Vec<LandEquipmentLoss>>(self.fields.end_eq_a, row).and_then(Result::ok);
            let raw_eq_d = ends.opaque::<Vec<LandEquipmentLoss>>(self.fields.end_eq_d, row).and_then(Result::ok);
            let has_terminal = resulted && (term_a.is_some() || term_d.is_some() || raw_eq_a.is_some() || raw_eq_d.is_some());
            if has_terminal && !state.terminal_emitted {
                let (ic_a, eq_a) = resolve_pool(raw_eq_a.as_deref(), &stats, self.fields.build_cost, &mut self.designs, at, &self.holders);
                let (ic_d, eq_d) = resolve_pool(raw_eq_d.as_deref(), &stats, self.fields.build_cost, &mut self.designs, at, &self.holders);
                let term = LossSnapshot {
                    manpower: [
                        term_a.ok_or_else(|| CASUALTIES_NOT_RECORDED.to_owned()),
                        term_d.ok_or_else(|| CASUALTIES_NOT_RECORDED.to_owned()),
                    ],
                    ic_fixed5: [ic_a, ic_d],
                    equipment: [eq_a, eq_d],
                };
                state.pending_children.push(loss_child(at.hour, true, &term));
                state.terminal_emitted = true;
            } else if !has_terminal && state.last_loss.is_none() {
                let mp_a = ends.number(self.fields.end_mp_a, row).ok_or_else(|| CASUALTIES_NOT_RECORDED.to_owned());
                let mp_d = ends.number(self.fields.end_mp_d, row).ok_or_else(|| CASUALTIES_NOT_RECORDED.to_owned());
                if mp_a.is_ok() || mp_d.is_ok() {
                    let fallback = LossSnapshot {
                        manpower: [mp_a, mp_d],
                        ic_fixed5: [Err(IC_UNRECORDED.to_owned()), Err(IC_UNRECORDED.to_owned())],
                        equipment: [Err(NO_EQUIPMENT_READ.to_owned()), Err(NO_EQUIPMENT_READ.to_owned())],
                    };
                    state.pending_children.push(loss_child(at.hour, false, &fallback));
                    state.last_loss = Some(fallback);
                }
            }

            touched.insert(key);
            to_close.insert(key);
        }

        let prev_live: Vec<(u64, i32)> = self.live_keys.keys().copied().collect();
        self.live_keys.retain(|key, _| current_live.contains_key(key));
        for &key in current_live.keys() {
            if !self.live_keys.contains_key(&key) {
                self.live_keys.insert(key, ());
            }
        }
        for gone in prev_live {
            if !self.live_keys.contains_key(&gone) && !ended_live_this_hour.contains(&gone) {
                let gone_key = LandBattleKey { combat: gone.0, start_hour: gone.1, result_only_hour: None };
                if let Some(state) = self.tracked.get_mut(&tracked_key(gone_key)) {
                    if let Some(close_at) = state.pending_close.take() {
                        state.pending_children.push(run_close_child(at.hour, close_at));
                    }
                    if state.open_run.take().is_some()
                        && let Some(last) = state.last_live_hour.or(prev_lit)
                    {
                        state.pending_children.push(run_close_child(at.hour, last));
                    }
                    if !state.end_seen {
                        state.end_seen = true;
                        state.end_cell = Cell::Text(TextValue::NotRecorded(reason(END_HOUR_MISSING)));
                        state.result = TextValue::NotRecorded(reason(ENDED_WITHOUT_RESULT));
                    }
                    touched.insert(gone_key);
                }
            }
        }

        for key in touched {
            let close = to_close.contains(&key);
            self.publish(key, close);
        }
        self.last_lit_hour = Some(at.hour);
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
        self.out.seed(out)
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.out.export(handover::LOG, out)
            && self.tracked.export(TRACKED, out, put_detail)
            && self.live_keys.export(LIVE_KEYS, out, put_unit)
            && self.seen_ends.export(SEEN_ENDS, out, put_unit)
            && self.active_result_only.export(ACTIVE_RESULT_ONLY, out, put_unit)
            && self.rosters.export(ROSTERS, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, TRACKED, LIVE_KEYS, SEEN_ENDS, ACTIVE_RESULT_ONLY, ROSTERS])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the land battle details' loose fields are not one record".to_owned());
        };
        let (next_id, last_lit_hour) = handover::read("land battle details' fields", bytes, |r| Ok((r.u64()?, r.opt(i32_of)?)))?;
        self.next_id = next_id;
        self.last_lit_hour = last_lit_hour;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.tracked.import(TRACKED, records, detail_of)?;
        self.live_keys.import(LIVE_KEYS, records, unit_of)?;
        self.seen_ends.import(SEEN_ENDS, records, unit_of)?;
        self.active_result_only.import(ACTIVE_RESULT_ONLY, records, unit_of)?;
        self.rosters.import(ROSTERS, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let tracked = self.tracked.changed(TRACKED, out, put_detail);
        let live_keys = self.live_keys.changed(LIVE_KEYS, out, put_unit);
        let seen_ends = self.seen_ends.changed(SEEN_ENDS, out, put_unit);
        let active_result_only = self.active_result_only.changed(ACTIVE_RESULT_ONLY, out, put_unit);
        let rosters = self.rosters.changed(ROSTERS, out);
        scalars && log && tracked && live_keys && seen_ends && active_result_only && rosters
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }
}

fn split_text(cell: &Cell) -> (Option<String>, Option<String>) {
    match cell {
        Cell::Text(TextValue::Known(t)) => (Some(t.as_str().to_owned()), None),
        Cell::Text(TextValue::Partial { text, reason, .. }) => (Some(text.as_str().to_owned()), Some(reason.as_str().to_owned())),
        Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why) | TextValue::Pending(why)) => (None, Some(why.as_str().to_owned())),
        _ => (None, None),
    }
}

fn parse_result(cell: &Cell) -> (BattleResult, Option<String>) {
    match cell {
        Cell::Text(TextValue::Known(t)) => match t.as_str() {
            ONGOING => (BattleResult::Ongoing, None),
            ATTACKER_WON => (BattleResult::AttackerWon, None),
            DEFENDER_WON => (BattleResult::DefenderWon, None),
            other => (BattleResult::Unknown, Some(other.to_owned())),
        },
        Cell::Text(TextValue::NotRecorded(why) | TextValue::Partial { reason: why, .. }) => (BattleResult::Unknown, Some(why.as_str().to_owned())),
        _ => (BattleResult::Unknown, Some(RESULT_NOT_RECORDED.to_owned())),
    }
}

fn collect_matching<F>(read: &mut F, key: LandBattleKey, as_of_hour: i32) -> Result<(Vec<Occurrence>, Vec<HourSpan>), String>
where
    F: FnMut(i32, Ask) -> Result<Page, String>,
{
    let filter = Some(Filter::one(COL_COMBAT as u8, key.combat));
    let mut offset = 0u64;
    let mut matched = Vec::new();
    let mut gaps = Vec::new();
    let wanted = key.encode();
    loop {
        let page = read(as_of_hour, Ask { offset, limit: 256, filter: filter.clone(), sift: Default::default() })?;
        if offset == 0 {
            gaps = page.gaps.iter().filter_map(|g| HourSpan::new(g.first, g.last)).collect();
        }
        let got = page.rows.len() as u64;
        for row in page.rows {
            if row.occurrence.cells.get(COL_KEY).and_then(Cell::key).is_some_and(|k| k.as_str() == wanted) {
                matched.push(row.occurrence);
            }
        }
        offset = offset.saturating_add(got);
        if got == 0 || offset >= page.total {
            break;
        }
    }
    matched.sort_by_key(|occ| (occ.born, occ.id));
    Ok((matched, gaps))
}

pub fn decode_course(occurrences: &[Occurrence], key: LandBattleKey, as_of_hour: i32, dark_runs: &[HourSpan]) -> Option<LandBattleCourse> {
    let last = occurrences.last()?;
    let cells = &last.cells;
    let start_hour = match cells.get(COL_START) {
        Some(Cell::Int(h)) => i32::try_from(*h).unwrap_or(key.start_hour),
        _ => key.start_hour,
    };
    let start_exact = occurrences.first().is_some_and(|first| matches!(first.cells.get(COL_START_EXACT), Some(Cell::Int(1))));
    let (end_hour, end_missing) = match cells.get(COL_END) {
        Some(Cell::Int(h)) => (i32::try_from(*h).ok(), None),
        Some(Cell::Text(TextValue::NotRecorded(why))) => (None, Some(why.as_str().to_owned())),
        _ => (None, None),
    };
    let end_seen = matches!(cells.get(COL_END_SEEN), Some(Cell::Int(1)));
    let province = occurrences
        .iter()
        .rev()
        .find_map(|occ| match occ.cells.get(COL_PROVINCE) {
            Some(Cell::Int(p)) => u32::try_from(*p).ok().filter(|&p| p != 0),
            _ => None,
        });
    let (place, place_missing) = split_text(cells.get(COL_PLACE).unwrap_or(&Cell::Empty));
    let (terrain, terrain_missing) = split_text(cells.get(COL_TERRAIN).unwrap_or(&Cell::Empty));
    let (result, result_missing) = parse_result(cells.get(COL_RESULT).unwrap_or(&Cell::Empty));
    let (att_slots, att_unk) = parse_slots_cell(cells.get(COL_ATTACKERS).unwrap_or(&Cell::Empty));
    let (def_slots, def_unk) = parse_slots_cell(cells.get(COL_DEFENDERS).unwrap_or(&Cell::Empty));
    let peak_divisions = decode_peak(cells.get(COL_PEAK_DIVISIONS).unwrap_or(&Cell::Empty));
    let (men_missing, ic_missing) = decode_missing_notes(cells.get(COL_MISSING_NOTES).unwrap_or(&Cell::Empty));

    let mut runs: Vec<CourseRun> = Vec::new();
    let mut reads: Vec<LossRead> = Vec::new();
    let mut progress: Vec<ProgressRead> = Vec::new();
    for occ in occurrences {
        let mut active: Option<(i32, RunSnapshot)> = None;
        for child in &occ.children {
            if child.hour > as_of_hour {
                continue;
            }
            let Some(tag) = child.cells.first().and_then(Cell::key).map(|k| k.as_str()) else {
                continue;
            };
            match tag {
                CHILD_RUN => {
                    if let Some((first, prev)) = active.take() {
                        let last_hour = child.hour.saturating_sub(1);
                        if first <= last_hour {
                            runs.push(CourseRun {
                                first_hour: first,
                                last_hour,
                                divisions: prev.divisions,
                                men: prev.men,
                                countries: prev.countries,
                                countries_unknown: prev.countries_unknown,
                            });
                        }
                    }
                    let div_a = match child.cells.get(1) {
                        Some(Cell::Int(n)) => u32::try_from(*n).ok(),
                        _ => None,
                    };
                    let div_d = match child.cells.get(2) {
                        Some(Cell::Int(n)) => u32::try_from(*n).ok(),
                        _ => None,
                    };
                    let men_a = decode_int_or_reason(child.cells.get(3).unwrap_or(&Cell::Empty), MEN_PARTIAL_REASON);
                    let men_d = decode_int_or_reason(child.cells.get(4).unwrap_or(&Cell::Empty), MEN_PARTIAL_REASON);
                    let (ca, cau) = parse_slots_cell(child.cells.get(5).unwrap_or(&Cell::Empty));
                    let (cd, cdu) = parse_slots_cell(child.cells.get(6).unwrap_or(&Cell::Empty));
                    active = Some((
                        child.hour,
                        RunSnapshot {
                            divisions: [div_a, div_d],
                            men: [men_a, men_d],
                            countries: [ca, cd],
                            countries_unknown: [cau, cdu],
                        },
                    ));
                }
                CHILD_RUN_CLOSE => {
                    let close_at = match child.cells.get(1) {
                        Some(Cell::Int(h)) => i32::try_from(*h).unwrap_or(child.hour),
                        _ => child.hour,
                    };
                    if let Some((first, prev)) = active.take()
                        && first <= close_at
                    {
                        runs.push(CourseRun {
                            first_hour: first,
                            last_hour: close_at.min(as_of_hour),
                            divisions: prev.divisions,
                            men: prev.men,
                            countries: prev.countries,
                            countries_unknown: prev.countries_unknown,
                        });
                    }
                }
                CHILD_PROGRESS => progress.push(ProgressRead {
                    hour: child.hour,
                    attacker: decode_int_or_reason(child.cells.get(1).unwrap_or(&Cell::Empty), PROGRESS_NOT_RECORDED),
                }),
                CHILD_LOSS | CHILD_TERMINAL => {
                    let terminal = tag == CHILD_TERMINAL;
                    let mp_a = decode_int_or_reason(child.cells.get(1).unwrap_or(&Cell::Empty), CASUALTIES_NOT_RECORDED);
                    let mp_d = decode_int_or_reason(child.cells.get(2).unwrap_or(&Cell::Empty), CASUALTIES_NOT_RECORDED);
                    let ic_a = decode_int_or_reason(child.cells.get(3).unwrap_or(&Cell::Empty), IC_UNRECORDED);
                    let ic_d = decode_int_or_reason(child.cells.get(4).unwrap_or(&Cell::Empty), IC_UNRECORDED);
                    let eq_a = decode_equipment_cell(child.cells.get(5).unwrap_or(&Cell::Empty));
                    let eq_d = decode_equipment_cell(child.cells.get(6).unwrap_or(&Cell::Empty));
                    reads.push(LossRead {
                        hour: child.hour,
                        terminal,
                        manpower: [mp_a, mp_d],
                        ic_fixed5: [ic_a, ic_d],
                        equipment: [eq_a, eq_d],
                    });
                }
                _ => {}
            }
        }
        if let Some((first, prev)) = active
            && let Some(clamped) = clamp_open_span(first, as_of_hour, dark_runs)
        {
            runs.push(CourseRun {
                first_hour: clamped.first,
                last_hour: clamped.last,
                divisions: prev.divisions,
                men: prev.men,
                countries: prev.countries,
                countries_unknown: prev.countries_unknown,
            });
        }
    }
    runs.sort_by_key(|r| (r.first_hour, r.last_hour));
    reads.sort_by_key(|r| (r.hour, r.terminal));
    progress.sort_by_key(|read| read.hour);

    let course_end = end_hour.unwrap_or(as_of_hour).min(as_of_hour);
    let gaps = dark_runs
        .iter()
        .filter_map(|g| {
            let first = g.first.max(start_hour);
            let last = g.last.min(course_end);
            HourSpan::new(first, last)
        })
        .collect();

    Some(LandBattleCourse {
        key,
        start_hour,
        start_exact,
        end_hour,
        end_seen,
        end_missing,
        province,
        place,
        place_missing,
        terrain,
        terrain_missing,
        result,
        result_missing,
        final_countries: [att_slots, def_slots],
        final_countries_unknown: [att_unk, def_unk],
        peak_divisions,
        men_missing,
        ic_missing,
        runs,
        reads,
        progress,
        gaps,
    })
}

pub fn read_course_with<F>(read: &mut F, key: LandBattleKey, as_of_hour: i32) -> Result<Option<LandBattleCourse>, String>
where
    F: FnMut(i32, Ask) -> Result<Page, String>,
{
    let (matched, gaps) = collect_matching(read, key, as_of_hour)?;
    Ok(decode_course(&matched, key, as_of_hour, &gaps))
}

pub fn read_course(source: &mut dyn Source, key: LandBattleKey, as_of_hour: i32) -> Result<Option<LandBattleCourse>, String> {
    read_course_with(&mut |hour, ask| log_read::page(source, hour, ask), key, as_of_hour)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use dataset::definitions::{DefinitionSource, Definitions};
    use dataset::testing::{Campaign, holder, recording, snapshot};
    use dataset::{Facts, Names, Registration};
    use game_model::battle_link::HourSpan;
    use game_model::land_battle::{BattleResult, Figure, NOT_AT_THIS_HOUR, ResultAt};
    use replay_data::rows::{
        CountryAppearanceRow, CountryLinkRow, DivisionLandInputsRow, DivisionManpowerContributor, DivisionRow, LandBattleEndRow, LandBattleRow,
        LandCombatProgressRow, LandCombatRow, LandCombatSideRow, LandEquipmentLoss, LexicalTokenRow, Recorded, TableId, TagNameRow,
        VariantDefinitionRow, VariantStatsRow,
    };
    use timeline::Span;

    use super::*;

    struct TestDefs;

    impl DefinitionSource for TestDefs {
        fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> { Ok(None) }
        fn province_terrain(&self, province: u32) -> Result<Option<String>, String> {
            match province {
                10 => Ok(Some("mod_hills".to_owned())),
                _ => Ok(None),
            }
        }
        fn digest(&self, hash: &mut dataset::definitions::Hasher) {
            hash.update(b"test-land-battle-defs");
        }
    }

    fn land_detail_campaign() -> Campaign {
        let mut names = Names::default();
        names.insert("mod_hills", "Mod Hills");
        names.insert("zq_rifle", "Zeqq Rifle");
        names.insert("KRR_zq_rifle", "Korr Pattern Rifle");
        let facts = Facts {
            names: Arc::new(names),
            definitions: Arc::new(Definitions::with_source(Arc::new(TestDefs))),
            ..Facts::default()
        };
        let rec = recording(1, |s, h| {
            if h > 16 {
                return;
            }
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
            snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: 100, ..Default::default() }, CountryAppearanceRow { country: 101, ..Default::default() }]);
            snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 7, literal: b"zq_rifle".to_vec() }]);
            snapshot(s, TableId::VariantDefinitions, &[VariantDefinitionRow { id: 500, equipment_token: 7, creator_link: 100, ..Default::default() }]);
            let mut stats = VariantStatsRow { variant: 500, ..VariantStatsRow::default() };
            stats.values[VariantStatsRow::BUILD_COST_IC] = Some(50_000);
            snapshot(s, TableId::VariantStats, &[stats]);
            snapshot(
                s,
                TableId::DivisionLandInputs,
                &[
                    DivisionLandInputsRow { division: 10, manpower: vec![DivisionManpowerContributor { country: 100, amount: 10_000 }], ..Default::default() },
                    DivisionLandInputsRow { division: 11, manpower: vec![DivisionManpowerContributor { country: 100, amount: 9_500 }], ..Default::default() },
                    DivisionLandInputsRow { division: 20, manpower: vec![DivisionManpowerContributor { country: 101, amount: 8_000 }], ..Default::default() },
                ],
            );

            if h != 11 {
                let defender = if h >= 10 { 200_000 } else { 600_000 };
                let divisions: Vec<DivisionRow> = [(10, 300_000), (11, 100_000), (20, defender)]
                    .into_iter()
                    .filter(|&(id, _)| !(h == 5 && id == 11))
                    .map(|(id, organisation)| DivisionRow { id, organisation, ..DivisionRow::default() })
                    .collect();
                snapshot(s, TableId::Divisions, &divisions);
            }

            let mut battles = Vec::new();
            let mut ends = Vec::new();
            let mut combats = Vec::new();
            let mut sides = Vec::new();
            let mut progress = Vec::new();

            if (2..=5).contains(&h) || (10..=11).contains(&h) {
                battles.push(LandBattleRow {
                    combat: 1,
                    start_hour: 2,
                    start_exact: true,
                    peak_attackers: Recorded::Value(2),
                    peak_defenders: Recorded::Value(1),
                    ..LandBattleRow::default()
                });
                let att_divs = if h >= 4 { vec![10, 11] } else { vec![10] };
                combats.push(LandCombatRow { id: 1, province: 10, attackers: att_divs, defenders: vec![20], ..LandCombatRow::default() });
                sides.push(LandCombatSideRow { combat: 1, attacker_primary: vec![100], defender_primary: vec![101], ..LandCombatSideRow::default() });
                progress.push(LandCombatProgressRow {
                    combat: 1,
                    attacker_manpower_loss: Recorded::Value(if h >= 10 { 450 } else { 150 }),
                    defender_manpower_loss: Recorded::Value(if h >= 10 { 900 } else { 300 }),
                    attacker_equipment_losses: Recorded::Value(vec![LandEquipmentLoss { variant: 500, amount_raw: 200_000 }]),
                    defender_equipment_losses: Recorded::Value(vec![LandEquipmentLoss { variant: 500, amount_raw: 400_000 }]),
                    ..LandCombatProgressRow::default()
                });
            }
            if h == 12 {
                ends.push(LandBattleEndRow {
                    combat: 1,
                    start_hour: 2,
                    result_only: false,
                    kind: LandBattleEndRow::FINALIZED,
                    end_hour: 12,
                    start_exact: true,
                    province: 10,
                    peak_attackers: Recorded::Value(2),
                    peak_defenders: Recorded::Value(1),
                    attackers: Recorded::Value(vec![0]),
                    defenders: Recorded::Value(vec![1]),
                    result_read: true,
                    winners: Recorded::Value(1),
                    attacker_terminal: Recorded::Value(600),
                    defender_terminal: Recorded::Value(1_200),
                    result_attackers: Recorded::Value(vec![0]),
                    result_defenders: Recorded::Value(vec![1]),
                    result_unknown: 0,
                    attacker_terminal_equipment: Recorded::Value(vec![LandEquipmentLoss { variant: 500, amount_raw: 500_000 }]),
                    defender_terminal_equipment: Recorded::Value(vec![LandEquipmentLoss { variant: 500, amount_raw: 800_000 }]),
                    ..LandBattleEndRow::default()
                });
            }

            if h != 3 {
                snapshot(s, TableId::LandBattles, &battles);
                snapshot(s, TableId::LandBattleEnds, &ends);
            }
            snapshot(s, TableId::LandCombats, &combats);
            snapshot(s, TableId::LandCombatSides, &sides);
            snapshot(s, TableId::LandCombatProgress, &progress);
        });
        Campaign {
            facts,
            recording: rec,
            stretches: vec![(0, 0, 5), (0, 10, 16)],
            span: Span::new(0, 16).unwrap(),
            witnessed: BTreeMap::new(),
        }
    }

    #[test]
    fn land_battle_details_tracks_crossed_gaps_terminal_losses_men_terrain_and_progress() {
        let campaign = land_detail_campaign();
        let reg = Registration::Stream(&DATASET);
        let inst = BATTLE_DETAILS.instance(BATTLE_DETAILS.defaults());
        let mut baked = dataset_fixtures::log(&campaign, reg, &inst);

        let key = LandBattleKey { combat: 1, start_hour: 2, result_only_hour: None };
        let course = read_course_with(&mut |h, a| Ok(baked.page(h, a)), key, 16).unwrap().expect("course exists");

        assert_eq!(course.terrain.as_deref(), Some("Mod Hills"));
        assert_eq!(course.result, BattleResult::AttackerWon);
        assert_eq!(course.end_hour, Some(12));
        assert!(course.start_exact);

        let span = HourSpan::new(2, 12);
        let at_2 = course.figures_at(2, false, 16, |h| format!("h{h}"));
        assert_eq!(at_2[0].divisions, Figure::Known { value: 1, so_far: false });
        assert_eq!(at_2[0].men, Figure::Known { value: 10_000, so_far: false });
        assert_eq!(at_2[0].casualties, Figure::Known { value: 150, so_far: true });
        assert_eq!(at_2[0].ic_fixed5, Figure::Known { value: 100_000, so_far: true });

        let at_3 = course.figures_at(3, false, 16, |h| format!("h{h}"));
        assert_eq!(at_3[0].divisions, Figure::Missing(NOT_AT_THIS_HOUR.to_owned()));
        assert_eq!(course.result_at(3, false), ResultAt::Gap { reason: game_model::land_battle::GAP_RESULT_REASON.to_owned() });

        let at_4 = course.figures_at(4, false, 16, |h| format!("h{h}"));
        assert_eq!(at_4[0].divisions, Figure::Known { value: 2, so_far: false });
        assert_eq!(at_4[0].men, Figure::Known { value: 19_500, so_far: false });

        let at_7 = course.figures_at(7, false, 16, |h| format!("h{h}"));
        assert_eq!(at_7[0].divisions, Figure::Missing(NOT_AT_THIS_HOUR.to_owned()));

        assert!(course.settled(12, span, 16));
        let at_12 = course.figures_at(12, true, 16, |h| format!("h{h}"));
        assert_eq!(at_12[0].casualties, Figure::Known { value: 600, so_far: false });
        assert_eq!(at_12[0].ic_fixed5, Figure::Known { value: 250_000, so_far: false });
        assert_eq!(at_12[1].casualties, Figure::Known { value: 1_200, so_far: false });
        assert_eq!(at_12[1].ic_fixed5, Figure::Known { value: 400_000, so_far: false });
        assert_eq!(course.result_at(12, true), ResultAt::AttackerWon);

        let eq = course.equipment_at(12, true, 16).unwrap();
        assert!(eq.terminal);
        let atk_eq = eq.sides[0].as_ref().unwrap();
        assert_eq!(atk_eq.len(), 1);
        assert_eq!(atk_eq[0].name, "Korr Pattern Rifle");
        assert_eq!(atk_eq[0].amount_raw, 500_000);
        assert_eq!(atk_eq[0].ic_fixed5, Some(250_000));

        assert_eq!(course.progress_at(2, 16), Figure::Known { value: 33_333, so_far: false });
        assert_eq!(course.progress_at(3, 16), Figure::Missing(NOT_AT_THIS_HOUR.to_owned()));
        assert_eq!(course.progress_at(4, 16), Figure::Known { value: 40_000, so_far: false });
        assert_eq!(
            course.progress_at(5, 16),
            Figure::Missing("Progress not recorded: participant 11 has no recorded organisation in Divisions at this hour".to_owned())
        );
        assert_eq!(course.progress_at(10, 16), Figure::Known { value: 66_666, so_far: false });
        let Figure::Missing(unrecorded) = course.progress_at(11, 16) else { panic!("hour 11 has no Divisions") };
        assert!(unrecorded.starts_with("Progress not recorded: ") && unrecorded.ends_with("at this hour"), "{unrecorded}");
        let progress: Vec<_> = course.progress_series(16).into_iter().map(|run| (run.first_hour, run.last_hour, run.value, run.break_before)).collect();
        assert_eq!(progress, [(2, 2, 33_333, false), (4, 4, 40_000, true), (10, 10, 66_666, true)]);

        let course_early = read_course_with(&mut |h, a| Ok(baked.page(h, a)), key, 5).unwrap().expect("course at hour 5");
        assert_eq!(course_early.result, BattleResult::Ongoing);
        assert!(!course_early.has_terminal_by(5));
        assert_eq!(course_early.end_hour, None);

        dataset_fixtures::shapes::property(&campaign, reg, &inst, 16).unwrap();
    }

    #[test]
    fn a_battle_seen_only_by_its_result_names_its_sides_from_its_opening_and_exits() {
        use replay_data::rows::LandCombatEdgesRow;
        let (opened, exited) = (LandCombatEdgesRow::OPENED, LandCombatEdgesRow::EXITED);
        let edge = |combat: u64, id: u64, kind: u8, division: u64, side: u8| LandCombatEdgesRow { id, kind, combat, division: Some(division), side, ..LandCombatEdgesRow::default() };
        let end = |combat: u64, hour: i32| LandBattleEndRow {
            combat,
            start_hour: hour,
            result_only: true,
            kind: LandBattleEndRow::RESULT_ONLY,
            end_hour: hour,
            province: 10,
            peak_attackers: Recorded::NotRecorded,
            peak_defenders: Recorded::NotRecorded,
            result_read: true,
            winners: Recorded::Value(2),
            result_attackers: Recorded::Value(Vec::new()),
            result_defenders: Recorded::Value(Vec::new()),
            result_unknown: LandBattleEndRow::ATTACKERS_UNKNOWN | LandBattleEndRow::DEFENDERS_UNKNOWN,
            ..LandBattleEndRow::default()
        };
        let rec = recording(1, |s, h| {
            snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }, TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
            snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, 100), holder("MNN", 1, 1, 101)]);
            snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }, CountryLinkRow { id: 101, canonical_slot: 1 }]);
            snapshot(s, TableId::Divisions, &[10, 11, 20].map(|id| DivisionRow { id, roster_owner: if id < 20 { 100 } else { 101 }, ..DivisionRow::default() }));
            snapshot(s, TableId::LandBattles, &[] as &[LandBattleRow]);
            let (edges, ends) = match h {
                1 => (vec![edge(7, 1, opened, 10, 0), edge(7, 2, opened, 20, 1), edge(7, 3, exited, 20, 1), edge(7, 4, exited, 10, 0)], vec![end(7, 1)]),
                2 => (vec![edge(8, 1, opened, 10, 0), edge(8, 2, opened, 20, 1), edge(8, 3, exited, 11, 0), edge(8, 4, exited, 10, 0), edge(8, 5, exited, 20, 1)], vec![end(8, 2)]),
                _ => (Vec::new(), Vec::new()),
            };
            snapshot(s, TableId::LandCombatEdges, &edges);
            snapshot(s, TableId::LandBattleEnds, &ends);
        });
        let campaign = Campaign { facts: Facts::default(), recording: rec, stretches: vec![(0, 0, 3)], span: Span::new(0, 3).unwrap(), witnessed: BTreeMap::new() };
        let reg = Registration::Stream(&DATASET);
        let inst = BATTLE_DETAILS.instance(BATTLE_DETAILS.defaults());
        let mut baked = dataset_fixtures::log(&campaign, reg, &inst);
        let mut course = |combat: u64, hour: i32| {
            let key = LandBattleKey { combat, start_hour: hour, result_only_hour: Some(hour) };
            read_course_with(&mut |h, a| Ok(baked.page(h, a)), key, 3).unwrap().expect("the battle is in the details")
        };
        let whole = course(7, 1);
        assert_eq!((whole.final_countries.clone(), whole.final_countries_unknown), ([vec![0], vec![1]], [false, false]), "each side is named by its divisions' owners");
        assert_eq!(whole.peak_divisions, [Some(1), Some(1)], "no division joined after the opening, so the opening is the peak");
        let joined = course(8, 2);
        assert_eq!(joined.final_countries, [vec![0], vec![1]]);
        assert_eq!(joined.peak_divisions, [None, Some(1)], "a division joined the attackers after the opening, so their peak is not known");
    }
}

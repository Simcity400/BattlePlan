use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::sync::Arc;

use dataset::definitions::{Definitions, Hasher, state_name};
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::handover::{self, Kept, KeptSet, unit_of};
use dataset::keyed::{Keyed, NameKey, Named};
use dataset::log::{Amendment, Birth, LogOut, Occurrence};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::LandBattleKey;
use replay_data::rows::{LandEquipmentLoss, TableId, TagHolderRow};
use widget_data::model::{Cell, Codec, CodecError, Reader, RowKey, Writer};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

use crate::combat_edges::{self, Count, Owners, Rosters};
use crate::division_log::{PlaceQuery, PlaceTables, place_key, place_name, place_of_key, place_query};
use crate::template;

pub const DATE: usize = 0;
pub const PLACE: usize = 1;
pub const ATTACKERS: usize = 2;
pub(crate) const DEFENDERS: usize = 3;
pub(crate) const ATTACKER_CASUALTIES: usize = 4;
pub(crate) const DEFENDER_CASUALTIES: usize = 5;
pub(crate) const ATTACKER_IC: usize = 6;
pub(crate) const DEFENDER_IC: usize = 7;
pub(crate) const ATTACKER_DIVISIONS: usize = 8;
pub(crate) const DEFENDER_DIVISIONS: usize = 9;
pub const RESULT: usize = 10;
pub const COUNTRY: usize = 11;
pub(crate) const BATTLE_KEY: usize = 12;
pub const NUMBER: usize = 13;
pub const PROVINCE: usize = 14;
pub(crate) const DIVISIONS_AT: usize = 15;
pub(crate) const AT_START: &str = "At The Battle's Start";

pub fn battle_key(occurrence: &Occurrence) -> Option<LandBattleKey> {
    occurrence.cells.get(BATTLE_KEY)?.key().and_then(|key| LandBattleKey::parse(key.as_str()))
}

pub const ONGOING: &str = "Ongoing";
pub const ATTACKER_WON: &str = "Attacker Won";
pub const DEFENDER_WON: &str = "Defender Won";
pub const LOSSES_SO_FAR: &str = "Losses counted so far; actual losses may be higher. The game counts a side's losses only as its divisions leave the battle.";
pub const IC_UNRECORDED: &str = "IC lost not recorded: a lost design has no recorded build cost, or the equipment lost was not read";
const CASUALTIES_NOT_RECORDED: &str = "Casualties were not recorded for this battle";
const DIVISIONS_NOT_RECORDED: &str = "Division count was not recorded for this battle";
const BETWEEN_READS_DIVISIONS: &str = "This battle began and ended between two readings, so how many divisions fought in it is not known";
const BETWEEN_READS_SIDE: &str = "This battle began and ended between two readings, so who fought on this side is not known";
const START_UNSEEN: &str = "How many divisions this side had at once is not known, because the recording did not see the battle start";
const RESULT_NOT_RECORDED: &str = "Battle result not recorded";
const ENDED_WITHOUT_RESULT: &str = "Battle ended without a recorded result";
const SIDES_NOT_RECORDED: &str = "Participants on this side were not recorded";
const SIDES_PARTIAL: &str = "Some participants on this side were not recorded";
pub const NOT_NUMBERED: &str = "The battle's place had no name when it was read, so the battle is not numbered";
const STATE_NOT_RECORDED: &str = "Province state not recorded";
const NO_PLACE: &str = "Battle province not recorded";

pub static BATTLES_LOG: Descriptor = Descriptor {
    name: "land.battles-log",
    version: 8,
    title: "Land battles",
    shape: Shape::Log,
    key: "One occurrence per land battle (combat, start_hour), born when first observed in LandBattles or LandBattleEnds and amended as casualties, sides, divisions and the outcome arrive; a battle seen only by its result takes its sides and division counts from the combat's opening roster and exits in LandCombatEdges, each division named for its owner in Divisions",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the battle started").label("Date"),
        ColumnSpec::new("place", CellKind::Text, "The province or state where the battle was fought, from recorded place tables and definitions").label("Place"),
        ColumnSpec::new("attackers", CellKind::Text, "Comma-separated holder slots of attacking countries; partial when some participants were not recorded").label("Attackers"),
        ColumnSpec::new("defenders", CellKind::Text, "Comma-separated holder slots of defending countries; partial when some participants were not recorded").label("Defenders"),
        ColumnSpec::new("attacker-casualties", CellKind::Value, "Attacker manpower casualties; a lower bound while the battle is ongoing").label("Attacker Casualties"),
        ColumnSpec::new("defender-casualties", CellKind::Value, "Defender manpower casualties; a lower bound while the battle is ongoing").label("Defender Casualties"),
        ColumnSpec::new("attacker-ic", CellKind::Value, "Attacker industrial capacity lost in equipment, five decimals; a lower bound while ongoing").label("Attacker IC").decimals(5),
        ColumnSpec::new("defender-ic", CellKind::Value, "Defender industrial capacity lost in equipment, five decimals; a lower bound while ongoing").label("Defender IC").decimals(5),
        ColumnSpec::new("attacker-divisions", CellKind::Value, "The most attacker divisions in the battle at once; for a battle seen only by its result, those at its start when divisions may have joined after it").label("Attacker Divisions"),
        ColumnSpec::new("defender-divisions", CellKind::Value, "The most defender divisions in the battle at once; for a battle seen only by its result, those at its start when divisions may have joined after it").label("Defender Divisions"),
        ColumnSpec::new("result", CellKind::Text, "Ongoing, Attacker Won, Defender Won, or not recorded with its reason").label("Result"),
        ColumnSpec::new("country", CellKind::Value, "Every participating country's holder slot known at birth: the column a view filters on").indexed(),
        ColumnSpec::new("battle-key", CellKind::Text, "Canonical land battle key identifying the recorded combat incarnation (land:<combat>:<start> or land:<combat>:<start>:<written> for result-only ends)"),
        ColumnSpec::new("number", CellKind::Value, "How many battles on this line of history had been named at this battle's place when it was named, this one included (1 for the first); a place is the same when its name reads the same; fixed once named").label("Number"),
        ColumnSpec::new("province", CellKind::Text, "The name of the state holding the battle's province, from recorded place tables and definitions; fixed once the battle is numbered").label("Province"),
        ColumnSpec::new("divisions-at", CellKind::Text, "\"At The Battle's Start\" when the division counts are those at the battle's start and divisions may have joined after it, which only a battle seen only by its result can be; empty otherwise").label("Divisions Counted"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour where TagHolders, LandBattles or LandBattleEnds is not complete, or that no session recorded, is dark and placed as a gap; a battle seen only by its result names no side and no division count when the opening and exits of its combat were not read whole since the line was last dark, and no division count when its opening was not read; live casualties and IC lost are lower bounds until LandBattleEnds records terminal losses; a battle open when a session ends keeps its last reading beside the placed gap and is taken up again when the next session on the line records it; a battle is numbered at the first hour its place has a name, and its place, province and number do not change after",
};

const END_FIELDS: [&str; 17] = [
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

const BUILD_COST_FIELD: &str = stringify!(values[9]);

const INPUTS: [Input; 14] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: true },
    Input { table: TableId::Provinces, columns: &["state"], keyed: true },
    Input { table: TableId::ProvinceNames, columns: &["name"], keyed: true },
    Input { table: TableId::States, columns: &["owner", "custom_name", "owner_name"], keyed: true },
    Input { table: TableId::VariantStats, columns: &[BUILD_COST_FIELD], keyed: true },
    Input { table: TableId::LandBattles, columns: &["start_hour", "peak_attackers", "peak_defenders"], keyed: false },
    Input { table: TableId::LandBattleEnds, columns: &END_FIELDS, keyed: false },
    Input { table: TableId::LandCombats, columns: &["province", "attackers", "defenders"], keyed: true },
    Input { table: TableId::LandCombatSides, columns: &["attacker_primary", "attacker_secondary", "defender_primary", "defender_secondary"], keyed: true },
    Input {
        table: TableId::LandCombatProgress,
        columns: &["attacker_manpower_loss", "defender_manpower_loss", "attacker_equipment_losses", "defender_equipment_losses"],
        keyed: true,
    },
    combat_edges::EDGES,
    combat_edges::OWNERS,
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLES_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::BranchStart,
    open,
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Log, dataset::form::Carry::None, dataset::form::Served::Hours).display(&["place", "province"])),
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(BattlesLog::new(facts))
}

pub(crate) fn decode_end_key(key: u128) -> (u64, bool, i32) {
    ((key >> 33) as u64, ((key >> 32) & 1) == 1, key as u32 as i32)
}

fn held_slots(cell: &Cell) -> Option<(Vec<u32>, bool)> {
    let (text, partial) = match cell {
        Cell::Text(TextValue::Known(text)) => (text, false),
        Cell::Text(TextValue::Partial { text, .. }) => (text, true),
        _ => return None,
    };
    let slots = text.as_str().split(',').map(|slot| slot.parse().ok()).collect::<Option<Vec<u32>>>()?;
    (!slots.is_empty()).then_some((slots, partial))
}

fn slots_cell(slots: &[u32], unknown: bool) -> Cell {
    if slots.is_empty() {
        return Cell::Text(TextValue::NotRecorded(reason(SIDES_NOT_RECORDED)));
    }
    let joined = slots.iter().map(|s| s.to_string()).collect::<Vec<_>>().join(",");
    let Ok(text) = Text::new(joined) else {
        return Cell::Text(TextValue::NotRecorded(reason(SIDES_NOT_RECORDED)));
    };
    if unknown {
        Cell::Text(TextValue::Partial { text, reason: reason(SIDES_PARTIAL), bound: Bound::Partial })
    } else {
        Cell::Text(TextValue::Known(text))
    }
}

fn side_cell(slots: &[u32], unknown: bool, between_reads: bool) -> Cell {
    if slots.is_empty() && between_reads {
        return Cell::Text(TextValue::NotRecorded(reason(BETWEEN_READS_SIDE)));
    }
    slots_cell(slots, unknown)
}

fn casualties_cell(value: Option<i64>, so_far: bool) -> Cell {
    match value {
        Some(n) => {
            let fixed = Fixed::integer(i128::from(n));
            if so_far {
                Cell::Value(Value::partial(fixed, reason(LOSSES_SO_FAR), Bound::AtLeast))
            } else {
                Cell::Value(Value::known(fixed))
            }
        }
        None => Cell::Value(Value::NotRecorded(reason(CASUALTIES_NOT_RECORDED))),
    }
}

fn ic_cell(raw: Option<i64>, so_far: bool) -> Cell {
    match raw.and_then(|v| Fixed::from_i64(v, 5).ok()) {
        Some(fixed) => {
            if so_far {
                Cell::Value(Value::partial(fixed, reason(LOSSES_SO_FAR), Bound::AtLeast))
            } else {
                Cell::Value(Value::known(fixed))
            }
        }
        None => Cell::Value(Value::NotRecorded(reason(IC_UNRECORDED))),
    }
}

fn divisions_cell(value: Option<u32>) -> Cell {
    match value {
        Some(n) => Cell::Value(Value::known(Fixed::integer(i128::from(n)))),
        None => Cell::Value(Value::NotRecorded(reason(DIVISIONS_NOT_RECORDED))),
    }
}

fn ic_cost(pool: Option<&[LandEquipmentLoss]>, stats: &In<'_>, cost_col: usize) -> Option<i64> {
    let pool = pool?;
    if pool.is_empty() {
        return Some(0);
    }
    if !stats.complete() {
        return None;
    }
    let mut total = 0_i128;
    for item in pool {
        if item.amount_raw == 0 {
            continue;
        }
        let row = stats.find(u128::from(item.variant))?;
        let price = stats.number(cost_col, row)?;
        total = total.checked_add(i128::from(price) * i128::from(item.amount_raw) / 100_000)?;
    }
    i64::try_from(total).ok()
}

pub(crate) fn dedup_slots(raw: impl IntoIterator<Item = u32>, mut map_slot: impl FnMut(u32) -> Option<u32>) -> (Vec<u32>, bool) {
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

fn distinct_u64(list: Option<std::io::Result<Vec<u64>>>) -> Option<u32> {
    let mut items = list?.ok()?;
    items.sort_unstable();
    items.dedup();
    u32::try_from(items.len()).ok()
}

struct Fields {
    link: usize,
    province_state: usize,
    province_name: usize,
    state_owner_country: usize,
    state_custom: usize,
    state_owner: usize,
    build_cost: usize,
    battle_start: usize,
    battle_peak_a: usize,
    battle_peak_d: usize,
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
}

impl Fields {
    fn new() -> Self {
        Self {
            link: fold::column(TableId::CountryLinks, "canonical_slot"),
            province_state: fold::column(TableId::Provinces, "state"),
            province_name: fold::column(TableId::ProvinceNames, "name"),
            state_owner_country: fold::column(TableId::States, "owner"),
            state_custom: fold::column(TableId::States, "custom_name"),
            state_owner: fold::column(TableId::States, "owner_name"),
            build_cost: fold::column(TableId::VariantStats, BUILD_COST_FIELD),
            battle_start: fold::column(TableId::LandBattles, "start_hour"),
            battle_peak_a: fold::column(TableId::LandBattles, "peak_attackers"),
            battle_peak_d: fold::column(TableId::LandBattles, "peak_defenders"),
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
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Tracked {
    born: i32,
    id: u64,
    cells: Vec<Cell>,
    ended: bool,
    named: Option<NameKey>,
}

struct Naming {
    place: Cell,
    province: Cell,
    number: Cell,
    key: NameKey,
    fixed: bool,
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
const COUNTS: u8 = handover::OWN + 5;
const ROSTERS: u8 = handover::OWN + 6;

fn put_tracked(held: &Tracked, w: &mut Writer) {
    w.i64(i64::from(held.born));
    w.u64(held.id);
    w.bool(held.ended);
    if !held.ended {
        w.list(&held.cells, |w, cell| cell.encode(w));
        w.bool(held.named.is_some());
        if let Some(key) = &held.named {
            key.put(w);
        }
    }
}

fn tracked_of(r: &mut Reader<'_>) -> Result<Tracked, CodecError> {
    let born = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
    let id = r.u64()?;
    let ended = r.bool()?;
    let cells = if ended { Vec::new() } else { r.list(Cell::decode)? };
    let named = if !ended && r.bool()? { Some(NameKey::take(r)?) } else { None };
    Ok(Tracked { born, id, cells, ended, named })
}

fn put_count((place, count): &(Arc<str>, u32), w: &mut Writer) {
    w.str(place);
    w.u64(u64::from(*count));
}

fn count_of(r: &mut Reader<'_>) -> Result<(Arc<str>, u32), CodecError> {
    let place = r.str()?;
    let count = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
    Ok((place, count))
}

fn place_hash(place: &str) -> u128 {
    let mut hash = Hasher::new();
    hash.update(place.as_bytes());
    u128::from_le_bytes(hash.finalize().as_bytes()[..16].try_into().expect("sixteen bytes"))
}

fn number_cell(number: u32) -> Cell {
    Cell::Value(Value::known(Fixed::integer(i128::from(number))))
}

pub fn province_name(query: Option<&PlaceQuery>, names: &Names, definitions: &Definitions) -> TextValue {
    let Some(query) = query else { return TextValue::NotRecorded(reason(NO_PLACE)) };
    let state = match query.state {
        Some(state) => Some(state),
        None => definitions.province_state(query.province).ok().flatten(),
    };
    match state.filter(|&state| state != 0) {
        Some(state) => state_name(state, query.state_custom.as_deref(), query.state_owner.as_deref(), names, definitions),
        None => TextValue::NotRecorded(reason(STATE_NOT_RECORDED)),
    }
}

fn put_unit(_: &(), _: &mut Writer) {}

pub(crate) struct BattlesLog {
    out: LogOut,
    holding: Holding,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: Fields,
    next_id: u64,
    tracked: Kept<TrackedKey, Tracked>,
    live_keys: Kept<(u64, i32), ()>,
    seen_ends: KeptSet<(u64, i32)>,
    active_result_only: Kept<(u64, i32), ()>,
    counts: Kept<u128, (Arc<str>, u32)>,
    rosters: Rosters,
    edge_columns: combat_edges::Columns,
    told: handover::Scalars,
    keyed: Keyed,
    ends_stale: bool,
}

pub fn named(facts: &Facts, _: &str, key: Option<&NameKey>, _: i32) -> Option<Named> {
    let query = place_of_key(key?)?;
    Some(Named::Cells(vec![
        Cell::Text(place_name(query.as_ref(), &facts.names, &facts.definitions)),
        Cell::Text(province_name(query.as_ref(), &facts.names, &facts.definitions)),
    ]))
}

impl BattlesLog {
    pub fn new(facts: &Facts) -> Self {
        Self {
            out: LogOut::new(&BATTLES_LOG),
            holding: Holding::default(),
            names: Arc::clone(&facts.names),
            definitions: Arc::clone(&facts.definitions),
            fields: Fields::new(),
            next_id: 0,
            tracked: Kept::new(),
            live_keys: Kept::new(),
            seen_ends: KeptSet::new(),
            active_result_only: Kept::new(),
            counts: Kept::new(),
            rosters: Rosters::default(),
            edge_columns: combat_edges::Columns::new(),
            told: handover::Scalars::default(),
            keyed: Keyed::default(),
            ends_stale: true,
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| w.u64(self.next_id))
    }

    fn settle_kept(&mut self) {
        self.tracked.settle();
        self.live_keys.settle();
        self.seen_ends.settle();
        self.active_result_only.settle();
        self.counts.settle();
        self.rosters.settle();
    }

    fn next_number(&mut self, place: &str) -> u32 {
        let mut slot = place_hash(place);
        loop {
            match self.counts.get(&slot) {
                Some((held, count)) if **held == *place => {
                    let (held, number) = (Arc::clone(held), count.saturating_add(1));
                    self.counts.insert(slot, (held, number));
                    return number;
                }
                Some(_) => slot = slot.wrapping_add(1),
                None => {
                    self.counts.insert(slot, (Arc::from(place), 1));
                    return 1;
                }
            }
        }
    }

    fn naming(&mut self, tracked: &TrackedKey, query: Option<&PlaceQuery>) -> Naming {
        if let Some(held) = self.tracked.get(tracked)
            && let Some(key) = &held.named
            && let (Some(place), Some(province), Some(number)) = (held.cells.get(PLACE), held.cells.get(PROVINCE), held.cells.get(NUMBER))
        {
            return Naming { place: place.clone(), province: province.clone(), number: number.clone(), key: key.clone(), fixed: true };
        }
        let place = place_name(query, &self.names, &self.definitions);
        let province = Cell::Text(province_name(query, &self.names, &self.definitions));
        let key = place_key(query);
        match &place {
            TextValue::Known(name) => {
                let number = number_cell(self.next_number(name.as_str()));
                Naming { place: Cell::Text(place), province, number, key, fixed: true }
            }
            _ => Naming { place: Cell::Text(place), province, number: Cell::Value(Value::NotRecorded(reason(NOT_NUMBERED))), key, fixed: false },
        }
    }

    fn keep_sides(&self, tracked: &TrackedKey, sides: [(&mut Vec<u32>, &mut bool); 2]) {
        let Some(held) = self.tracked.get(tracked) else { return };
        for ((slots, unknown), column) in sides.into_iter().zip([ATTACKERS, DEFENDERS]) {
            if slots.is_empty()
                && let Some((read, partial)) = held_slots(&held.cells[column])
            {
                (*slots, *unknown) = (read, partial);
            }
        }
    }

    fn country_index(attackers: &[u32], defenders: &[u32]) -> Vec<(u8, u64)> {
        let mut unique = BTreeSet::new();
        for &slot in attackers.iter().chain(defenders.iter()) {
            unique.insert(slot);
        }
        unique.into_iter().map(|slot| (COUNTRY as u8, u64::from(slot))).collect()
    }
}

impl Stream for BattlesLog {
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
            self.holding = Holding::default();
        }
        let _ = self.holding.update(&at.input(0), &at.input(1));
        let links = at.input(2);
        let provinces = at.input(3);
        let province_names = at.input(4);
        let states = at.input(5);
        let stats = at.input(6);
        let battles = at.input(7);
        let ends = at.input(8);
        let combats = at.input(9);
        let sides = at.input(10);
        let progress = at.input(11);
        let edges = at.input(12);
        let divisions = at.input(13);

        if let Some(why) = self.holding.refused() {
            self.ends_stale = true;
            self.rosters.clear();
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if !battles.complete() {
            self.ends_stale = true;
            self.rosters.clear();
            self.out.dark(Dark::Blind(Arc::from(battles.refusal())));
            return;
        }
        if !ends.complete() {
            self.ends_stale = true;
            self.rosters.clear();
            self.out.dark(Dark::Blind(Arc::from(ends.refusal())));
            return;
        }
        self.out.lit();

        let mut current_live: BTreeMap<(u64, i32), u32> = BTreeMap::new();
        for (row, key) in battles.rows() {
            let combat = key as u64;
            let start = battles.number(self.fields.battle_start, row).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
            current_live.insert((combat, start), row);
        }
        if at.fresh {
            self.rosters.clear();
        }
        let owners = Owners { divisions: &divisions, links: &links, link: self.fields.link };
        self.rosters.read(at.hour, &edges, &owners, &self.edge_columns);
        for &(combat, _) in current_live.keys() {
            self.rosters.drop(combat);
        }

        let stale = std::mem::take(&mut self.ends_stale);
        let mut new_ends: BTreeMap<(u64, bool, i32), u32> = BTreeMap::new();
        if stale || ends.whole || ends.moved {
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
        } else if !ends.quiet() {
            for &(_, key) in ends.deleted() {
                let (combat, result_only, start) = decode_end_key(key);
                if result_only {
                    self.active_result_only.remove(&(combat, start));
                }
            }
            for (row, key) in ends.touched() {
                let (combat, result_only, start) = decode_end_key(key);
                if result_only {
                    if !self.active_result_only.contains_key(&(combat, start)) {
                        self.active_result_only.insert((combat, start), ());
                        new_ends.insert((combat, true, start), row);
                    }
                } else if !self.seen_ends.contains_key(&(combat, start)) {
                    new_ends.insert((combat, false, start), row);
                }
            }
        }

        let ended_this_hour: HashSet<(u64, i32)> = new_ends
            .keys()
            .filter(|&&(_, result_only, _)| !result_only)
            .map(|&(combat, _, start)| (combat, start))
            .collect();
        let refresh_all = stale
            || at.fresh
            || battles.whole
            || battles.moved
            || combats.whole
            || combats.moved
            || sides.whole
            || sides.moved
            || progress.whole
            || progress.moved
            || links.whole
            || links.moved
            || !links.quiet()
            || stats.whole
            || stats.moved
            || !stats.quiet();
        let mut touched_combats: HashSet<u64> = HashSet::new();
        if !refresh_all {
            if !battles.quiet() {
                for (_, key) in battles.touched() {
                    touched_combats.insert(key as u64);
                }
            }
            if !combats.quiet() {
                for (_, key) in combats.touched().into_iter().chain(combats.deleted().iter().copied()) {
                    touched_combats.insert(key as u64);
                }
            }
            if !sides.quiet() {
                for (_, key) in sides.touched().into_iter().chain(sides.deleted().iter().copied()) {
                    touched_combats.insert(key as u64);
                }
            }
            if !progress.quiet() {
                for (_, key) in progress.touched().into_iter().chain(progress.deleted().iter().copied()) {
                    touched_combats.insert(key as u64);
                }
            }
        }
        for (&(combat, start), &row) in &current_live {
            if ended_this_hour.contains(&(combat, start)) || self.seen_ends.contains_key(&(combat, start)) {
                continue;
            }
            let battle_key = LandBattleKey { combat, start_hour: start, result_only_hour: None };
            let tracked = tracked_key(battle_key);
            if self.tracked.get(&tracked).is_some_and(|held| held.ended) {
                continue;
            }
            let already_named = self.tracked.get(&tracked).is_some_and(|h| !h.ended && h.named.is_some());
            if !refresh_all && already_named && !touched_combats.contains(&combat) {
                continue;
            }
            let combat_row = combats.complete().then(|| combats.find(u128::from(combat))).flatten();
            let query = if already_named {
                None
            } else {
                let province = combat_row.and_then(|r| combats.number(self.fields.combat_province, r)).and_then(|v| u32::try_from(v).ok());
                let place_tables = PlaceTables {
                    holding: &self.holding,
                    links: &links,
                    link_col: self.fields.link,
                    provinces: &provinces,
                    province_state_col: self.fields.province_state,
                    province_names: &province_names,
                    province_name_col: self.fields.province_name,
                    states: &states,
                    state_owner_country_col: self.fields.state_owner_country,
                    state_custom_col: self.fields.state_custom,
                    state_owner_col: self.fields.state_owner,
                };
                place_query(province, &place_tables)
            };
            let div_a = combat_row
                .and_then(|r| distinct_u64(combats.u64s(self.fields.combat_attackers, r)))
                .or_else(|| battles.number(self.fields.battle_peak_a, row).and_then(|v| u32::try_from(v).ok()));
            let div_d = combat_row
                .and_then(|r| distinct_u64(combats.u64s(self.fields.combat_defenders, r)))
                .or_else(|| battles.number(self.fields.battle_peak_d, row).and_then(|v| u32::try_from(v).ok()));

            let map_country = |id: u32| -> Option<u32> {
                if !links.complete() {
                    return None;
                }
                let link_row = links.find(u128::from(id))?;
                links.number(self.fields.link, link_row).and_then(|v| u32::try_from(v).ok())
            };
            let (mut att_slots, mut att_unk, mut def_slots, mut def_unk) = if sides.complete()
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
            self.keep_sides(&tracked, [(&mut att_slots, &mut att_unk), (&mut def_slots, &mut def_unk)]);

            let (mp_a, mp_d, ic_a, ic_d) = if progress.complete()
                && let Some(pr) = progress.find(u128::from(combat))
            {
                let ma = progress.number(self.fields.prog_mp_a, pr);
                let md = progress.number(self.fields.prog_mp_d, pr);
                let ea = progress.opaque::<Vec<LandEquipmentLoss>>(self.fields.prog_eq_a, pr).and_then(Result::ok);
                let ed = progress.opaque::<Vec<LandEquipmentLoss>>(self.fields.prog_eq_d, pr).and_then(Result::ok);
                (ma, md, ic_cost(ea.as_deref(), &stats, self.fields.build_cost), ic_cost(ed.as_deref(), &stats, self.fields.build_cost))
            } else {
                (None, None, None, None)
            };

            let naming = self.naming(&tracked, query.as_ref());
            let cells = vec![
                Cell::Int(i64::from(start)),
                naming.place,
                slots_cell(&att_slots, att_unk),
                slots_cell(&def_slots, def_unk),
                casualties_cell(mp_a, true),
                casualties_cell(mp_d, true),
                ic_cell(ic_a, true),
                ic_cell(ic_d, true),
                divisions_cell(div_a),
                divisions_cell(div_d),
                Cell::Text(template::known(ONGOING)),
                Cell::Empty,
                Cell::Key(RowKey::new(battle_key.encode())),
                naming.number,
                naming.province,
                Cell::Empty,
            ];
            let (named, fixed) = (naming.key, naming.fixed);

            match self.tracked.get(&tracked) {
                Some(held) => {
                    if !held.ended && (held.cells != cells || held.named.as_ref() != Some(&named)) {
                        let (born, id) = (held.born, held.id);
                        if let Some(held) = self.tracked.get_mut(&tracked) {
                            held.cells = cells.clone();
                            held.named = fixed.then(|| named.clone());
                        }
                        self.keyed.set(&RowKey::new(id.to_string()), named);
                        self.out.amend(Amendment { index: Vec::new(), born, id, cells, children: Vec::new() });
                    }
                }
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    let index = Self::country_index(&att_slots, &def_slots);
                    self.keyed.set(&RowKey::new(id.to_string()), named.clone());
                    self.out.born(Birth { id, index, cells: cells.clone(), children: Vec::new() });
                    self.tracked.insert(tracked, Tracked { born: at.hour, id, cells, ended: false, named: fixed.then_some(named) });
                }
            }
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
            let province = ends.number(self.fields.end_province, row).and_then(|v| u32::try_from(v).ok());
            let place_tables = PlaceTables {
                holding: &self.holding,
                links: &links,
                link_col: self.fields.link,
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
                att_unk = rau || res_unk & 1 != 0;
                if !rd.is_empty() || def_slots.is_empty() {
                    def_slots = rd;
                }
                def_unk = rdu || res_unk & 2 != 0;
            }
            let term_a = ends.number(self.fields.end_term_a, row);
            let term_d = ends.number(self.fields.end_term_d, row);
            let mp_a_fallback = ends.number(self.fields.end_mp_a, row);
            let mp_d_fallback = ends.number(self.fields.end_mp_d, row);
            let (cas_a, cas_a_so_far) = match term_a {
                Some(v) => (Some(v), false),
                None => (mp_a_fallback, true),
            };
            let (cas_d, cas_d_so_far) = match term_d {
                Some(v) => (Some(v), false),
                None => (mp_d_fallback, true),
            };
            let eq_a = ends.opaque::<Vec<LandEquipmentLoss>>(self.fields.end_eq_a, row).and_then(Result::ok);
            let eq_d = ends.opaque::<Vec<LandEquipmentLoss>>(self.fields.end_eq_d, row).and_then(Result::ok);
            let ic_a = ic_cost(eq_a.as_deref(), &stats, self.fields.build_cost);
            let ic_d = ic_cost(eq_d.as_deref(), &stats, self.fields.build_cost);
            let peaks = [self.fields.end_peak_a, self.fields.end_peak_d].map(|column| ends.number(column, row).and_then(|v| u32::try_from(v).ok()));
            let mut divisions = peaks.map(divisions_cell);
            let mut at_start = false;
            if result_only {
                let sides = [(&mut att_slots, &mut att_unk), (&mut def_slots, &mut def_unk)];
                for (side, (slots, unknown)) in sides.into_iter().enumerate() {
                    let Some(roster) = &roster else {
                        if peaks[side].is_none() {
                            divisions[side] = Cell::Value(Value::NotRecorded(reason(BETWEEN_READS_DIVISIONS)));
                        }
                        continue;
                    };
                    let seen = roster.side(side);
                    if !seen.countries.is_empty() {
                        for &country in seen.countries {
                            if !slots.contains(&country) {
                                slots.push(country);
                            }
                        }
                        *unknown = seen.unknown;
                    }
                    if peaks[side].is_none() {
                        divisions[side] = match seen.divisions {
                            Count::MostAtOnce(n) => divisions_cell(Some(n)),
                            Count::AtStart(n) => {
                                at_start = true;
                                divisions_cell(Some(n))
                            }
                            Count::StartUnseen => Cell::Value(Value::NotRecorded(reason(START_UNSEEN))),
                        };
                    }
                }
            }
            let [div_a, div_d] = divisions;

            let battle_key = LandBattleKey {
                combat,
                start_hour: start,
                result_only_hour: result_only.then_some(at.hour),
            };
            let tracked = tracked_key(battle_key);
            self.keep_sides(&tracked, [(&mut att_slots, &mut att_unk), (&mut def_slots, &mut def_unk)]);
            let naming = self.naming(&tracked, query.as_ref());
            let cells = vec![
                Cell::Int(i64::from(start)),
                naming.place,
                side_cell(&att_slots, att_unk, result_only),
                side_cell(&def_slots, def_unk, result_only),
                casualties_cell(cas_a, cas_a_so_far),
                casualties_cell(cas_d, cas_d_so_far),
                ic_cell(ic_a, false),
                ic_cell(ic_d, false),
                div_a,
                div_d,
                Cell::Text(result_text),
                Cell::Empty,
                Cell::Key(RowKey::new(battle_key.encode())),
                naming.number,
                naming.province,
                if at_start { Cell::Text(template::known(AT_START)) } else { Cell::Empty },
            ];
            let (named, _fixed) = (naming.key, naming.fixed);

            match self.tracked.remove(&tracked) {
                Some(held) => {
                    let (born, id, was_ended) = (held.born, held.id, held.ended);
                    let differs = held.cells != cells || held.named.as_ref() != Some(&named);
                    if differs {
                        self.keyed.set(&RowKey::new(id.to_string()), named);
                        self.out.amend(Amendment { index: Vec::new(), born, id, cells, children: Vec::new() });
                    }
                    if !was_ended {
                        self.out.close(born, id);
                    }
                }
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    let index = Self::country_index(&att_slots, &def_slots);
                    self.keyed.set(&RowKey::new(id.to_string()), named);
                    self.out.born_closed(Birth { id, index, cells, children: Vec::new() });
                }
            }
        }

        let prev_live: Vec<(u64, i32)> = self.live_keys.keys().copied().collect();
        self.live_keys.retain(|key, _| current_live.contains_key(key));
        for &key in current_live.keys() {
            if !self.live_keys.contains_key(&key) {
                self.live_keys.insert(key, ());
            }
        }
        for gone in prev_live {
            let gone_key = tracked_key(LandBattleKey { combat: gone.0, start_hour: gone.1, result_only_hour: None });
            if !self.live_keys.contains_key(&gone)
                && !ended_this_hour.contains(&gone)
                && let Some(held) = self.tracked.get(&gone_key)
                && !held.ended
            {
                let mut cells = held.cells.clone();
                cells[RESULT] = Cell::Text(TextValue::NotRecorded(reason(ENDED_WITHOUT_RESULT)));
                if held.cells != cells {
                    let (born, id) = (held.born, held.id);
                    if let Some(held) = self.tracked.get_mut(&gone_key) {
                        held.cells = cells.clone();
                    }
                    self.out.amend(Amendment { index: Vec::new(), born, id, cells, children: Vec::new() });
                }
            }
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.ends_stale = true;
        self.rosters.clear();
        self.out.begin(hour);
        self.holding = Holding::default();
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
            && self.tracked.export(TRACKED, out, put_tracked)
            && self.live_keys.export(LIVE_KEYS, out, put_unit)
            && self.seen_ends.export(SEEN_ENDS, out, put_unit)
            && self.active_result_only.export(ACTIVE_RESULT_ONLY, out, put_unit)
            && self.counts.export(COUNTS, out, put_count)
            && self.rosters.export(ROSTERS, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::LOG, TRACKED, LIVE_KEYS, SEEN_ENDS, ACTIVE_RESULT_ONLY, COUNTS, ROSTERS])?;
        let bytes = handover::scalars(records, SCALARS, "the land battles log's loose fields are not one record")?;
        self.next_id = handover::read("land battles log's fields", bytes, |r| r.u64())?;
        self.told.import();
        self.out.import(handover::LOG, records)?;
        self.tracked.import(TRACKED, records, tracked_of)?;
        self.live_keys.import(LIVE_KEYS, records, unit_of)?;
        self.seen_ends.import(SEEN_ENDS, records, unit_of)?;
        self.active_result_only.import(ACTIVE_RESULT_ONLY, records, unit_of)?;
        self.counts.import(COUNTS, records, count_of)?;
        self.rosters.import(ROSTERS, records)?;
        self.ends_stale = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let log = self.out.changed(handover::LOG, out);
        let tracked = self.tracked.changed(TRACKED, out, put_tracked);
        let live_keys = self.live_keys.changed(LIVE_KEYS, out, put_unit);
        let seen_ends = self.seen_ends.changed(SEEN_ENDS, out, put_unit);
        let active_result_only = self.active_result_only.changed(ACTIVE_RESULT_ONLY, out, put_unit);
        let counts = self.counts.changed(COUNTS, out, put_count);
        let rosters = self.rosters.changed(ROSTERS, out);
        scalars && log && tracked && live_keys && seen_ends && active_result_only && counts && rosters
    }

    fn closed(&mut self, out: &mut dyn FnMut(i32, u64)) {
        self.out.closed(out);
    }

    fn shed(&mut self) {
        self.seen_ends.freeze_cold();
    }
}

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::log::{Amendment, Birth, LogOut, Occurrence};
use dataset::rows::reason;
use dataset::stream::Dark;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Facts, Instance, Kind, Names, Shape, Stream, StreamDataset};
use game_model::battle_link::LandBattleKey;
use replay_data::rows::{LandEquipmentLoss, TableId, TagHolderRow};
use widget_core::model::{Cell, RowKey};
use widget_core::{Bound, Fixed, Text, TextValue, Value};

use crate::division_log::{PlaceTables, resolve_place};
use crate::template;

pub const DATE: usize = 0;
pub const PLACE: usize = 1;
pub const ATTACKERS: usize = 2;
pub const DEFENDERS: usize = 3;
pub const ATTACKER_CASUALTIES: usize = 4;
pub const DEFENDER_CASUALTIES: usize = 5;
pub const ATTACKER_IC: usize = 6;
pub const DEFENDER_IC: usize = 7;
pub const ATTACKER_DIVISIONS: usize = 8;
pub const DEFENDER_DIVISIONS: usize = 9;
pub const RESULT: usize = 10;
pub const COUNTRY: usize = 11;
pub const BATTLE_KEY: usize = 12;

pub fn battle_key(occurrence: &Occurrence) -> Option<LandBattleKey> {
    occurrence.cells.get(BATTLE_KEY)?.key().and_then(|key| LandBattleKey::parse(key.as_str()))
}

pub const ONGOING: &str = "Ongoing";
pub const ATTACKER_WON: &str = "Attacker won";
pub const DEFENDER_WON: &str = "Defender won";
pub const LOSSES_SO_FAR: &str = "Losses counted so far; actual losses may be higher. The game counts a side's losses only as its divisions leave the battle.";
pub const IC_UNRECORDED: &str = "IC lost not recorded: a lost design has no recorded build cost, or the equipment lost was not read";
const CASUALTIES_NOT_RECORDED: &str = "Casualties were not recorded for this battle";
const DIVISIONS_NOT_RECORDED: &str = "Division count was not recorded for this battle";
const RESULT_NOT_RECORDED: &str = "Battle result not recorded";
const ENDED_WITHOUT_RESULT: &str = "Battle ended without a recorded result";
const SIDES_NOT_RECORDED: &str = "Participants on this side were not recorded";
const SIDES_PARTIAL: &str = "Some participants on this side were not recorded";

pub static BATTLES_LOG: Descriptor = Descriptor {
    name: "land.battles-log",
    version: 1,
    title: "Land battles",
    shape: Shape::Log,
    key: "One occurrence per land battle (combat, start_hour), born when first observed in LandBattles or LandBattleEnds and amended as casualties, sides, divisions and the outcome arrive",
    columns: &[
        ColumnSpec::new("date", CellKind::Value, "The game hour the battle started").label("Date"),
        ColumnSpec::new("place", CellKind::Text, "The province or state where the battle was fought, from recorded place tables and definitions").label("Place"),
        ColumnSpec::new("attackers", CellKind::Text, "Comma-separated holder slots of attacking countries; partial when some participants were not recorded").label("Attackers"),
        ColumnSpec::new("defenders", CellKind::Text, "Comma-separated holder slots of defending countries; partial when some participants were not recorded").label("Defenders"),
        ColumnSpec::new("attacker-casualties", CellKind::Value, "Attacker manpower casualties; a lower bound while the battle is ongoing").label("Attacker casualties"),
        ColumnSpec::new("defender-casualties", CellKind::Value, "Defender manpower casualties; a lower bound while the battle is ongoing").label("Defender casualties"),
        ColumnSpec::new("attacker-ic", CellKind::Value, "Attacker industrial capacity lost in equipment, five decimals; a lower bound while ongoing").label("Attacker IC").decimals(5),
        ColumnSpec::new("defender-ic", CellKind::Value, "Defender industrial capacity lost in equipment, five decimals; a lower bound while ongoing").label("Defender IC").decimals(5),
        ColumnSpec::new("attacker-divisions", CellKind::Value, "Attacker divisions in the battle").label("Attacker divisions"),
        ColumnSpec::new("defender-divisions", CellKind::Value, "Defender divisions in the battle").label("Defender divisions"),
        ColumnSpec::new("result", CellKind::Text, "Ongoing, Attacker won, Defender won, or not recorded with its reason").label("Result"),
        ColumnSpec::new("country", CellKind::Value, "Every participating country's holder slot known at birth: the column a view filters on").indexed(),
        ColumnSpec::new("battle-key", CellKind::Text, "Canonical land battle key identifying the recorded combat incarnation (land:<combat>:<start> or land:<combat>:<start>:<written> for result-only ends)"),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "An hour where TagHolders, LandBattles or LandBattleEnds is not complete, or that no session recorded, is dark and placed as a gap; live casualties and IC lost are lower bounds until LandBattleEnds records terminal losses; a battle open when a session ends keeps its last reading beside the placed gap",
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

const INPUTS: [Input; 12] = [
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
];

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &BATTLES_LOG,
    inputs: &INPUTS,
    kind: Kind::Log,
    seed: Seed::RunStart,
    open,
};

fn open(_: &Instance, facts: &Facts) -> Box<dyn Stream> {
    Box::new(BattlesLog::new(facts))
}

fn decode_end_key(key: u128) -> (u64, bool, i32) {
    ((key >> 33) as u64, ((key >> 32) & 1) == 1, key as u32 as i32)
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

#[derive(Clone, Debug)]
struct Tracked {
    born: i32,
    id: u64,
    cells: Vec<Cell>,
    ended: bool,
}

pub struct BattlesLog {
    out: LogOut,
    holding: Holding,
    names: Arc<Names>,
    definitions: Arc<Definitions>,
    fields: Fields,
    next_id: u64,
    tracked: HashMap<LandBattleKey, Tracked>,
    live_keys: BTreeSet<(u64, i32)>,
    seen_ends: HashSet<(u64, i32)>,
    active_result_only: HashSet<(u64, i32)>,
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
            tracked: HashMap::new(),
            live_keys: BTreeSet::new(),
            seen_ends: HashSet::new(),
            active_result_only: HashSet::new(),
        }
    }

    fn reset(&mut self) {
        self.holding = Holding::default();
        self.next_id = 0;
        self.tracked.clear();
        self.live_keys.clear();
        self.seen_ends.clear();
        self.active_result_only.clear();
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
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.reset();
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

        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if !battles.complete() {
            self.out.dark(Dark::Blind(Arc::from(battles.refusal(TableId::LandBattles))));
            return;
        }
        if !ends.complete() {
            self.out.dark(Dark::Blind(Arc::from(ends.refusal(TableId::LandBattleEnds))));
            return;
        }
        self.out.lit();

        let mut current_live: BTreeMap<(u64, i32), u32> = BTreeMap::new();
        for (row, key) in battles.rows() {
            let combat = key as u64;
            let start = battles.number(self.fields.battle_start, row).and_then(|v| i32::try_from(v).ok()).unwrap_or(at.hour);
            current_live.insert((combat, start), row);
        }

        let mut new_ends: BTreeMap<(u64, bool, i32), u32> = BTreeMap::new();
        let mut current_result_only: HashSet<(u64, i32)> = HashSet::new();
        for (row, key) in ends.rows() {
            let (combat, result_only, start) = decode_end_key(key);
            if result_only {
                current_result_only.insert((combat, start));
                if !self.active_result_only.contains(&(combat, start)) {
                    new_ends.insert((combat, true, start), row);
                }
            } else if !self.seen_ends.contains(&(combat, start)) {
                new_ends.insert((combat, false, start), row);
            }
        }
        self.active_result_only = current_result_only;

        let ended_this_hour: HashSet<(u64, i32)> = new_ends
            .keys()
            .filter(|&&(_, result_only, _)| !result_only)
            .map(|&(combat, _, start)| (combat, start))
            .collect();
        for (&(combat, start), &row) in &current_live {
            if ended_this_hour.contains(&(combat, start)) {
                continue;
            }
            let combat_row = combats.complete().then(|| combats.find(u128::from(combat))).flatten();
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
            let place = resolve_place(province, &place_tables, &self.names, &self.definitions);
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

            let battle_key = LandBattleKey { combat, start_hour: start, result_only_hour: None };
            let cells = vec![
                Cell::Int(i64::from(start)),
                Cell::Text(place),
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
            ];

            match self.tracked.get_mut(&battle_key) {
                Some(held) => {
                    if !held.ended && held.cells != cells {
                        held.cells = cells.clone();
                        self.out.amend(Amendment { index: Vec::new(), born: held.born, id: held.id, cells, children: Vec::new() });
                    }
                }
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    let index = Self::country_index(&att_slots, &def_slots);
                    self.out.born(Birth { id, index, cells: cells.clone(), children: Vec::new() });
                    self.tracked.insert(battle_key, Tracked { born: at.hour, id, cells, ended: false });
                }
            }
        }

        for ((combat, result_only, start), row) in new_ends {
            if !result_only {
                self.seen_ends.insert((combat, start));
            }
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
            let place = resolve_place(province, &place_tables, &self.names, &self.definitions);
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
            let div_a = ends.number(self.fields.end_peak_a, row).and_then(|v| u32::try_from(v).ok());
            let div_d = ends.number(self.fields.end_peak_d, row).and_then(|v| u32::try_from(v).ok());

            let battle_key = LandBattleKey {
                combat,
                start_hour: start,
                result_only_hour: result_only.then_some(at.hour),
            };
            let cells = vec![
                Cell::Int(i64::from(start)),
                Cell::Text(place),
                slots_cell(&att_slots, att_unk),
                slots_cell(&def_slots, def_unk),
                casualties_cell(cas_a, cas_a_so_far),
                casualties_cell(cas_d, cas_d_so_far),
                ic_cell(ic_a, false),
                ic_cell(ic_d, false),
                divisions_cell(div_a),
                divisions_cell(div_d),
                Cell::Text(result_text),
                Cell::Empty,
                Cell::Key(RowKey::new(battle_key.encode())),
            ];

            match self.tracked.get_mut(&battle_key) {
                Some(held) => {
                    held.ended = true;
                    if held.cells != cells {
                        held.cells = cells.clone();
                        self.out.amend(Amendment { index: Vec::new(), born: held.born, id: held.id, cells, children: Vec::new() });
                    }
                }
                None => {
                    let id = self.next_id;
                    self.next_id += 1;
                    let index = Self::country_index(&att_slots, &def_slots);
                    self.out.born(Birth { id, index, cells: cells.clone(), children: Vec::new() });
                    self.tracked.insert(battle_key, Tracked { born: at.hour, id, cells, ended: true });
                }
            }
        }

        let prev_live = std::mem::replace(&mut self.live_keys, current_live.keys().copied().collect());
        for gone in prev_live {
            let gone_key = LandBattleKey { combat: gone.0, start_hour: gone.1, result_only_hour: None };
            if !self.live_keys.contains(&gone)
                && !ended_this_hour.contains(&gone)
                && let Some(held) = self.tracked.get_mut(&gone_key)
                && !held.ended
            {
                let mut cells = held.cells.clone();
                cells[RESULT] = Cell::Text(TextValue::NotRecorded(reason(ENDED_WITHOUT_RESULT)));
                if held.cells != cells {
                    held.cells = cells.clone();
                    self.out.amend(Amendment { index: Vec::new(), born: held.born, id: held.id, cells, children: Vec::new() });
                }
            }
        }
    }

    fn gap(&mut self, hour: i32, why: &str) {
        self.out.begin(hour);
        self.reset();
        self.out.dark(Dark::Gap(Arc::from(why)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out)
    }
}

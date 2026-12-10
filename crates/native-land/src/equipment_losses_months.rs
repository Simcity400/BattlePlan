use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Hour, In, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey};
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, ParamSpec, Shape, State};
use game_model::calendar::month_index;
use replay_data::rows::{COMBAT_LOG_VARIANT_TYPE, TableId};
use widget_data::{Fixed, Value};

use crate::losses_month_totals::{ARMY_INPUTS, Armies, Carried, Id, MONTH, NAME, PART, Rows, SLOT, WHOLE_MONTH, equipment_type_key, unclassified_key, whole_month_key};
use crate::losses_months::month_last_hour;
use crate::template;

pub const AMOUNT: ColumnSpec = ColumnSpec::new(
    "amount",
    CellKind::Value,
    "Equipment the part counts in the month in the chosen ledger across the country's surviving armies, as the game's combat log held it at the month's last hour, or at the last hour the log held the month when its last hour was not read in full, at the recorded five decimals; the month in progress reads at the hour; on a row with an empty part, zero for a month the log held with nothing in the ledger, or not recorded when the month could not be read",
)
.label("Equipment")
.unit("Items")
.decimals(5);

pub const COLUMNS: [ColumnSpec; 5] = [SLOT, MONTH, PART, NAME, AMOUNT];

pub const LEDGER: ParamSpec = ParamSpec {
    name: "ledger",
    choices: &["combat", "attrition", "recovered", "enemy"],
    default: "combat",
    meaning: "The combat log ledger: equipment lost in combat, lost to attrition (its three channels added), recovered, or the enemy's equipment losses the armies dealt",
};

pub const STACK: ParamSpec = ParamSpec {
    name: "stack",
    choices: &["type", "army-group"],
    default: "type",
    meaning: "Whether a month's equipment is split by equipment type or by the army group each army belonged to at the hour the month's figure was read",
};

pub static EQUIPMENT_LOSSES_MONTHS: Descriptor = Descriptor {
    name: "land.equipment-losses-months",
    version: 1,
    title: "Army equipment ledgers of each month the recording has seen",
    shape: Shape::Table,
    key: "s<slot>/m<month>/<part>: one row per holder slot, calendar month its armies' combat logs have held in the branch, and stack part; s<slot>/m<month>/ (an empty part) for a month with nothing in the ledger or a month that could not be read",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[LEDGER, STACK],
    missing: "The hour is refused while TagHolders, CountryLinks, OrdersGroups, CombatLogGroups or CombatLogMonths is not complete, and for the own ledgers while CombatLogEquipment, CombatLogDropped or SliceReads is not, for the enemy ledger while CombatLogEnemyEquipment is not; a month is not recorded, with its reason, while its country's equipment was not read yet, was written after the country's latest read, or its rows were not kept, or while a kept amount was not recorded; a design whose equipment type the recording does not resolve is counted as unclassified; a month keeps the figure the log held at its last hour, or at the last hour the log held it when its last hour was not read in full, after the game drops the month; months before the branch began, and months the log held only in a gap, are not listed",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &EQUIPMENT_LOSSES_MONTHS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        ARMY_INPUTS[0],
        ARMY_INPUTS[1],
        ARMY_INPUTS[2],
        Input { table: TableId::CombatLogMonths, columns: &["date"], keyed: false },
        Input { table: TableId::CombatLogEquipment, columns: &["date", "amount_raw"], keyed: false },
        Input { table: TableId::CombatLogDropped, columns: &["date", "amount"], keyed: false },
        Input { table: TableId::CombatLogEnemyEquipment, columns: &["variant", "amount_raw"], keyed: false },
        Input { table: TableId::SliceReads, columns: &["sample_hour"], keyed: false },
        Input { table: TableId::VariantDefinitions, columns: &["equipment_token"], keyed: true },
        Input { table: TableId::LexicalTokens, columns: &["literal"], keyed: true },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |instance, facts| {
        let ledger = match instance.params.get(LEDGER.name) {
            Some("attrition") => Ledger::Attrition,
            Some("recovered") => Ledger::Recovered,
            Some("enemy") => Ledger::Enemy,
            _ => Ledger::Combat,
        };
        fold::lent(EquipmentMonths::new(facts, ledger, instance.params.get(STACK.name) == Some("army-group")), facts, DATASET.inputs)
    },
};

pub const ENEMY_KIND: u8 = 5;
const DECIMALS: u8 = 5;
const NO_READ_YET: &str = "Combat Log equipment months of a country not read yet are unknown";
const AFTER_READ: &str = "Combat Log equipment months written after their country's latest read are unknown";
const UNWITNESSED: &str = "Combat Log equipment months whose rows the recording did not keep are unknown";
const AMOUNT_UNRECORDED: &str = "A Combat Log equipment amount was not recorded";
const UNCLASSIFIED: u64 = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ledger {
    Combat,
    Attrition,
    Recovered,
    Enemy,
}

impl Ledger {
    fn holds(self, kind: u8) -> bool {
        match self {
            Ledger::Combat => kind == 0,
            Ledger::Attrition => (1..=3).contains(&kind),
            Ledger::Recovered => kind == 4,
            Ledger::Enemy => kind == ENEMY_KIND,
        }
    }
}

type Array = (u32, u32, u8);

fn type_code(archetype: &str) -> u64 {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for &byte in archetype.as_bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
    }
    if hash == UNCLASSIFIED || hash >= WHOLE_MONTH { 1 } else { hash }
}

#[derive(Default)]
struct Rollup {
    recorded: HashSet<(u32, i32)>,
    unknown: HashMap<(u32, i32), &'static str>,
    sums: HashMap<Id, i128>,
    parts: HashMap<u64, (String, NameKey)>,
}

impl Rollup {
    fn add_with(&mut self, slot: u32, month: i32, code: u64, amount: Option<i64>, make_part: impl FnOnce() -> (String, NameKey)) {
        let Some(amount) = amount else {
            self.unknown.entry((slot, month)).or_insert(AMOUNT_UNRECORDED);
            return;
        };
        if let Some(total) = self.sums.get_mut(&(slot, month, code)) {
            *total += i128::from(amount);
            return;
        }
        self.recorded.insert((slot, month));
        self.sums.insert((slot, month, code), i128::from(amount));
        self.parts.entry(code).or_insert_with(make_part);
    }

    fn add_sum_with(&mut self, slot: u32, month: i32, code: u64, sum: i128, any_none: bool, make_part: impl FnOnce() -> (String, NameKey)) {
        if any_none {
            self.unknown.entry((slot, month)).or_insert(AMOUNT_UNRECORDED);
            return;
        }
        if let Some(total) = self.sums.get_mut(&(slot, month, code)) {
            *total += sum;
            return;
        }
        self.recorded.insert((slot, month));
        self.sums.insert((slot, month, code), sum);
        self.parts.entry(code).or_insert_with(make_part);
    }

    fn rows(self) -> Rows {
        let mut rows = BTreeMap::new();
        for (&(slot, month), why) in &self.unknown {
            rows.insert((slot, month, WHOLE_MONTH), (String::new(), whole_month_key(), Value::NotRecorded(reason(why))));
        }
        let mut has_part: HashSet<(u32, i32)> = HashSet::with_capacity(self.recorded.len());
        for ((slot, month, part), sum) in self.sums {
            if self.unknown.contains_key(&(slot, month)) {
                continue;
            }
            has_part.insert((slot, month));
            let (text, name) = self.parts[&part].clone();
            let amount = Fixed::new(sum, DECIMALS).map_or_else(|_| Value::NotRecorded(reason(AMOUNT_UNRECORDED)), Value::known);
            rows.insert((slot, month, part), (text, name, amount));
        }
        for &(slot, month) in &self.recorded {
            if !self.unknown.contains_key(&(slot, month)) && !has_part.contains(&(slot, month)) {
                rows.insert((slot, month, WHOLE_MONTH), (String::new(), whole_month_key(), Value::known(Fixed::ZERO)));
            }
        }
        rows
    }
}

fn input_changed_for(input: &In<'_>, ledger: Ledger, kind_of: impl Fn(u128) -> u8) -> bool {
    input.whole
        || input.moved
        || input.deleted().iter().any(|&(_, k)| ledger.holds(kind_of(k)))
        || input.touched().into_iter().any(|(_, k)| ledger.holds(kind_of(k)))
}

fn own_subkey(k: u128) -> u64 {
    ((k as u64) & 0xFFFF_FFFF_FFFF) | (((k >> 120) as u64) << 48)
}

fn upsert_own_entry(
    map: &mut HashMap<(u32, u32, u8, i32), HashMap<u64, Option<i64>>>,
    dates_by_arr: &HashMap<(u32, u32, u8), Vec<i32>>,
    arr: (u32, u32, u8),
    date: i32,
    subkey: u64,
    amount: Option<i64>,
) -> (bool, Option<i32>) {
    let dk = (arr.0, arr.1, arr.2, date);
    let entries = map.entry(dk).or_default();
    if let Some(prev) = entries.get_mut(&subkey) {
        let changed = *prev != amount;
        *prev = amount;
        return (changed, None);
    }
    entries.insert(subkey, amount);
    let mut old_date = None;
    if let Some(dates) = dates_by_arr.get(&arr) {
        for &d in dates {
            if d == date {
                continue;
            }
            let odk = (arr.0, arr.1, arr.2, d);
            if let Some(oentries) = map.get_mut(&odk)
                && oentries.remove(&subkey).is_some()
            {
                if oentries.is_empty() {
                    map.remove(&odk);
                }
                old_date = Some(d);
                break;
            }
        }
    }
    (true, old_date)
}

fn remove_own_entry(
    map: &mut HashMap<(u32, u32, u8, i32), HashMap<u64, Option<i64>>>,
    dates_by_arr: &HashMap<(u32, u32, u8), Vec<i32>>,
    arr: (u32, u32, u8),
    subkey: u64,
) -> Option<i32> {
    let dates = dates_by_arr.get(&arr)?;
    for &d in dates {
        let dk = (arr.0, arr.1, arr.2, d);
        if let Some(entries) = map.get_mut(&dk)
            && entries.remove(&subkey).is_some()
        {
            if entries.is_empty() {
                map.remove(&dk);
            }
            return Some(d);
        }
    }
    None
}

pub struct EquipmentMonths {
    definitions: Arc<Definitions>,
    ledger: Ledger,
    by_group: bool,
    carried: Carried,
    armies: Armies,
    type_cache: HashMap<u64, (u64, String, NameKey)>,
    cached_tokens: HashSet<u32>,
    stale: bool,
    refused: bool,
    synced: bool,
    last_hour: Option<i32>,
    prev_active: HashMap<(u32, u32), (u32, u64)>,
    unmatched_header_cgs: HashSet<(u32, u32)>,
    reads_map: HashMap<u32, i32>,
    open_enemy_headers: HashMap<(u32, u32, u32), (u32, i32, u64, u64)>,
    open_enemy_by_group: HashMap<(u32, i32), Vec<(u32, u32, u32)>>,
    open_enemy: HashMap<(u32, u32, u32), Vec<(u32, Option<u64>, Option<i64>)>>,
    orphan_enemy_hks: HashSet<(u32, u32, u32)>,
    open_own_headers: HashMap<(u32, u32, u8, u32), (i32, u32, i32, u64, u64)>,
    open_own_by_group: HashMap<(u32, i32), Vec<(u32, u32, u8, u32)>>,
    open_dates: HashMap<(u32, u32, u8, i32), u32>,
    open_dates_by_arr: HashMap<(u32, u32, u8), Vec<i32>>,
    all_header_dates: HashMap<Array, HashMap<u32, i32>>,
    open_listed: HashMap<(u32, u32, u8, i32), HashMap<u64, Option<i64>>>,
    open_dropped: HashMap<(u32, u32, u8, i32), HashMap<u64, Option<i64>>>,
    orphan_own_dates: HashSet<(u32, u32, u8, i32)>,
    header_date: usize,
    listed_cols: [usize; 2],
    dropped_cols: [usize; 2],
    enemy_cols: [usize; 2],
    read_hour: usize,
    equipment_token: usize,
    literal: usize,
}

fn resolve_type_part<'a>(
    definitions: &Definitions,
    equipment_token: usize,
    literal: usize,
    variants: &In<'_>,
    lexical: &In<'_>,
    variant: u64,
    cache: &'a mut HashMap<u64, (u64, String, NameKey)>,
    cached_tokens: &mut HashSet<u32>,
) -> &'a (u64, String, NameKey) {
    cache.entry(variant).or_insert_with(|| {
        let mut archetype = || -> Result<String, String> {
            if !variants.complete() {
                return Err(variants.refusal(TableId::VariantDefinitions));
            }
            let token = variants
                .find(u128::from(variant))
                .and_then(|row| variants.number(equipment_token, row))
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| format!("Equipment design {variant} is not defined at this hour"))?;
            cached_tokens.insert(token);
            let spelling = template::literal(lexical, literal, token)?;
            definitions.equipment_archetype(&spelling)?.ok_or_else(|| format!("Equipment {spelling} names no equipment type"))
        };
        match archetype() {
            Ok(archetype) => (type_code(&archetype), format!("t:{archetype}"), equipment_type_key(&archetype)),
            Err(why) => (UNCLASSIFIED, "unclassified".to_owned(), unclassified_key(&why)),
        }
    })
}

impl EquipmentMonths {
    pub fn new(facts: &Facts, ledger: Ledger, by_group: bool) -> Self {
        Self {
            definitions: Arc::clone(&facts.definitions),
            ledger,
            by_group,
            carried: Carried::new(Arc::clone(&facts.names), &COLUMNS),
            armies: Armies::new(),
            type_cache: HashMap::new(),
            cached_tokens: HashSet::new(),
            stale: true,
            refused: false,
            synced: false,
            last_hour: None,
            prev_active: HashMap::new(),
            unmatched_header_cgs: HashSet::new(),
            reads_map: HashMap::new(),
            open_enemy_headers: HashMap::new(),
            open_enemy_by_group: HashMap::new(),
            open_enemy: HashMap::new(),
            orphan_enemy_hks: HashSet::new(),
            open_own_headers: HashMap::new(),
            open_own_by_group: HashMap::new(),
            open_dates: HashMap::new(),
            open_dates_by_arr: HashMap::new(),
            all_header_dates: HashMap::new(),
            open_listed: HashMap::new(),
            open_dropped: HashMap::new(),
            orphan_own_dates: HashSet::new(),
            header_date: fold::column(TableId::CombatLogMonths, "date"),
            listed_cols: ["date", "amount_raw"].map(|c| fold::column(TableId::CombatLogEquipment, c)),
            dropped_cols: ["date", "amount"].map(|c| fold::column(TableId::CombatLogDropped, c)),
            enemy_cols: ["variant", "amount_raw"].map(|c| fold::column(TableId::CombatLogEnemyEquipment, c)),
            read_hour: fold::column(TableId::SliceReads, "sample_hour"),
            equipment_token: fold::column(TableId::VariantDefinitions, "equipment_token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
        }
    }

    fn clear_open(&mut self) {
        self.synced = false;
        self.prev_active.clear();
        self.unmatched_header_cgs.clear();
        self.reads_map.clear();
        self.open_enemy_headers.clear();
        self.open_enemy_by_group.clear();
        self.open_enemy.clear();
        self.orphan_enemy_hks.clear();
        self.open_own_headers.clear();
        self.open_own_by_group.clear();
        self.open_dates.clear();
        self.open_dates_by_arr.clear();
        self.all_header_dates.clear();
        self.open_listed.clear();
        self.open_dropped.clear();
        self.orphan_own_dates.clear();
    }

    fn refuse(&mut self, why: &str) {
        self.armies.clear();
        self.type_cache.clear();
        self.cached_tokens.clear();
        self.clear_open();
        self.stale = true;
        self.refused = true;
        self.carried.refuse(Some(why));
    }

    fn dec_open_date(&mut self, dk: (u32, u32, u8, i32)) -> bool {
        if let Some(count) = self.open_dates.get_mut(&dk) {
            if *count <= 1 {
                self.open_dates.remove(&dk);
                let arr = (dk.0, dk.1, dk.2);
                if let Some(dates) = self.open_dates_by_arr.get_mut(&arr) {
                    if let Some(pos) = dates.iter().position(|&d| d == dk.3) {
                        dates.swap_remove(pos);
                    }
                    if dates.is_empty() {
                        self.open_dates_by_arr.remove(&arr);
                    }
                }
                return true;
            }
            *count -= 1;
        }
        false
    }

    fn inc_open_date(&mut self, dk: (u32, u32, u8, i32)) -> bool {
        let count = self.open_dates.entry(dk).or_insert(0);
        *count += 1;
        if *count == 1 {
            self.open_dates_by_arr.entry((dk.0, dk.1, dk.2)).or_default().push(dk.3);
            true
        } else {
            false
        }
    }

    fn add_enemy_header(&mut self, hk: (u32, u32, u32), slot: u32, month: i32, handle: u64) -> Option<(u32, i32)> {
        let army_group = if self.by_group { self.armies.group_of(handle) } else { 0 };
        let prev = self.open_enemy_headers.insert(hk, (slot, month, handle, army_group));
        match prev {
            None => {
                self.open_enemy_by_group.entry((slot, month)).or_default().push(hk);
                None
            }
            Some((old_slot, old_month, _, _)) => {
                if (old_slot, old_month) != (slot, month) {
                    if let Some(vec) = self.open_enemy_by_group.get_mut(&(old_slot, old_month)) {
                        if let Some(pos) = vec.iter().position(|&k| k == hk) {
                            vec.swap_remove(pos);
                        }
                        if vec.is_empty() {
                            self.open_enemy_by_group.remove(&(old_slot, old_month));
                        }
                    }
                    self.open_enemy_by_group.entry((slot, month)).or_default().push(hk);
                }
                Some((old_slot, old_month))
            }
        }
    }

    fn remove_enemy_header(&mut self, hk: (u32, u32, u32)) -> Option<(u32, i32)> {
        let (slot, month, _, _) = self.open_enemy_headers.remove(&hk)?;
        if let Some(vec) = self.open_enemy_by_group.get_mut(&(slot, month)) {
            if let Some(pos) = vec.iter().position(|&k| k == hk) {
                vec.swap_remove(pos);
            }
            if vec.is_empty() {
                self.open_enemy_by_group.remove(&(slot, month));
            }
        }
        self.open_enemy.remove(&hk);
        Some((slot, month))
    }

    fn add_own_header(&mut self, hk: (u32, u32, u8, u32), date: i32, slot: u32, month: i32, handle: u64) -> bool {
        let army_group = if self.by_group { self.armies.group_of(handle) } else { 0 };
        self.open_own_headers.insert(hk, (date, slot, month, handle, army_group));
        self.open_own_by_group.entry((slot, month)).or_default().push(hk);
        self.inc_open_date((hk.0, hk.1, hk.2, date))
    }

    fn remove_own_header(&mut self, hk: (u32, u32, u8, u32)) -> Option<(i32, u32, i32, bool)> {
        let (old_date, slot, month, _, _) = self.open_own_headers.remove(&hk)?;
        if let Some(vec) = self.open_own_by_group.get_mut(&(slot, month)) {
            if let Some(pos) = vec.iter().position(|&k| k == hk) {
                vec.swap_remove(pos);
            }
            if vec.is_empty() {
                self.open_own_by_group.remove(&(slot, month));
            }
        }
        let date_gone = self.dec_open_date((hk.0, hk.1, hk.2, old_date));
        Some((old_date, slot, month, date_gone))
    }

    fn apply_active_delta(
        &mut self,
        active: &HashMap<(u32, u32), (u32, u64)>,
        orders: &In<'_>,
        group_changed: bool,
        dirty_groups: &mut HashSet<(u32, i32)>,
        full_publish: &mut bool,
    ) -> bool {
        let mut changed_handles: HashMap<(u32, u32), u64> = HashMap::new();
        for (&cg, &(new_slot, new_handle)) in active {
            match self.prev_active.get(&cg) {
                None => {
                    if self.unmatched_header_cgs.contains(&cg) {
                        return false;
                    }
                }
                Some(&(old_slot, old_handle)) => {
                    if old_slot != new_slot {
                        return false;
                    }
                    if old_handle != new_handle {
                        changed_handles.insert(cg, new_handle);
                    }
                }
            }
        }
        let mut removed_cgs: HashSet<(u32, u32)> = HashSet::new();
        for &cg in self.prev_active.keys() {
            if !active.contains_key(&cg) {
                removed_cgs.insert(cg);
                self.unmatched_header_cgs.insert(cg);
            }
        }
        if !removed_cgs.is_empty() {
            if self.ledger == Ledger::Enemy {
                let to_remove: Vec<(u32, u32, u32)> = self
                    .open_enemy_headers
                    .keys()
                    .copied()
                    .filter(|&(c, g, _)| removed_cgs.contains(&(c, g)))
                    .collect();
                for hk in to_remove {
                    if let Some((slot, month)) = self.remove_enemy_header(hk) {
                        dirty_groups.insert((slot, month));
                    }
                }
            } else {
                let to_remove: Vec<(u32, u32, u8, u32)> = self
                    .open_own_headers
                    .keys()
                    .copied()
                    .filter(|&(c, g, _, _)| removed_cgs.contains(&(c, g)))
                    .collect();
                for hk in to_remove {
                    if let Some((old_date, slot, month, date_gone)) = self.remove_own_header(hk) {
                        dirty_groups.insert((slot, month));
                        if date_gone {
                            let dk = (hk.0, hk.1, hk.2, old_date);
                            self.open_listed.remove(&dk);
                            self.open_dropped.remove(&dk);
                        }
                    }
                }
            }
        }
        if !changed_handles.is_empty() {
            let by_group = self.by_group;
            let armies = &self.armies;
            if self.ledger == Ledger::Enemy {
                for (&(c, g, _), &mut (slot, month, ref mut handle, ref mut ag)) in &mut self.open_enemy_headers {
                    if let Some(&new_handle) = changed_handles.get(&(c, g)) {
                        *handle = new_handle;
                        if by_group {
                            let new_ag = armies.group_of(new_handle);
                            if *ag != new_ag {
                                *ag = new_ag;
                                dirty_groups.insert((slot, month));
                            }
                        }
                    }
                }
            } else {
                for (&(c, g, _, _), &mut (_, slot, month, ref mut handle, ref mut ag)) in &mut self.open_own_headers {
                    if let Some(&new_handle) = changed_handles.get(&(c, g)) {
                        *handle = new_handle;
                        if by_group {
                            let new_ag = armies.group_of(new_handle);
                            if *ag != new_ag {
                                *ag = new_ag;
                                dirty_groups.insert((slot, month));
                            }
                        }
                    }
                }
            }
        }
        self.prev_active = active.clone();
        if self.by_group && group_changed {
            if orders.whole || orders.moved {
                *full_publish = true;
                let armies = &self.armies;
                if self.ledger == Ledger::Enemy {
                    for &mut (_, _, handle, ref mut ag) in self.open_enemy_headers.values_mut() {
                        *ag = armies.group_of(handle);
                    }
                } else {
                    for &mut (_, _, _, handle, ref mut ag) in self.open_own_headers.values_mut() {
                        *ag = armies.group_of(handle);
                    }
                }
            } else {
                let mut touched_orders: HashSet<u64> = HashSet::new();
                for &(_, k) in orders.deleted() {
                    touched_orders.insert(k as u64);
                }
                for (_, k) in orders.touched() {
                    touched_orders.insert(k as u64);
                }
                let armies = &self.armies;
                if self.ledger == Ledger::Enemy {
                    for &mut (slot, month, handle, ref mut ag) in self.open_enemy_headers.values_mut() {
                        let new_ag = armies.group_of(handle);
                        if *ag != new_ag || touched_orders.contains(&new_ag) {
                            *ag = new_ag;
                            dirty_groups.insert((slot, month));
                        }
                    }
                } else {
                    for &mut (_, slot, month, handle, ref mut ag) in self.open_own_headers.values_mut() {
                        let new_ag = armies.group_of(handle);
                        if *ag != new_ag || touched_orders.contains(&new_ag) {
                            *ag = new_ag;
                            dirty_groups.insert((slot, month));
                        }
                    }
                }
            }
        }
        true
    }

    fn sync_open(
        &mut self,
        active: &HashMap<(u32, u32), (u32, u64)>,
        headers: &In<'_>,
        listed: &In<'_>,
        dropped: &In<'_>,
        enemy: &In<'_>,
        reads: &In<'_>,
    ) {
        self.clear_open();
        self.prev_active = active.clone();
        let ledger = self.ledger;
        if ledger == Ledger::Enemy {
            for (row, k) in headers.rows() {
                let kind = (k >> 32) as u8;
                if kind != ENEMY_KIND {
                    continue;
                }
                let country = (k >> 72) as u32;
                let group = (k >> 40) as u32;
                let Some(&(slot, handle)) = active.get(&(country, group)) else {
                    self.unmatched_header_cgs.insert((country, group));
                    continue;
                };
                let Some(date) = headers.number(self.header_date, row).and_then(|v| i32::try_from(v).ok()) else { continue };
                let month = month_index(date);
                if self.carried.is_frozen((slot, month)) {
                    continue;
                }
                let ordinal = k as u32;
                self.add_enemy_header((country, group, ordinal), slot, month, handle);
            }
            if !self.open_enemy_headers.is_empty() {
                for (row, k) in enemy.rows() {
                    let hk = ((k >> 96) as u32, (k >> 64) as u32, (k >> 32) as u32);
                    if !self.open_enemy_headers.contains_key(&hk) {
                        continue;
                    }
                    let variant = enemy.number(self.enemy_cols[0], row).and_then(|v| u64::try_from(v).ok());
                    let amount = enemy.number(self.enemy_cols[1], row);
                    self.open_enemy.entry(hk).or_default().push((k as u32, variant, amount));
                }
            }
            self.synced = true;
            return;
        }

        let equipment_table = TableId::CombatLogEquipment.index() as u32;
        for (row, k) in reads.rows() {
            if (k >> 32) as u32 == equipment_table
                && let Some(sample) = reads.number(self.read_hour, row).and_then(|v| i32::try_from(v).ok())
            {
                self.reads_map.insert(k as u32, sample);
            }
        }
        for (row, k) in headers.rows() {
            let kind = (k >> 32) as u8;
            if kind == ENEMY_KIND || !ledger.holds(kind) {
                continue;
            }
            let country = (k >> 72) as u32;
            let group = (k >> 40) as u32;
            let ordinal = k as u32;
            let date = headers.number(self.header_date, row).and_then(|v| i32::try_from(v).ok());
            if let Some(d) = date {
                self.all_header_dates.entry((country, group, kind)).or_default().insert(ordinal, d);
            }
            let Some(&(slot, handle)) = active.get(&(country, group)) else {
                self.unmatched_header_cgs.insert((country, group));
                continue;
            };
            let Some(date) = date else { continue };
            let month = month_index(date);
            if self.carried.is_frozen((slot, month)) {
                continue;
            }
            self.add_own_header((country, group, kind, ordinal), date, slot, month, handle);
        }
        if !self.open_dates.is_empty() {
            for (row, k) in listed.rows() {
                let kind = (k >> 48) as u8;
                if !ledger.holds(kind) {
                    continue;
                }
                let Some(date) = listed.number(self.listed_cols[0], row).and_then(|v| i32::try_from(v).ok()) else { continue };
                let dk = ((k >> 88) as u32, (k >> 56) as u32, kind, date);
                if !self.open_dates.contains_key(&dk) {
                    continue;
                }
                let amount = listed.number(self.listed_cols[1], row);
                self.open_listed.entry(dk).or_default().insert(own_subkey(k), amount);
            }
            for (row, k) in dropped.rows() {
                let kind = (k >> 48) as u8;
                if !ledger.holds(kind) {
                    continue;
                }
                let Some(date) = dropped.number(self.dropped_cols[0], row).and_then(|v| i32::try_from(v).ok()) else { continue };
                let dk = ((k >> 88) as u32, (k >> 56) as u32, kind, date);
                if !self.open_dates.contains_key(&dk) {
                    continue;
                }
                let amount = dropped.number(self.dropped_cols[1], row);
                self.open_dropped.entry(dk).or_default().insert(own_subkey(k), amount);
            }
        }
        self.synced = true;
    }

    fn apply_delta_open(
        &mut self,
        active: &HashMap<(u32, u32), (u32, u64)>,
        headers: &In<'_>,
        listed: &In<'_>,
        dropped: &In<'_>,
        enemy: &In<'_>,
        reads: &In<'_>,
        dirty_groups: &mut HashSet<(u32, i32)>,
    ) -> bool {
        let ledger = self.ledger;
        if ledger == Ledger::Enemy {
            let mut need_resync = false;
            for &(_, k) in headers.deleted() {
                if (k >> 32) as u8 != ENEMY_KIND {
                    continue;
                }
                let hk = ((k >> 72) as u32, (k >> 40) as u32, k as u32);
                if let Some((slot, month)) = self.remove_enemy_header(hk) {
                    dirty_groups.insert((slot, month));
                }
            }
            for (row, k) in headers.touched() {
                if (k >> 32) as u8 != ENEMY_KIND {
                    continue;
                }
                let hk = ((k >> 72) as u32, (k >> 40) as u32, k as u32);
                let active_entry = active.get(&(hk.0, hk.1)).copied();
                if active_entry.is_none() {
                    self.unmatched_header_cgs.insert((hk.0, hk.1));
                }
                let next = headers
                    .number(self.header_date, row)
                    .and_then(|v| i32::try_from(v).ok())
                    .and_then(|date| {
                        let (slot, handle) = active_entry?;
                        let month = month_index(date);
                        (!self.carried.is_frozen((slot, month))).then_some((slot, month, handle))
                    });
                match next {
                    Some((slot, month, handle)) => {
                        dirty_groups.insert((slot, month));
                        match self.add_enemy_header(hk, slot, month, handle) {
                            None => {
                                if self.orphan_enemy_hks.remove(&hk) {
                                    need_resync = true;
                                }
                            }
                            Some((old_slot, old_month)) => {
                                dirty_groups.insert((old_slot, old_month));
                            }
                        }
                    }
                    None => {
                        if let Some((slot, month)) = self.remove_enemy_header(hk) {
                            dirty_groups.insert((slot, month));
                        }
                    }
                }
            }
            if need_resync {
                return false;
            }
            for &(_, k) in enemy.deleted() {
                let hk = ((k >> 96) as u32, (k >> 64) as u32, (k >> 32) as u32);
                let entry_id = k as u32;
                if let Some(vec) = self.open_enemy.get_mut(&hk)
                    && let Some(pos) = vec.iter().position(|&(id, _, _)| id == entry_id)
                {
                    vec.swap_remove(pos);
                    if vec.is_empty() {
                        self.open_enemy.remove(&hk);
                    }
                    if let Some(&(slot, month, _, _)) = self.open_enemy_headers.get(&hk) {
                        dirty_groups.insert((slot, month));
                    }
                }
            }
            for (row, k) in enemy.touched() {
                let hk = ((k >> 96) as u32, (k >> 64) as u32, (k >> 32) as u32);
                let entry_id = k as u32;
                if let Some(&(slot, month, _, _)) = self.open_enemy_headers.get(&hk) {
                    let variant = enemy.number(self.enemy_cols[0], row).and_then(|v| u64::try_from(v).ok());
                    let amount = enemy.number(self.enemy_cols[1], row);
                    let vec = self.open_enemy.entry(hk).or_default();
                    if let Some(item) = vec.iter_mut().find(|(id, _, _)| *id == entry_id) {
                        if item.1 != variant || item.2 != amount {
                            item.1 = variant;
                            item.2 = amount;
                            dirty_groups.insert((slot, month));
                        }
                    } else {
                        vec.push((entry_id, variant, amount));
                        dirty_groups.insert((slot, month));
                    }
                } else {
                    if let Some(vec) = self.open_enemy.get_mut(&hk)
                        && let Some(pos) = vec.iter().position(|&(id, _, _)| id == entry_id)
                    {
                        vec.swap_remove(pos);
                        if vec.is_empty() {
                            self.open_enemy.remove(&hk);
                        }
                    }
                    self.orphan_enemy_hks.insert(hk);
                }
            }
            return true;
        }

        let equipment_table = TableId::CombatLogEquipment.index() as u32;
        let mut read_dirty_countries: HashSet<u32> = HashSet::new();
        for &(_, k) in reads.deleted() {
            if (k >> 32) as u32 == equipment_table && self.reads_map.remove(&(k as u32)).is_some() {
                read_dirty_countries.insert(k as u32);
            }
        }
        for (row, k) in reads.touched() {
            if (k >> 32) as u32 == equipment_table {
                let country = k as u32;
                match reads.number(self.read_hour, row).and_then(|v| i32::try_from(v).ok()) {
                    Some(sample) => {
                        if self.reads_map.insert(country, sample) != Some(sample) {
                            read_dirty_countries.insert(country);
                        }
                    }
                    None => {
                        if self.reads_map.remove(&country).is_some() {
                            read_dirty_countries.insert(country);
                        }
                    }
                }
            }
        }
        if !read_dirty_countries.is_empty() {
            for (&(country, group, kind, _), &(date, slot, month, ..)) in &self.open_own_headers {
                if read_dirty_countries.contains(&country)
                    && !dirty_groups.contains(&(slot, month))
                    && !self.open_listed.get(&(country, group, kind, date)).is_some_and(|items| !items.is_empty())
                {
                    dirty_groups.insert((slot, month));
                }
            }
        }

        let mut new_dates: HashSet<(u32, u32, u8, i32)> = HashSet::new();
        let mut removed_dates: HashSet<(u32, u32, u8, i32)> = HashSet::new();
        for &(_, k) in headers.deleted() {
            let kind = (k >> 32) as u8;
            if kind == ENEMY_KIND || !ledger.holds(kind) {
                continue;
            }
            let country = (k >> 72) as u32;
            let group = (k >> 40) as u32;
            let ordinal = k as u32;
            if let Some(dates) = self.all_header_dates.get_mut(&(country, group, kind)) {
                dates.remove(&ordinal);
                if dates.is_empty() {
                    self.all_header_dates.remove(&(country, group, kind));
                }
            }
            if let Some((old_date, slot, month, date_gone)) = self.remove_own_header((country, group, kind, ordinal)) {
                dirty_groups.insert((slot, month));
                if date_gone {
                    removed_dates.insert((country, group, kind, old_date));
                }
            }
        }
        for (row, k) in headers.touched() {
            let kind = (k >> 32) as u8;
            if kind == ENEMY_KIND || !ledger.holds(kind) {
                continue;
            }
            let country = (k >> 72) as u32;
            let group = (k >> 40) as u32;
            let ordinal = k as u32;
            let active_entry = active.get(&(country, group)).copied();
            if active_entry.is_none() {
                self.unmatched_header_cgs.insert((country, group));
            }
            let date = headers.number(self.header_date, row).and_then(|v| i32::try_from(v).ok());
            match date {
                Some(d) => {
                    self.all_header_dates.entry((country, group, kind)).or_default().insert(ordinal, d);
                }
                None => {
                    if let Some(dates) = self.all_header_dates.get_mut(&(country, group, kind)) {
                        dates.remove(&ordinal);
                        if dates.is_empty() {
                            self.all_header_dates.remove(&(country, group, kind));
                        }
                    }
                }
            }
            let next = active_entry.zip(date).and_then(|((slot, handle), d)| {
                let month = month_index(d);
                (!self.carried.is_frozen((slot, month))).then_some((d, slot, month, handle))
            });
            let hk = (country, group, kind, ordinal);
            if let Some((old_date, old_slot, old_month, date_gone)) = self.remove_own_header(hk) {
                dirty_groups.insert((old_slot, old_month));
                if date_gone {
                    removed_dates.insert((country, group, kind, old_date));
                }
            }
            if let Some((d, slot, month, handle)) = next {
                dirty_groups.insert((slot, month));
                if self.add_own_header(hk, d, slot, month, handle) {
                    new_dates.insert((country, group, kind, d));
                }
            }
        }
        for dk in removed_dates {
            if !self.open_dates.contains_key(&dk) {
                self.open_listed.remove(&dk);
                self.open_dropped.remove(&dk);
            }
        }
        let need_orphan_scan = !new_dates.is_empty() && new_dates.iter().any(|dk| self.orphan_own_dates.remove(dk));
        if need_orphan_scan {
            for (row, k) in listed.rows() {
                let kind = (k >> 48) as u8;
                if !ledger.holds(kind) {
                    continue;
                }
                let Some(date) = listed.number(self.listed_cols[0], row).and_then(|v| i32::try_from(v).ok()) else { continue };
                let dk = ((k >> 88) as u32, (k >> 56) as u32, kind, date);
                if new_dates.contains(&dk) {
                    let amount = listed.number(self.listed_cols[1], row);
                    self.open_listed.entry(dk).or_default().insert(own_subkey(k), amount);
                }
            }
            for (row, k) in dropped.rows() {
                let kind = (k >> 48) as u8;
                if !ledger.holds(kind) {
                    continue;
                }
                let Some(date) = dropped.number(self.dropped_cols[0], row).and_then(|v| i32::try_from(v).ok()) else { continue };
                let dk = ((k >> 88) as u32, (k >> 56) as u32, kind, date);
                if new_dates.contains(&dk) {
                    let amount = dropped.number(self.dropped_cols[1], row);
                    self.open_dropped.entry(dk).or_default().insert(own_subkey(k), amount);
                }
            }
        }
        for &(_, k) in listed.deleted() {
            let kind = (k >> 48) as u8;
            if !ledger.holds(kind) {
                continue;
            }
            let country = (k >> 88) as u32;
            let group = (k >> 56) as u32;
            if let Some(old_date) = remove_own_entry(&mut self.open_listed, &self.open_dates_by_arr, (country, group, kind), own_subkey(k))
                && let Some(&(slot, _)) = active.get(&(country, group))
            {
                dirty_groups.insert((slot, month_index(old_date)));
            }
        }
        for (row, k) in listed.touched() {
            let kind = (k >> 48) as u8;
            if !ledger.holds(kind) {
                continue;
            }
            let country = (k >> 88) as u32;
            let group = (k >> 56) as u32;
            let arr = (country, group, kind);
            let subkey = own_subkey(k);
            match listed.number(self.listed_cols[0], row).and_then(|v| i32::try_from(v).ok()) {
                Some(date) if self.open_dates.contains_key(&(country, group, kind, date)) => {
                    let amount = listed.number(self.listed_cols[1], row);
                    let (changed, old_date) = upsert_own_entry(&mut self.open_listed, &self.open_dates_by_arr, arr, date, subkey, amount);
                    if changed
                        && let Some(&(slot, _)) = active.get(&(country, group))
                    {
                        dirty_groups.insert((slot, month_index(date)));
                        if let Some(od) = old_date {
                            dirty_groups.insert((slot, month_index(od)));
                        }
                    }
                }
                Some(date) => {
                    if let Some(old_date) = remove_own_entry(&mut self.open_listed, &self.open_dates_by_arr, arr, subkey)
                        && let Some(&(slot, _)) = active.get(&(country, group))
                    {
                        dirty_groups.insert((slot, month_index(old_date)));
                    }
                    if let Some(&(slot, _)) = active.get(&(country, group))
                        && !self.carried.is_frozen((slot, month_index(date)))
                    {
                        self.orphan_own_dates.insert((country, group, kind, date));
                    }
                }
                None => {
                    if let Some(old_date) = remove_own_entry(&mut self.open_listed, &self.open_dates_by_arr, arr, subkey)
                        && let Some(&(slot, _)) = active.get(&(country, group))
                    {
                        dirty_groups.insert((slot, month_index(old_date)));
                    }
                }
            }
        }
        for &(_, k) in dropped.deleted() {
            let kind = (k >> 48) as u8;
            if !ledger.holds(kind) {
                continue;
            }
            let country = (k >> 88) as u32;
            let group = (k >> 56) as u32;
            if let Some(old_date) = remove_own_entry(&mut self.open_dropped, &self.open_dates_by_arr, (country, group, kind), own_subkey(k))
                && let Some(&(slot, _)) = active.get(&(country, group))
            {
                dirty_groups.insert((slot, month_index(old_date)));
            }
        }
        for (row, k) in dropped.touched() {
            let kind = (k >> 48) as u8;
            if !ledger.holds(kind) {
                continue;
            }
            let country = (k >> 88) as u32;
            let group = (k >> 56) as u32;
            let arr = (country, group, kind);
            let subkey = own_subkey(k);
            match dropped.number(self.dropped_cols[0], row).and_then(|v| i32::try_from(v).ok()) {
                Some(date) if self.open_dates.contains_key(&(country, group, kind, date)) => {
                    let amount = dropped.number(self.dropped_cols[1], row);
                    let (changed, old_date) = upsert_own_entry(&mut self.open_dropped, &self.open_dates_by_arr, arr, date, subkey, amount);
                    if changed
                        && let Some(&(slot, _)) = active.get(&(country, group))
                    {
                        dirty_groups.insert((slot, month_index(date)));
                        if let Some(od) = old_date {
                            dirty_groups.insert((slot, month_index(od)));
                        }
                    }
                }
                Some(date) => {
                    if let Some(old_date) = remove_own_entry(&mut self.open_dropped, &self.open_dates_by_arr, arr, subkey)
                        && let Some(&(slot, _)) = active.get(&(country, group))
                    {
                        dirty_groups.insert((slot, month_index(old_date)));
                    }
                    if let Some(&(slot, _)) = active.get(&(country, group))
                        && !self.carried.is_frozen((slot, month_index(date)))
                    {
                        self.orphan_own_dates.insert((country, group, kind, date));
                    }
                }
                None => {
                    if let Some(old_date) = remove_own_entry(&mut self.open_dropped, &self.open_dates_by_arr, arr, subkey)
                        && let Some(&(slot, _)) = active.get(&(country, group))
                    {
                        dirty_groups.insert((slot, month_index(old_date)));
                    }
                }
            }
        }
        true
    }

    fn evict_frozen(&mut self) {
        if self.ledger == Ledger::Enemy {
            let frozen_groups: Vec<(u32, i32)> = self
                .open_enemy_by_group
                .keys()
                .copied()
                .filter(|&gm| self.carried.is_frozen(gm))
                .collect();
            if !frozen_groups.is_empty() {
                for gm in frozen_groups {
                    if let Some(hks) = self.open_enemy_by_group.remove(&gm) {
                        for hk in hks {
                            self.open_enemy_headers.remove(&hk);
                            self.open_enemy.remove(&hk);
                        }
                    }
                }
                self.open_enemy_headers.shrink_to_fit();
                self.open_enemy_by_group.shrink_to_fit();
                self.open_enemy.shrink_to_fit();
            }
            if self.orphan_enemy_hks.len() > 256 {
                self.orphan_enemy_hks.clear();
                self.orphan_enemy_hks.shrink_to_fit();
            }
            return;
        }
        let frozen_groups: Vec<(u32, i32)> = self
            .open_own_by_group
            .keys()
            .copied()
            .filter(|&gm| self.carried.is_frozen(gm))
            .collect();
        if !frozen_groups.is_empty() {
            for gm in frozen_groups {
                if let Some(hks) = self.open_own_by_group.remove(&gm) {
                    for hk in hks {
                        if let Some((date, ..)) = self.open_own_headers.remove(&hk)
                            && self.dec_open_date((hk.0, hk.1, hk.2, date))
                        {
                            let dk = (hk.0, hk.1, hk.2, date);
                            self.open_listed.remove(&dk);
                            self.open_dropped.remove(&dk);
                        }
                    }
                }
            }
            self.open_own_headers.shrink_to_fit();
            self.open_own_by_group.shrink_to_fit();
            self.open_dates.shrink_to_fit();
            self.open_dates_by_arr.shrink_to_fit();
            self.open_listed.shrink_to_fit();
            self.open_dropped.shrink_to_fit();
        }
        if self.orphan_own_dates.len() > 256 {
            self.orphan_own_dates.clear();
            self.orphan_own_dates.shrink_to_fit();
        }
    }

    fn publish_from_open(&mut self, variants: &In<'_>, lexical: &In<'_>, hour: i32, dirty_groups: Option<&HashSet<(u32, i32)>>) {
        if let Some(dirty) = dirty_groups
            && dirty.is_empty()
        {
            return;
        }
        let mut rollup = Rollup::default();
        let ledger = self.ledger;
        let by_group = self.by_group;
        let armies = &self.armies;
        let definitions = &self.definitions;
        let equipment_token = self.equipment_token;
        let literal = self.literal;
        let type_cache = &mut self.type_cache;
        let cached_tokens = &mut self.cached_tokens;

        if ledger == Ledger::Enemy {
            if !self.open_enemy_headers.is_empty() {
                let mut process_hk = |hk: (u32, u32, u32), slot: u32, month: i32, handle: u64| {
                    match self.open_enemy.get(&hk) {
                        Some(items) if !items.is_empty() => {
                            if by_group {
                                let mut sum: i128 = 0;
                                let mut any_unknown = false;
                                for &(_, variant, amount) in items {
                                    match (variant, amount) {
                                        (Some(_), Some(a)) => sum += i128::from(a),
                                        _ => {
                                            any_unknown = true;
                                            break;
                                        }
                                    }
                                }
                                let g = armies.group_of(handle);
                                rollup.add_sum_with(slot, month, g, sum, any_unknown, || (Armies::group_text(g), armies.group_key(g)));
                            } else {
                                for &(_, variant, amount) in items {
                                    match (variant, amount) {
                                        (Some(variant), Some(a)) => {
                                            let part = resolve_type_part(definitions, equipment_token, literal, variants, lexical, variant, type_cache, cached_tokens);
                                            let code = part.0;
                                            rollup.add_with(slot, month, code, Some(a), || (part.1.clone(), part.2.clone()));
                                        }
                                        _ => {
                                            rollup.unknown.entry((slot, month)).or_insert(AMOUNT_UNRECORDED);
                                        }
                                    }
                                }
                            }
                        }
                        _ => {
                            rollup.recorded.insert((slot, month));
                        }
                    }
                };
                if let Some(dirty) = dirty_groups {
                    for &gm in dirty {
                        if let Some(hks) = self.open_enemy_by_group.get(&gm) {
                            for &hk in hks {
                                if let Some(&(slot, month, handle, _)) = self.open_enemy_headers.get(&hk) {
                                    process_hk(hk, slot, month, handle);
                                }
                            }
                        }
                    }
                } else {
                    for (&hk, &(slot, month, handle, _)) in &self.open_enemy_headers {
                        process_hk(hk, slot, month, handle);
                    }
                }
            }
            self.carried.publish_groups(hour, rollup.rows(), dirty_groups);
            return;
        }

        if !self.open_own_headers.is_empty() {
            let mut open_own: Vec<(u32, u32, u8, i32, u32, i32, u64, bool)> = Vec::new();
            let mut open_dk: HashMap<(u32, u32, u8, i32), Vec<usize>> = HashMap::new();
            if let Some(dirty) = dirty_groups {
                for &gm in dirty {
                    if let Some(hks) = self.open_own_by_group.get(&gm) {
                        for &hk in hks {
                            if let Some(&(date, slot, month, handle, _)) = self.open_own_headers.get(&hk) {
                                let idx = open_own.len();
                                open_own.push((hk.0, hk.1, hk.2, date, slot, month, handle, false));
                                open_dk.entry((hk.0, hk.1, hk.2, date)).or_default().push(idx);
                            }
                        }
                    }
                }
            } else {
                for (&(country, group, kind, _), &(date, slot, month, handle, _)) in &self.open_own_headers {
                    let idx = open_own.len();
                    open_own.push((country, group, kind, date, slot, month, handle, false));
                    open_dk.entry((country, group, kind, date)).or_default().push(idx);
                }
            }
            if !open_own.is_empty() {
                for (dk, indices) in &open_dk {
                    let Some(items) = self.open_listed.get(dk).filter(|items| !items.is_empty()) else { continue };
                    if by_group {
                        let mut sum: i128 = 0;
                        let mut any_none = false;
                        for &amount in items.values() {
                            match amount {
                                Some(a) => sum += i128::from(a),
                                None => {
                                    any_none = true;
                                    break;
                                }
                            }
                        }
                        for &idx in indices {
                            let (_, _, _, _, slot, month, handle, ref mut had_listed) = open_own[idx];
                            *had_listed = true;
                            let g = armies.group_of(handle);
                            rollup.add_sum_with(slot, month, g, sum, any_none, || (Armies::group_text(g), armies.group_key(g)));
                        }
                    } else {
                        for (&subkey, &amount) in items {
                            let variant = subkey as u32;
                            if amount.is_none() {
                                for &idx in indices {
                                    let (_, _, _, _, slot, month, _, ref mut had_listed) = open_own[idx];
                                    *had_listed = true;
                                    rollup.unknown.entry((slot, month)).or_insert(AMOUNT_UNRECORDED);
                                }
                                continue;
                            }
                            let part = resolve_type_part(
                                definitions,
                                equipment_token,
                                literal,
                                variants,
                                lexical,
                                u64::from(variant) << 32 | u64::from(COMBAT_LOG_VARIANT_TYPE),
                                type_cache,
                                cached_tokens,
                            );
                            let code = part.0;
                            for &idx in indices {
                                let (_, _, _, _, slot, month, _, ref mut had_listed) = open_own[idx];
                                *had_listed = true;
                                rollup.add_with(slot, month, code, amount, || (part.1.clone(), part.2.clone()));
                            }
                        }
                    }
                }
                if open_own.iter().any(|entry| !entry.7) {
                    let mut need_dropped: HashMap<(u32, u32, u8, i32), Vec<usize>> = HashMap::new();
                    let mut missing_indices: Vec<(usize, i32)> = Vec::new();
                    for (idx, &(country, group, kind, date, slot, month, _, had_listed)) in open_own.iter().enumerate() {
                        if had_listed {
                            continue;
                        }
                        let Some(&read) = self.reads_map.get(&country) else {
                            rollup.unknown.entry((slot, month)).or_insert(NO_READ_YET);
                            continue;
                        };
                        if date > read {
                            rollup.unknown.entry((slot, month)).or_insert(AFTER_READ);
                            continue;
                        }
                        need_dropped.entry((country, group, kind, date)).or_default().push(idx);
                        missing_indices.push((idx, read));
                    }
                    if !need_dropped.is_empty() {
                        let mut had_kept = vec![false; open_own.len()];
                        for (dk, indices) in &need_dropped {
                            let Some(items) = self.open_dropped.get(dk).filter(|items| !items.is_empty()) else { continue };
                            if by_group {
                                let mut sum: i128 = 0;
                                let mut any_none = false;
                                for &amount in items.values() {
                                    match amount {
                                        Some(a) => sum += i128::from(a),
                                        None => {
                                            any_none = true;
                                            break;
                                        }
                                    }
                                }
                                for &idx in indices {
                                    let (_, _, _, _, slot, month, handle, _) = open_own[idx];
                                    had_kept[idx] = true;
                                    let g = armies.group_of(handle);
                                    rollup.add_sum_with(slot, month, g, sum, any_none, || (Armies::group_text(g), armies.group_key(g)));
                                }
                            } else {
                                for (&subkey, &amount) in items {
                                    let variant = subkey as u32;
                                    if amount.is_none() {
                                        for &idx in indices {
                                            let (_, _, _, _, slot, month, _, _) = open_own[idx];
                                            had_kept[idx] = true;
                                            rollup.unknown.entry((slot, month)).or_insert(AMOUNT_UNRECORDED);
                                        }
                                        continue;
                                    }
                                    let part = resolve_type_part(
                                        definitions,
                                        equipment_token,
                                        literal,
                                        variants,
                                        lexical,
                                        u64::from(variant) << 32 | u64::from(COMBAT_LOG_VARIANT_TYPE),
                                        type_cache,
                                        cached_tokens,
                                    );
                                    let code = part.0;
                                    for &idx in indices {
                                        let (_, _, _, _, slot, month, _, _) = open_own[idx];
                                        had_kept[idx] = true;
                                        rollup.add_with(slot, month, code, amount, || (part.1.clone(), part.2.clone()));
                                    }
                                }
                            }
                        }
                        let mut need_header_scan: Vec<(usize, i32)> = Vec::new();
                        for (idx, read) in missing_indices {
                            if had_kept[idx] {
                                continue;
                            }
                            let (country, group, kind, date, slot, month, _, _) = open_own[idx];
                            let newer_open: u32 = self
                                .open_dates_by_arr
                                .get(&(country, group, kind))
                                .map_or(0, |dates| {
                                    dates
                                        .iter()
                                        .filter(|&&d| d > date && d <= read)
                                        .map(|&d| self.open_dates.get(&(country, group, kind, d)).copied().unwrap_or(0))
                                        .sum()
                                });
                            if newer_open > 1 {
                                rollup.unknown.entry((slot, month)).or_insert(UNWITNESSED);
                            } else {
                                need_header_scan.push((idx, read));
                            }
                        }
                        if !need_header_scan.is_empty() {
                            for (idx, read) in need_header_scan {
                                let (country, group, kind, date, slot, month, _, _) = open_own[idx];
                                let newer = self
                                    .all_header_dates
                                    .get(&(country, group, kind))
                                    .map_or(0, |dates| dates.values().filter(|&&d| d > date && d <= read).count());
                                if newer <= 1 {
                                    rollup.recorded.insert((slot, month));
                                } else {
                                    rollup.unknown.entry((slot, month)).or_insert(UNWITNESSED);
                                }
                            }
                        }
                    }
                }
            }
        }
        self.carried.publish_groups(hour, rollup.rows(), dirty_groups);
    }
}

impl Fold for EquipmentMonths {
    fn hour(&mut self, at: &Hour<'_>) {
        self.last_hour = Some(at.hour);
        let held = at.holders();
        let (links, orders, groups, headers) = (at.input(2), at.input(3), at.input(4), at.input(5));
        let (listed, dropped, enemy, reads) = (at.input(6), at.input(7), at.input(8), at.input(9));
        let (variants, lexical) = (at.input(10), at.input(11));
        let own = self.ledger != Ledger::Enemy;
        let needed = [
            (&links, TableId::CountryLinks, true),
            (&orders, TableId::OrdersGroups, true),
            (&groups, TableId::CombatLogGroups, true),
            (&headers, TableId::CombatLogMonths, true),
            (&listed, TableId::CombatLogEquipment, own),
            (&dropped, TableId::CombatLogDropped, own),
            (&reads, TableId::SliceReads, own),
            (&enemy, TableId::CombatLogEnemyEquipment, !own),
        ];
        for (input, table, wanted) in needed {
            if wanted && !input.complete() {
                if !self.refused || input.moved {
                    self.refuse(&input.refusal(table));
                }
                return;
            }
        }
        let stale = self.stale;
        let ledger = self.ledger;
        let held_changed = held.whole() || !held.changed().is_empty();
        let (active_changed, group_changed) = self.armies.update_parts(&links, &orders, &groups, stale);
        let armies_changed = active_changed || (self.by_group && group_changed);
        let mut dirty = stale || held_changed || armies_changed;
        dirty |= input_changed_for(&headers, ledger, |k| (k >> 32) as u8);
        if own {
            dirty |= input_changed_for(&listed, ledger, |k| (k >> 48) as u8);
            dirty |= input_changed_for(&dropped, ledger, |k| (k >> 48) as u8);
            let equipment_table = TableId::CombatLogEquipment.index() as u32;
            dirty |= reads.whole
                || reads.moved
                || reads.deleted().iter().any(|&(_, k)| (k >> 32) as u32 == equipment_table)
                || reads.touched().into_iter().any(|(_, k)| (k >> 32) as u32 == equipment_table);
        } else {
            dirty |= enemy.whole || enemy.moved || !enemy.quiet();
        }
        let types_changed = !self.by_group
            && (variants.whole
                || variants.moved
                || lexical.whole
                || lexical.moved
                || (!variants.quiet()
                    && variants
                        .deleted()
                        .iter()
                        .copied()
                        .chain(variants.touched())
                        .any(|(_, k)| u64::try_from(k).is_ok_and(|v| self.type_cache.contains_key(&v))))
                || (!lexical.quiet()
                    && lexical
                        .deleted()
                        .iter()
                        .copied()
                        .chain(lexical.touched())
                        .any(|(_, k)| u32::try_from(k).is_ok_and(|tok| self.cached_tokens.contains(&tok)))));
        if types_changed {
            self.type_cache.clear();
            self.cached_tokens.clear();
            dirty = true;
        }
        self.stale = false;

        if let Some(why) = held.holding().refused() {
            let why = why.to_owned();
            self.refuse(&why);
            return;
        }
        if self.refused {
            self.refused = false;
            self.carried.refuse(None);
            dirty = true;
        }
        let whole_input = headers.whole
            || headers.moved
            || (own && (listed.whole || listed.moved || dropped.whole || dropped.moved || reads.whole || reads.moved))
            || (!own && (enemy.whole || enemy.moved));
        let due = self.carried.due(at.hour);
        let month_end = month_last_hour(month_index(at.hour)) == at.hour;
        if dirty || due || month_end || !self.synced {
            let mut full_publish = !self.synced || stale || whole_input || due || month_end || types_changed;
            let mut dirty_groups: HashSet<(u32, i32)> = HashSet::new();
            if !self.synced || stale || whole_input {
                let active = self.armies.active(held.holding());
                self.sync_open(&active, &headers, &listed, &dropped, &enemy, &reads);
                full_publish = true;
            } else {
                let active_updated = held_changed || active_changed || group_changed;
                let mut resync_needed = false;
                if active_updated {
                    let active = self.armies.active(held.holding());
                    if !self.apply_active_delta(&active, &orders, group_changed, &mut dirty_groups, &mut full_publish) {
                        self.sync_open(&active, &headers, &listed, &dropped, &enemy, &reads);
                        full_publish = true;
                        resync_needed = true;
                    }
                }
                if !resync_needed {
                    let active = std::mem::take(&mut self.prev_active);
                    let ok = self.apply_delta_open(&active, &headers, &listed, &dropped, &enemy, &reads, &mut dirty_groups);
                    self.prev_active = active;
                    if !ok {
                        let active = std::mem::take(&mut self.prev_active);
                        self.sync_open(&active, &headers, &listed, &dropped, &enemy, &reads);
                        full_publish = true;
                    }
                }
            }
            if dirty || due || month_end {
                let filter = (!full_publish).then_some(&dirty_groups);
                self.publish_from_open(&variants, &lexical, at.hour, filter);
                if month_end {
                    self.evict_frozen();
                }
            }
        }
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.armies.settle();
        self.carried.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.armies.settle();
        self.carried.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.armies.settle();
        self.carried.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.carried.take_day(out)
    }

    fn settle_day(&mut self) {
        self.carried.settle_day();
    }

    fn fault(&self) -> Option<&str> {
        self.carried.fault()
    }

    fn shown(&self) -> &State {
        self.carried.shown()
    }

    fn shown_view(&self) -> dataset::ShownView<'_> {
        self.carried.shown_view()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.carried.export(out) && self.armies.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.carried.import(records)?;
        self.armies.import(records)?;
        self.type_cache.clear();
        self.cached_tokens.clear();
        self.clear_open();
        self.refused = self.carried.is_missing();
        self.stale = true;
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let carried = self.carried.changed(out);
        let armies = self.armies.changed(out);
        carried && armies
    }

    fn reach(&self) -> Option<u32> {
        Some(1)
    }

    fn export_kept(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.carried.export_kept(out) && self.armies.export(out)
    }

    fn import_kept(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.carried.import_kept(records)?;
        self.armies.import(records)?;
        self.type_cache.clear();
        self.cached_tokens.clear();
        self.clear_open();
        self.refused = false;
        self.stale = true;
        Ok(())
    }

    fn changed_kept(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let carried = self.carried.changed_kept(out);
        let armies = self.armies.changed(out);
        carried && armies
    }

    fn keys(&self) -> Option<&Keyed> {
        Some(self.carried.keys())
    }

    fn keys_mut(&mut self) -> Option<&mut Keyed> {
        Some(self.carried.keys_mut())
    }

    fn state(&self) -> std::sync::Arc<State> {
        self.carried.state()
    }

    fn shed(&mut self) {
        self.carried.shrink_excess();
        self.type_cache.clear();
        self.type_cache.shrink_to_fit();
        self.cached_tokens.clear();
        self.cached_tokens.shrink_to_fit();
        for v in self.open_listed.values_mut() {
            if v.capacity() > v.len().saturating_add(8) {
                v.shrink_to_fit();
            }
        }
        self.open_listed.shrink_to_fit();
        for v in self.open_dropped.values_mut() {
            if v.capacity() > v.len().saturating_add(8) {
                v.shrink_to_fit();
            }
        }
        self.open_dropped.shrink_to_fit();
        self.open_own_headers.shrink_to_fit();
        self.open_enemy.shrink_to_fit();
        self.open_enemy_headers.shrink_to_fit();
    }

    fn next_wake(&self) -> Option<i32> {
        if self.stale || self.refused || !self.synced {
            return Some(i32::MIN);
        }
        let Some(hour) = self.last_hour else {
            return Some(i32::MIN);
        };
        let month = month_index(hour);
        let last = month_last_hour(month);
        Some(if hour < last { last } else { game_model::calendar::month_first_hour(month + 1) })
    }
}

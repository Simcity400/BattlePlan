use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, OnceLock};

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::keyed::{Keyed, SharedKey};
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, ParamSpec, Shape, State};
use game_model::calendar::{month_index, month_last_hour};
use replay_data::rows::{COMBAT_LOG_VARIANT_TYPE, TableId};
use widget_data::{Fixed, Value};

use crate::losses_month_totals::{
    ARMY_INPUTS, Armies, Carried, Id, LOGGING_INPUTS, MONTH, Mirror, NAME, PART, Rows, SLOT, WHOLE_MONTH, empty_part, equipment_type_key, unclassified_key,
    whole_month_shared_key,
};
use crate::template;

pub const ITEMS: &str = "Items";

pub const AMOUNT: ColumnSpec = ColumnSpec::new(
    "amount",
    CellKind::Value,
    "Equipment the part counts in the month in the chosen ledger across the country's surviving armies, as the game's combat log held it at the month's last hour, or at the last hour the log held the month when its last hour was not read in full, at the recorded five decimals; the month in progress reads at the hour; on a row with an empty part, zero for a month the log held with nothing in the ledger or held nothing for at its last hour (so far while the month runs), or not recorded when the month could not be read",
)
.label("Equipment")
.unit(ITEMS)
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
    version: 10,
    title: "Army equipment ledgers of each month the recording has seen",
    shape: Shape::Table,
    key: "s<slot>/m<month>/<part>: one row per holder slot, calendar month its armies' combat logs have held in the branch, and stack part; s<slot>/m<month>/ (an empty part) for a month with nothing in the ledger, a month the log holds nothing for, for each slot held in it, or a month that could not be read",
    columns: &COLUMNS,
    cadence: Cadence::Hourly,
    content: true,
    params: &[LEDGER, STACK],
    missing: "The hour is refused while TagHolders, CountryLinks, OrdersGroups, CombatLogGroups or CombatLogMonths is not complete, and for the own ledgers while CombatLogEquipment, CombatLogDropped or SliceReads is not, for the enemy ledger while CombatLogEnemyEquipment is not; a month is not recorded, with its reason, while its country's equipment was not read yet, was written after the country's latest read, or its rows were not kept, or while a kept amount was not recorded; a design whose equipment type the recording does not resolve is counted as unclassified; a month keeps the figure the log held at its last hour, or at the last hour the log held it when its last hour was not read in full, after the game drops the month; a month the log holds no ledger entry of for a slot held then is zero, so far while the month runs, when the log was read without a break from the month's first day and NGame.COMBAT_LOG_MAX_MONTHS keeps a month past its end, otherwise not recorded with its reason, and not recorded once the month ends with its last hour unread; months before the branch began, and months the log held only in a gap, are not listed; the game writes only a combat a player's country fights in into the combat logs, so a slot that is neither the local player's country (or, when there is none, the observed country LocalPlayer names) nor another player's at an hour the month was read, or at an hour Players is not complete or neither CombatLogState nor LocalPlayer names the viewing country, has its empty month not recorded and its figures at least what the log held, with that reason",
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
        LOGGING_INPUTS[0],
        LOGGING_INPUTS[1],
        LOGGING_INPUTS[2],
        dataset::campaign::INPUT,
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
const NO_READ_YET: &str = "Equipment losses for months before this country was first read are not known";
const AFTER_READ: &str = "Equipment losses written after this country was last read are not known";
const UNWITNESSED: &str = "Equipment losses for months the recording did not keep are not known";
const AMOUNT_UNRECORDED: &str = "An equipment loss amount was not recorded";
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
type Entry = (u32, u32, u8, u16, u32);

fn unclassified_part() -> Arc<str> {
    static TEXT: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(TEXT.get_or_init(|| Arc::from("unclassified")))
}

fn type_code(archetype: &str) -> u64 {
    let mut hash: u64 = 0xCBF2_9CE4_8422_2325;
    for &byte in archetype.as_bytes() {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01B3);
    }
    if hash == UNCLASSIFIED || hash >= WHOLE_MONTH { 1 } else { hash }
}

#[derive(Default)]
struct Rollup {
    recorded: BTreeSet<(u32, i32)>,
    unknown: BTreeMap<(u32, i32), &'static str>,
    sums: BTreeMap<Id, i128>,
    parts: HashMap<u64, (Arc<str>, Arc<SharedKey>)>,
}

impl Rollup {
    fn add(&mut self, slot: u32, month: i32, part: (u64, Arc<str>, Arc<SharedKey>), amount: Option<i64>) {
        let Some(amount) = amount else {
            self.unknown.entry((slot, month)).or_insert(AMOUNT_UNRECORDED);
            return;
        };
        self.recorded.insert((slot, month));
        *self.sums.entry((slot, month, part.0)).or_insert(0) += i128::from(amount);
        self.parts.entry(part.0).or_insert((part.1, part.2));
    }

    fn rows(self) -> Rows {
        let mut rows = BTreeMap::new();
        let empty = empty_part();
        let whole = whole_month_shared_key();
        for (&(slot, month), why) in &self.unknown {
            rows.insert((slot, month, WHOLE_MONTH), (Arc::clone(&empty), Arc::clone(&whole), Value::NotRecorded(reason(why))));
        }
        for &(slot, month) in self.recorded.iter().filter(|month| !self.unknown.contains_key(month)) {
            let mut any = false;
            for (&(_, _, part), &sum) in self.sums.range((slot, month, 0)..=(slot, month, u64::MAX)) {
                let (text, name) = self.parts[&part].clone();
                let amount = Fixed::new(sum, DECIMALS).map_or_else(|_| Value::NotRecorded(reason(AMOUNT_UNRECORDED)), Value::known);
                rows.insert((slot, month, part), (text, name, amount));
                any = true;
            }
            if !any {
                rows.insert((slot, month, WHOLE_MONTH), (Arc::clone(&empty), Arc::clone(&whole), Value::known(Fixed::ZERO)));
            }
        }
        rows
    }
}

#[derive(Default)]
struct IndexedEntries {
    rows: HashMap<Entry, Option<i32>>,
    by_date: BTreeMap<(u32, u32, u8, i32, u16, u32), Option<i64>>,
}

impl IndexedEntries {
    fn clear(&mut self) {
        self.rows.clear();
        self.by_date.clear();
    }

    fn update(&mut self, input: &In<'_>, stale: bool, ledger: Ledger, cols: [usize; 2], dirty_countries: &mut BTreeSet<u32>) -> bool {
        if input.whole || stale {
            self.clear();
            for (row, k) in input.rows() {
                let entry = entry_key(k);
                if !ledger.holds(entry.2) {
                    continue;
                }
                let date = input.number(cols[0], row).and_then(|v| i32::try_from(v).ok());
                let amount = input.number(cols[1], row);
                if let Some(d) = date {
                    self.by_date.insert((entry.0, entry.1, entry.2, d, entry.3, entry.4), amount);
                }
                self.rows.insert(entry, date);
            }
            return true;
        }
        for &(_, k) in input.deleted() {
            let entry = entry_key(k);
            if !ledger.holds(entry.2) {
                continue;
            }
            if let Some(old_date) = self.rows.remove(&entry) {
                if let Some(date) = old_date {
                    self.by_date.remove(&(entry.0, entry.1, entry.2, date, entry.3, entry.4));
                }
                dirty_countries.insert(entry.0);
            }
        }
        for (row, k) in input.touched() {
            let entry = entry_key(k);
            if !ledger.holds(entry.2) {
                continue;
            }
            let date = input.number(cols[0], row).and_then(|v| i32::try_from(v).ok());
            let amount = input.number(cols[1], row);
            if let Some(&old_date) = self.rows.get(&entry) {
                let same = old_date == date
                    && match date {
                        Some(d) => self.by_date.get(&(entry.0, entry.1, entry.2, d, entry.3, entry.4)) == Some(&amount),
                        None => true,
                    };
                if same {
                    continue;
                }
                if let Some(old_d) = old_date
                    && Some(old_d) != date
                {
                    self.by_date.remove(&(entry.0, entry.1, entry.2, old_d, entry.3, entry.4));
                }
            }
            self.rows.insert(entry, date);
            if let Some(d) = date {
                self.by_date.insert((entry.0, entry.1, entry.2, d, entry.3, entry.4), amount);
            }
            dirty_countries.insert(entry.0);
        }
        false
    }
}

#[derive(Clone, Copy)]
enum ReadBound {
    Absent,
    Range { lo: i32, hi: Option<i32> },
}

impl ReadBound {
    fn invalidated(self, next: Option<i32>) -> bool {
        match (self, next) {
            (ReadBound::Absent, None) => false,
            (ReadBound::Absent, Some(_)) => true,
            (ReadBound::Range { .. }, None) => true,
            (ReadBound::Range { lo, hi }, Some(value)) => value < lo || hi.is_some_and(|h| value >= h),
        }
    }
}

pub struct EquipmentMonths {
    definitions: Arc<Definitions>,
    ledger: Ledger,
    by_group: bool,
    carried: Carried,
    armies: Armies,
    headers: Mirror<(u32, u32, u8, u32), i32>,
    listed: IndexedEntries,
    dropped: IndexedEntries,
    enemy: Mirror<(u32, u32, u32, u32), (Option<u64>, Option<i64>)>,
    reads: Mirror<(u32, u32), i32>,
    read_bounds: HashMap<u32, ReadBound>,
    type_cache: HashMap<u64, (u64, Arc<str>, Arc<SharedKey>)>,
    stale: bool,
    last_hour: Option<i32>,
    refused: bool,
    header_date: usize,
    listed_cols: [usize; 2],
    dropped_cols: [usize; 2],
    enemy_cols: [usize; 2],
    read_hour: usize,
    equipment_token: usize,
    literal: usize,
}

fn entry_key(k: u128) -> Entry {
    ((k >> 88) as u32, (k >> 56) as u32, (k >> 48) as u8, (k >> 32) as u16, k as u32)
}

fn resolve_type_part(
    definitions: &Definitions,
    equipment_token: usize,
    literal: usize,
    variants: &In<'_>,
    lexical: &In<'_>,
    variant: u64,
    cache: &mut HashMap<u64, (u64, Arc<str>, Arc<SharedKey>)>,
) -> (u64, Arc<str>, Arc<SharedKey>) {
    if let Some(part) = cache.get(&variant) {
        return part.clone();
    }
    let archetype = || -> Result<String, String> {
        if !variants.complete() {
            return Err(variants.refusal().to_string());
        }
        let token = variants
            .find(u128::from(variant))
            .and_then(|row| variants.number(equipment_token, row))
            .and_then(|v| u32::try_from(v).ok())
            .ok_or_else(|| format!("Equipment design {variant} is not defined at this hour"))?;
        let spelling = template::literal(lexical, literal, token)?;
        definitions.equipment_archetype(&spelling)?.ok_or_else(|| format!("Equipment {spelling} names no equipment type"))
    };
    let part = match archetype() {
        Ok(archetype) => (type_code(&archetype), Arc::from(format!("t:{archetype}")), SharedKey::new(equipment_type_key(&archetype))),
        Err(why) => (UNCLASSIFIED, unclassified_part(), SharedKey::new(unclassified_key(&why))),
    };
    cache.insert(variant, part.clone());
    part
}

impl EquipmentMonths {
    pub fn new(facts: &Facts, ledger: Ledger, by_group: bool) -> Self {
        Self {
            definitions: Arc::clone(&facts.definitions),
            ledger,
            by_group,
            carried: Carried::new(facts, &COLUMNS),
            armies: Armies::new(),
            headers: Mirror::default(),
            listed: IndexedEntries::default(),
            dropped: IndexedEntries::default(),
            enemy: Mirror::default(),
            reads: Mirror::default(),
            read_bounds: HashMap::new(),
            type_cache: HashMap::new(),
            stale: true,
            last_hour: None,
            refused: false,
            header_date: fold::column(TableId::CombatLogMonths, "date"),
            listed_cols: ["date", "amount_raw"].map(|c| fold::column(TableId::CombatLogEquipment, c)),
            dropped_cols: ["date", "amount"].map(|c| fold::column(TableId::CombatLogDropped, c)),
            enemy_cols: ["variant", "amount_raw"].map(|c| fold::column(TableId::CombatLogEnemyEquipment, c)),
            read_hour: fold::column(TableId::SliceReads, "sample_hour"),
            equipment_token: fold::column(TableId::VariantDefinitions, "equipment_token"),
            literal: fold::column(TableId::LexicalTokens, "literal"),
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.armies.clear();
        self.headers.rows.clear();
        self.listed.clear();
        self.dropped.clear();
        self.enemy.rows.clear();
        self.reads.rows.clear();
        self.read_bounds.clear();
        self.type_cache.clear();
        self.stale = true;
        self.refused = true;
        self.carried.refuse(Some(why));
    }

    fn rebuild(&mut self, held: &Holding, variants: Option<&In<'_>>, lexical: Option<&In<'_>>, hour: i32, only_countries: Option<&BTreeSet<u32>>) {
        let mut only_slots: Option<BTreeSet<u32>> = None;
        let countries: Option<BTreeSet<u32>> = only_countries.map(|dirty| {
            let mut slots = BTreeSet::new();
            let mut expanded = BTreeSet::new();
            for &country in dirty {
                if let Some(slot) = self.armies.link_of(country)
                    && slots.insert(slot)
                {
                    expanded.extend(self.armies.countries_of_slot(slot));
                }
            }
            only_slots = Some(slots);
            expanded
        });
        if only_slots.as_ref().is_some_and(BTreeSet::is_empty) {
            return;
        }
        let active = match &countries {
            None => self.armies.active(held),
            Some(cs) => self.armies.active_for(held, cs),
        };
        let mut arrays: Option<BTreeMap<Array, Vec<i32>>> = None;
        let mut rollup = Rollup::default();
        match &countries {
            None => self.read_bounds.clear(),
            Some(cs) => {
                for c in cs {
                    self.read_bounds.remove(c);
                }
            }
        }
        let header_list: Vec<((u32, u32, u8, u32), i32)> = match &countries {
            None => self.headers.rows.iter().map(|(&k, &d)| (k, d)).collect(),
            Some(cs) => cs
                .iter()
                .flat_map(|&c| self.headers.rows.range((c, 0, 0, 0)..=(c, u32::MAX, u8::MAX, u32::MAX)).map(|(&k, &d)| (k, d)))
                .collect(),
        };
        for ((country, group, kind, ordinal), date) in header_list {
            let Some(&(slot, handle)) = active.get(&(country, group)) else { continue };
            let month = month_index(date);
            if self.carried.is_frozen((slot, month)) {
                continue;
            }
            let by_group = self.by_group;
            let armies = &self.armies;
            let definitions = &self.definitions;
            let equipment_token = self.equipment_token;
            let literal = self.literal;
            let type_cache = &mut self.type_cache;
            let mut part = |variant: u64| -> (u64, Arc<str>, Arc<SharedKey>) {
                if by_group {
                    let group = armies.group_of(handle);
                    (group, Armies::group_text(group), armies.group_shared_key(group))
                } else {
                    resolve_type_part(definitions, equipment_token, literal, variants.expect("variants input"), lexical.expect("lexical input"), variant, type_cache)
                }
            };
            if kind == ENEMY_KIND {
                let mut had_enemy = false;
                for (_, &(variant, amount)) in self.enemy.rows.range((country, group, ordinal, 0)..=(country, group, ordinal, u32::MAX)) {
                    had_enemy = true;
                    match variant {
                        Some(variant) => {
                            let p = part(variant);
                            rollup.add(slot, month, p, amount);
                        }
                        None => {
                            rollup.unknown.entry((slot, month)).or_insert(AMOUNT_UNRECORDED);
                        }
                    }
                }
                if !had_enemy {
                    rollup.recorded.insert((slot, month));
                }
                continue;
            }
            let range = (country, group, kind, date, 0, 0)..=(country, group, kind, date, u16::MAX, u32::MAX);
            let mut had_listed = false;
            for (&(_, _, _, _, _, variant), &amount) in self.listed.by_date.range(range.clone()) {
                had_listed = true;
                let p = part(u64::from(variant) << 32 | u64::from(COMBAT_LOG_VARIANT_TYPE));
                rollup.add(slot, month, p, amount);
            }
            if had_listed {
                continue;
            }
            let Some(&read) = self.reads.rows.get(&(TableId::CombatLogEquipment.index() as u32, country)) else {
                self.read_bounds.insert(country, ReadBound::Absent);
                rollup.unknown.entry((slot, month)).or_insert(NO_READ_YET);
                continue;
            };
            let bound = self.read_bounds.entry(country).or_insert(ReadBound::Range { lo: i32::MIN, hi: None });
            if date > read {
                if let ReadBound::Range { hi, .. } = bound {
                    *hi = Some(hi.map_or(date, |h| h.min(date)));
                }
                rollup.unknown.entry((slot, month)).or_insert(AFTER_READ);
                continue;
            }
            let mut had_kept = false;
            for (&(_, _, _, _, _, variant), &amount) in self.dropped.by_date.range(range) {
                had_kept = true;
                let p = part(u64::from(variant) << 32 | u64::from(COMBAT_LOG_VARIANT_TYPE));
                rollup.add(slot, month, p, amount);
            }
            if had_kept {
                if let ReadBound::Range { lo, .. } = bound {
                    *lo = (*lo).max(date);
                }
                continue;
            }
            let arrays = arrays.get_or_insert_with(|| {
                let mut built: BTreeMap<Array, Vec<i32>> = BTreeMap::new();
                match &countries {
                    None => {
                        for (&(c, g, k, _), &d) in &self.headers.rows {
                            if k != ENEMY_KIND && active.contains_key(&(c, g)) {
                                built.entry((c, g, k)).or_default().push(d);
                            }
                        }
                    }
                    Some(cs) => {
                        for &c in cs {
                            for (&(c, g, k, _), &d) in self.headers.rows.range((c, 0, 0, 0)..=(c, u32::MAX, u8::MAX, u32::MAX)) {
                                if k != ENEMY_KIND && active.contains_key(&(c, g)) {
                                    built.entry((c, g, k)).or_default().push(d);
                                }
                            }
                        }
                    }
                }
                for dates in built.values_mut() {
                    dates.sort_unstable();
                }
                built
            });
            let dates = arrays.get(&(country, group, kind)).map_or(&[][..], Vec::as_slice);
            let after = &dates[dates.partition_point(|&d| d <= date)..];
            let newer = after.iter().take_while(|&&d| d <= read).count();
            if newer <= 1 {
                if let ReadBound::Range { lo, hi } = bound {
                    *lo = (*lo).max(date);
                    if let Some(&second) = after.get(1) {
                        *hi = Some(hi.map_or(second, |h| h.min(second)));
                    }
                }
                rollup.recorded.insert((slot, month));
            } else {
                if let ReadBound::Range { lo, .. } = bound
                    && let Some(&second) = after.get(1)
                {
                    *lo = (*lo).max(second);
                }
                rollup.unknown.entry((slot, month)).or_insert(UNWITNESSED);
            }
        }
        self.carried.publish_slots(hour, rollup.rows(), held, only_slots.as_ref());
    }
}

impl Fold for EquipmentMonths {
    fn hour(&mut self, at: &Hour<'_>) {
        self.last_hour = Some(at.hour);
        let started = self.carried.read_start(&at.input(15));
        let held = at.holders();
        let (links, orders, groups, headers) = (at.input(2), at.input(3), at.input(4), at.input(5));
        let own = self.ledger != Ledger::Enemy;
        let listed = own.then(|| at.input(6));
        let dropped = own.then(|| at.input(7));
        let enemy = (!own).then(|| at.input(8));
        let reads = own.then(|| at.input(9));
        let variants = (!self.by_group).then(|| at.input(10));
        let lexical = (!self.by_group).then(|| at.input(11));
        let needed: [Option<&In<'_>>; 8] = [
            Some(&links),
            Some(&orders),
            Some(&groups),
            Some(&headers),
            listed.as_ref(),
            dropped.as_ref(),
            reads.as_ref(),
            enemy.as_ref(),
        ];
        let moved = needed.iter().flatten().any(|input| input.moved);
        for input in needed.into_iter().flatten() {
            if !input.complete() {
                if !self.refused || moved {
                    self.refuse(&input.refusal());
                }
                return;
            }
        }
        let stale = self.stale;
        let ledger = self.ledger;
        let held_changed = held.whole() || !held.changed().is_empty();
        let mut dirty_all = stale || held_changed || started;
        let mut dirty_countries: BTreeSet<u32> = BTreeSet::new();
        dirty_all |= self.armies.update(&links, &orders, &groups, stale);
        let header_date = self.header_date;
        if headers.whole || stale {
            self.headers.update_filtered(
                &headers,
                stale,
                |k| ((k >> 72) as u32, (k >> 40) as u32, (k >> 32) as u8, k as u32),
                |k| ledger.holds(k.2),
                |rows, row| rows.number(header_date, row).and_then(|v| i32::try_from(v).ok()),
            );
            dirty_all = true;
        } else {
            for &(_, k) in headers.deleted() {
                let key = ((k >> 72) as u32, (k >> 40) as u32, (k >> 32) as u8, k as u32);
                if ledger.holds(key.2) && self.headers.rows.remove(&key).is_some() {
                    dirty_countries.insert(key.0);
                }
            }
            for (row, k) in headers.touched() {
                let key = ((k >> 72) as u32, (k >> 40) as u32, (k >> 32) as u8, k as u32);
                if !ledger.holds(key.2) {
                    continue;
                }
                match headers.number(header_date, row).and_then(|v| i32::try_from(v).ok()) {
                    Some(v) => {
                        if self.headers.rows.get(&key) != Some(&v) {
                            self.headers.rows.insert(key, v);
                            dirty_countries.insert(key.0);
                        }
                    }
                    None => {
                        if self.headers.rows.remove(&key).is_some() {
                            dirty_countries.insert(key.0);
                        }
                    }
                }
            }
        }
        if own {
            let listed = listed.as_ref().expect("own ledger reads listed equipment");
            let dropped = dropped.as_ref().expect("own ledger reads dropped equipment");
            let reads = reads.as_ref().expect("own ledger reads slice reads");
            dirty_all |= self.listed.update(listed, stale, ledger, self.listed_cols, &mut dirty_countries);
            dirty_all |= self.dropped.update(dropped, stale, ledger, self.dropped_cols, &mut dirty_countries);
            let read_hour = self.read_hour;
            let equipment_table = TableId::CombatLogEquipment.index() as u32;
            if reads.whole || stale {
                self.reads.update_filtered(
                    reads,
                    stale,
                    |k| ((k >> 32) as u32, k as u32),
                    |k| k.0 == equipment_table,
                    |rows, row| rows.number(read_hour, row).and_then(|v| i32::try_from(v).ok()),
                );
                dirty_all = true;
            } else {
                for &(_, k) in reads.deleted() {
                    let key = ((k >> 32) as u32, k as u32);
                    if key.0 == equipment_table && self.reads.rows.remove(&key).is_some()
                        && self.read_bounds.get(&key.1).is_some_and(|b| b.invalidated(None))
                    {
                        dirty_countries.insert(key.1);
                    }
                }
                for (row, k) in reads.touched() {
                    let key = ((k >> 32) as u32, k as u32);
                    if key.0 != equipment_table {
                        continue;
                    }
                    let next = reads.number(read_hour, row).and_then(|v| i32::try_from(v).ok());
                    let prev = match next {
                        Some(v) => self.reads.rows.insert(key, v),
                        None => self.reads.rows.remove(&key),
                    };
                    if prev != next && self.read_bounds.get(&key.1).is_some_and(|b| b.invalidated(next)) {
                        dirty_countries.insert(key.1);
                    }
                }
            }
        } else {
            let enemy = enemy.as_ref().expect("enemy ledger reads enemy equipment");
            let cols = self.enemy_cols;
            if enemy.whole || stale {
                self.enemy.update(enemy, stale, |k| ((k >> 96) as u32, (k >> 64) as u32, (k >> 32) as u32, k as u32), |rows, row| {
                    Some((rows.number(cols[0], row).and_then(|v| u64::try_from(v).ok()), rows.number(cols[1], row)))
                });
                dirty_all = true;
            } else {
                for &(_, k) in enemy.deleted() {
                    let key = ((k >> 96) as u32, (k >> 64) as u32, (k >> 32) as u32, k as u32);
                    if self.enemy.rows.remove(&key).is_some() {
                        dirty_countries.insert(key.0);
                    }
                }
                for (row, k) in enemy.touched() {
                    let key = ((k >> 96) as u32, (k >> 64) as u32, (k >> 32) as u32, k as u32);
                    let value = (enemy.number(cols[0], row).and_then(|v| u64::try_from(v).ok()), enemy.number(cols[1], row));
                    if self.enemy.rows.get(&key) != Some(&value) {
                        self.enemy.rows.insert(key, value);
                        dirty_countries.insert(key.0);
                    }
                }
            }
        }
        if let (Some(variants), Some(lexical)) = (variants.as_ref(), lexical.as_ref())
            && (variants.whole || lexical.whole || !variants.quiet() || !lexical.quiet())
        {
            self.type_cache.clear();
            dirty_all = true;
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
            dirty_all = true;
        }
        let (logged, logged_changed) = self.armies.logged_cached(&at.input(12), &at.input(13), &at.input(14), stale);
        dirty_all |= self.carried.note_logged(at.hour, logged, held.holding(), stale || held_changed || logged_changed);
        if dirty_all || self.carried.due(at.hour) {
            self.rebuild(held.holding(), variants.as_ref(), lexical.as_ref(), at.hour, None);
        } else if !dirty_countries.is_empty() {
            self.rebuild(held.holding(), variants.as_ref(), lexical.as_ref(), at.hour, Some(&dirty_countries));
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

    fn shed(&mut self) {
        self.carried.shrink_excess();
        self.type_cache.clear();
        self.type_cache.shrink_to_fit();
        self.read_bounds.shrink_to_fit();
    }

    fn next_wake(&self) -> Option<i32> {
        if self.stale || self.refused {
            return Some(i32::MIN);
        }
        let Some(hour) = self.last_hour else {
            return Some(i32::MIN);
        };
        let month = month_index(hour);
        let last = month_last_hour(month);
        Some(if hour < last { last } else { game_model::calendar::month_first_hour(month + 1) })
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
        self.read_bounds.clear();
        self.type_cache.clear();
        self.refused = self.carried.shown_view().missing().is_some();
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
        self.read_bounds.clear();
        self.type_cache.clear();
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
}

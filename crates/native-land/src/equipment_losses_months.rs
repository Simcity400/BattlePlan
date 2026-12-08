use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holding, Hour, In, Input, Seed, Stored};
use dataset::keyed::{Keyed, NameKey};
use dataset::rows::reason;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, ParamSpec, Shape, State};
use game_model::calendar::{month_index, month_last_hour};
use replay_data::rows::{COMBAT_LOG_VARIANT_TYPE, TableId};
use widget_data::{Fixed, Value};

use crate::losses_month_totals::{ARMY_INPUTS, Armies, Carried, Id, MONTH, Mirror, NAME, PART, Rows, SLOT, WHOLE_MONTH, equipment_type_key, unclassified_key, whole_month_key};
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
    version: 2,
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
type Entry = (u32, u32, u8, u16, u32);
type Amounts = (Option<i32>, Option<i64>);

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
    parts: HashMap<u64, (String, NameKey)>,
}

impl Rollup {
    fn add(&mut self, slot: u32, month: i32, part: (u64, String, NameKey), amount: Option<i64>) {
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
        for (&(slot, month), why) in &self.unknown {
            rows.insert((slot, month, WHOLE_MONTH), (String::new(), whole_month_key(), Value::NotRecorded(reason(why))));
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
                rows.insert((slot, month, WHOLE_MONTH), (String::new(), whole_month_key(), Value::known(Fixed::ZERO)));
            }
        }
        rows
    }
}

pub struct EquipmentMonths {
    definitions: Arc<Definitions>,
    ledger: Ledger,
    by_group: bool,
    carried: Carried,
    armies: Armies,
    headers: Mirror<(u32, u32, u8, u32), i32>,
    listed: Mirror<Entry, Amounts>,
    dropped: Mirror<Entry, Amounts>,
    enemy: Mirror<(u32, u32, u32, u32), (Option<u64>, Option<i64>)>,
    reads: Mirror<(u32, u32), i32>,
    stale: bool,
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

fn amounts(cols: [usize; 2]) -> impl Fn(&In<'_>, u32) -> Option<Amounts> {
    move |rows, row| Some((rows.number(cols[0], row).and_then(|v| i32::try_from(v).ok()), rows.number(cols[1], row)))
}

impl EquipmentMonths {
    pub fn new(facts: &Facts, ledger: Ledger, by_group: bool) -> Self {
        Self {
            definitions: Arc::clone(&facts.definitions),
            ledger,
            by_group,
            carried: Carried::new(Arc::clone(&facts.names), &COLUMNS),
            armies: Armies::new(),
            headers: Mirror::default(),
            listed: Mirror::default(),
            dropped: Mirror::default(),
            enemy: Mirror::default(),
            reads: Mirror::default(),
            stale: true,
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

    fn refuse(&mut self, why: &str) {
        self.armies.clear();
        self.headers.rows.clear();
        self.listed.rows.clear();
        self.dropped.rows.clear();
        self.enemy.rows.clear();
        self.reads.rows.clear();
        self.stale = true;
        self.refused = true;
        self.carried.refuse(Some(why));
    }

    fn type_part(&self, variants: &In<'_>, lexical: &In<'_>, variant: u64, memo: &mut HashMap<u64, (u64, String, NameKey)>) -> (u64, String, NameKey) {
        if let Some(part) = memo.get(&variant) {
            return part.clone();
        }
        let archetype = || -> Result<String, String> {
            if !variants.complete() {
                return Err(variants.refusal(TableId::VariantDefinitions));
            }
            let token = variants
                .find(u128::from(variant))
                .and_then(|row| variants.number(self.equipment_token, row))
                .and_then(|v| u32::try_from(v).ok())
                .ok_or_else(|| format!("Equipment design {variant} is not defined at this hour"))?;
            let spelling = template::literal(lexical, self.literal, token)?;
            self.definitions.equipment_archetype(&spelling)?.ok_or_else(|| format!("Equipment {spelling} names no equipment type"))
        };
        let part = match archetype() {
            Ok(archetype) => (type_code(&archetype), format!("t:{archetype}"), equipment_type_key(&archetype)),
            Err(why) => (UNCLASSIFIED, "unclassified".to_owned(), unclassified_key(&why)),
        };
        memo.insert(variant, part.clone());
        part
    }

    fn rebuild(&mut self, held: &Holding, variants: &In<'_>, lexical: &In<'_>, hour: i32) {
        let active = self.armies.active(held);
        let equipment_table = TableId::CombatLogEquipment.index() as u32;
        let reads: HashMap<u32, i32> = self.reads.rows.iter().filter(|((table, _), _)| *table == equipment_table).map(|(&(_, owner), &hour)| (owner, hour)).collect();
        let mut arrays: BTreeMap<Array, Vec<i32>> = BTreeMap::new();
        for (&(country, group, kind, _), &date) in &self.headers.rows {
            if kind != ENEMY_KIND && active.contains_key(&(country, group)) {
                arrays.entry((country, group, kind)).or_default().push(date);
            }
        }
        for dates in arrays.values_mut() {
            dates.sort_unstable();
        }
        let mut memo: HashMap<u64, (u64, String, NameKey)> = HashMap::new();
        let mut rollup = Rollup::default();
        for (&(country, group, kind, ordinal), &date) in &self.headers.rows {
            let Some(&(slot, handle)) = active.get(&(country, group)) else { continue };
            if !self.ledger.holds(kind) {
                continue;
            }
            let month = month_index(date);
            let mut part = |variant: u64| -> (u64, String, NameKey) {
                if self.by_group {
                    let group = self.armies.group_of(handle);
                    (group, Armies::group_text(group), self.armies.group_key(group))
                } else {
                    self.type_part(variants, lexical, variant, &mut memo)
                }
            };
            if kind == ENEMY_KIND {
                let held_rows: Vec<(Option<u64>, Option<i64>)> = self.enemy.rows.range((country, group, ordinal, 0)..=(country, group, ordinal, u32::MAX)).map(|(_, &v)| v).collect();
                if held_rows.is_empty() {
                    rollup.recorded.insert((slot, month));
                }
                for (variant, amount) in held_rows {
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
                continue;
            }
            let range = (country, group, kind, 0, 0)..=(country, group, kind, u16::MAX, u32::MAX);
            let listed: Vec<(u32, Option<i64>)> = self.listed.rows.range(range.clone()).filter(|(_, (d, _))| *d == Some(date)).map(|(k, &(_, amount))| (k.4, amount)).collect();
            if !listed.is_empty() {
                for (variant, amount) in listed {
                    let p = part(u64::from(variant) << 32 | u64::from(COMBAT_LOG_VARIANT_TYPE));
                    rollup.add(slot, month, p, amount);
                }
                continue;
            }
            let Some(&read) = reads.get(&country) else {
                rollup.unknown.entry((slot, month)).or_insert(NO_READ_YET);
                continue;
            };
            if date > read {
                rollup.unknown.entry((slot, month)).or_insert(AFTER_READ);
                continue;
            }
            let kept: Vec<(u32, Option<i64>)> = self.dropped.rows.range(range).filter(|(_, (d, _))| *d == Some(date)).map(|(k, &(_, amount))| (k.4, amount)).collect();
            if !kept.is_empty() {
                for (variant, amount) in kept {
                    let p = part(u64::from(variant) << 32 | u64::from(COMBAT_LOG_VARIANT_TYPE));
                    rollup.add(slot, month, p, amount);
                }
                continue;
            }
            let dates = arrays.get(&(country, group, kind)).map_or(&[][..], Vec::as_slice);
            let newer = dates[dates.partition_point(|&d| d <= date)..].iter().take_while(|&&d| d <= read).count();
            if newer <= 1 {
                rollup.recorded.insert((slot, month));
            } else {
                rollup.unknown.entry((slot, month)).or_insert(UNWITNESSED);
            }
        }
        self.carried.publish(hour, rollup.rows());
    }
}

impl Fold for EquipmentMonths {
    fn hour(&mut self, at: &Hour<'_>) {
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
        let mut dirty = stale || held.whole() || !held.changed().is_empty();
        dirty |= self.armies.update(&links, &orders, &groups, stale);
        let header_date = self.header_date;
        dirty |= self.headers.update(&headers, stale, |k| ((k >> 72) as u32, (k >> 40) as u32, (k >> 32) as u8, k as u32), |rows, row| rows.number(header_date, row).and_then(|v| i32::try_from(v).ok()));
        if own {
            dirty |= self.listed.update(&listed, stale, entry_key, amounts(self.listed_cols));
            dirty |= self.dropped.update(&dropped, stale, entry_key, amounts(self.dropped_cols));
            let read_hour = self.read_hour;
            dirty |= self.reads.update(&reads, stale, |k| ((k >> 32) as u32, k as u32), |rows, row| rows.number(read_hour, row).and_then(|v| i32::try_from(v).ok()));
        } else {
            let cols = self.enemy_cols;
            dirty |= self.enemy.update(&enemy, stale, |k| ((k >> 96) as u32, (k >> 64) as u32, (k >> 32) as u32, k as u32), |rows, row| {
                Some((rows.number(cols[0], row).and_then(|v| u64::try_from(v).ok()), rows.number(cols[1], row)))
            });
        }
        if !self.by_group {
            dirty |= variants.whole || lexical.whole || !variants.quiet() || !lexical.quiet();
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
        if dirty || month_last_hour(month_index(at.hour)) == at.hour {
            self.rebuild(held.holding(), &variants, &lexical, at.hour);
        }
    }

    fn gap(&mut self, why: &str) {
        self.refuse(why);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.armies.settle();
        self.carried.take(out)
    }

    fn settle(&mut self) -> bool {
        self.armies.settle();
        self.carried.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.carried.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.carried.fault()
    }

    fn shown(&self) -> &State {
        self.carried.shown()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.carried.export(out) && self.armies.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.carried.import(records)?;
        self.armies.import(records)?;
        self.refused = self.carried.shown().missing.is_some();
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

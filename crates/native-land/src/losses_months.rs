use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::campaign::Start;
use dataset::fold::{self, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::handover::Scalars;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, handover};
use widget_data::model::CodecError;

use crate::losses_month_totals::{LOGGING_UNREAD, NOT_LOGGED, READ_LATE};
use game_model::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};
use replay_data::rows::TableId;
use views::series::part_key;

pub(crate) const GROUND_PART: u32 = 0;
pub(crate) const AIR_PART: u32 = 1;
pub(crate) const NAVY_PART: u32 = 2;

pub const ABSENT: &str = "This country was not held at this hour";
const DATE_NOT_RECORDED: &str = "A manpower loss had no recorded date at this hour";
const GROUND_NOT_RECORDED: &str = "Ground manpower losses were not recorded at this hour";
const AIR_NOT_RECORDED: &str = "Air manpower losses were not recorded at this hour";
const NAVY_NOT_RECORDED: &str = "Navy manpower losses were not recorded at this hour";

pub(crate) const GROUND_COL: ColumnSpec = ColumnSpec::new(
    "ground",
    CellKind::Value,
    "Army manpower lost to enemy ground forces in the current calendar month across surviving armies (32-bit wrapping sum as the game computes it)",
)
.label("Enemy Ground Forces")
.unit("Casualties");

pub(crate) const AIR_COL: ColumnSpec = ColumnSpec::new(
    "air",
    CellKind::Value,
    "Army manpower lost to enemy aircraft in the current calendar month across surviving armies (32-bit wrapping sum as the game computes it)",
)
.label("Enemy Aircraft")
.unit("Casualties");

pub(crate) const NAVY_COL: ColumnSpec = ColumnSpec::new(
    "navy",
    CellKind::Value,
    "Army manpower lost to the enemy navy in the current calendar month across surviving armies (32-bit wrapping sum as the game computes it)",
)
.label("Enemy Navy")
.unit("Casualties");

pub(crate) static LOSSES_MONTHS: Descriptor = Descriptor {
    name: "land.losses-months",
    version: 7,
    title: "Army manpower losses by month and source",
    shape: Shape::Series,
    key: "(slot << 32) | part: the holder's slot (the slot of world.countries' TAG#slot rows) and the loss source (0 ground, 1 air, 2 navy)",
    columns: &[GROUND_COL, AIR_COL, NAVY_COL],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is dark while TagHolders, CountryLinks, OrdersGroups, CombatLogGroups or CombatLogManpower is not complete; a combat log row without a recorded date or loss count makes that country's source not recorded with its reason; armies absent from OrdersGroups, army groups, and countries with no recorded link are left out as the game's combat log leaves them out; the game writes only a combat a player's country fights in into the combat logs, so at an hour a slot is neither the local player's country (or, when there is none, the observed country LocalPlayer names) nor another player's, or Players is not complete or neither CombatLogState nor LocalPlayer names the viewing country, the slot reads at least what the log holds for its month so far, and not recorded where the log holds nothing, with that reason",
};

pub static DATASET: StreamDataset = StreamDataset {
    descriptor: &LOSSES_MONTHS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
        Input { table: TableId::OrdersGroups, columns: &["is_army_group"], keyed: false },
        Input { table: TableId::CombatLogGroups, columns: &[], keyed: false },
        Input { table: TableId::CombatLogManpower, columns: &["date", "losses_0", "losses_1", "losses_2"], keyed: false },
        crate::losses_month_totals::LOGGING_INPUTS[0],
        crate::losses_month_totals::LOGGING_INPUTS[1],
        crate::losses_month_totals::LOGGING_INPUTS[2],
        dataset::campaign::INPUT,
    ],
    kind: Kind::Series,
    seed: Seed::BranchStart,
    open: |_, facts| Box::new(LossesMonths::new(Start::new(&facts.definitions))),
    stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::None, dataset::form::Served::Hours)),
};

const START: u8 = handover::OWN + 1;

pub fn month_bucket(hour: i32) -> i32 {
    let elapsed = i64::from(hour) - i64::from(HOUR_EPOCH);
    let days = elapsed.div_euclid(i64::from(HOURS_PER_DAY));
    let year = days.div_euclid(i64::from(DAYS_PER_YEAR));
    let mut day = days.rem_euclid(i64::from(DAYS_PER_YEAR)) as i32;
    let mut month = 0i32;
    while month < 11 && day >= MONTH_LENGTHS[month as usize] {
        day -= MONTH_LENGTHS[month as usize];
        month += 1;
    }
    (year * 12 + i64::from(month)) as i32
}

pub fn month_last_hour(hour: i32) -> i32 {
    let month = month_bucket(hour);
    let (year, index) = (month.div_euclid(12), month.rem_euclid(12));
    let through: i64 = MONTH_LENGTHS.iter().take(usize::try_from(index).unwrap_or(0) + 1).map(|&days| i64::from(days)).sum();
    let days = i64::from(year) * i64::from(DAYS_PER_YEAR) + through;
    i32::try_from(i64::from(HOUR_EPOCH) + days * i64::from(HOURS_PER_DAY) - 1).unwrap_or(i32::MAX)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ManpowerRow {
    date: Option<i32>,
    losses: [Option<i32>; 3],
}

fn read_manpower(rows: &In<'_>, cols: [usize; 4], row: u32) -> ManpowerRow {
    ManpowerRow {
        date: rows.number(cols[0], row).and_then(|v| i32::try_from(v).ok()),
        losses: [
            rows.number(cols[1], row).and_then(|v| i32::try_from(v).ok()),
            rows.number(cols[2], row).and_then(|v| i32::try_from(v).ok()),
            rows.number(cols[3], row).and_then(|v| i32::try_from(v).ok()),
        ],
    }
}

fn decode_group_key(key: u128) -> (u32, u64) {
    ((key >> 64) as u32, key as u64)
}

fn decode_manpower_key(key: u128) -> (u32, u32, u32) {
    ((key >> 64) as u32, (key >> 32) as u32, key as u32)
}

pub(crate) struct LossesMonths {
    out: SeriesOut,
    holding: Holding,
    links: HashMap<u32, u32>,
    armies: HashMap<u64, bool>,
    groups: BTreeSet<(u32, u64)>,
    manpower: BTreeMap<(u32, u32, u32), ManpowerRow>,
    active: HashMap<(u32, u32), u32>,
    armies_of: HashMap<u32, Vec<(u32, u32)>>,
    last_month: Option<i32>,
    stale: bool,
    month: Option<(i32, i32)>,
    unlogged: BTreeMap<u32, bool>,
    told: Scalars,
    link_col: usize,
    is_group_col: usize,
    mp_cols: [usize; 4],
    logging: crate::losses_month_totals::Logging,
    start: Start,
}

impl LossesMonths {
    pub fn new(start: Start) -> Self {
        Self {
            start,
            out: SeriesOut::new(ABSENT),
            holding: Holding::default(),
            links: HashMap::new(),
            armies: HashMap::new(),
            groups: BTreeSet::new(),
            manpower: BTreeMap::new(),
            active: HashMap::new(),
            armies_of: HashMap::new(),
            last_month: None,
            stale: true,
            month: None,
            unlogged: BTreeMap::new(),
            told: Scalars::default(),
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            is_group_col: fold::column(TableId::OrdersGroups, "is_army_group"),
            mp_cols: [
                fold::column(TableId::CombatLogManpower, "date"),
                fold::column(TableId::CombatLogManpower, "losses_0"),
                fold::column(TableId::CombatLogManpower, "losses_1"),
                fold::column(TableId::CombatLogManpower, "losses_2"),
            ],
            logging: crate::losses_month_totals::Logging::new(),
        }
    }

    fn note_logged(&mut self, hour: i32, month: i32, state: &In<'_>, players: &In<'_>, local: &In<'_>) -> bool {
        let mut changed = false;
        if self.month.map(|(held, _)| held) != Some(month) {
            self.month = Some((month, hour));
            self.unlogged.clear();
            changed = true;
        }
        let logged: Option<BTreeSet<u32>> = self.logging.countries(state, players, local).map(|raws| raws.into_iter().filter_map(|raw| self.links.get(&raw).copied()).collect());
        for slot in self.holding.slots() {
            let unread = match &logged {
                Some(logged) if logged.contains(&slot) => continue,
                Some(_) => false,
                None => true,
            };
            if let std::collections::btree_map::Entry::Vacant(entry) = self.unlogged.entry(slot) {
                entry.insert(unread);
                changed = true;
            }
        }
        changed
    }

    fn read_late(&self) -> bool {
        self.month.is_some_and(|(month, from)| month_bucket(from.saturating_sub(HOURS_PER_DAY)) == month && !self.start.began_by(i64::from(from)))
    }

    fn memory_record(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.opt(&self.month, |w, &(month, from)| {
                w.i64(i64::from(month));
                w.i64(i64::from(from));
            });
            w.usize(self.unlogged.len());
            for (&slot, &unread) in &self.unlogged {
                w.u64(u64::from(slot));
                w.bool(unread);
            }
        })
    }

    fn reset_inputs(&mut self) {
        self.links.clear();
        self.armies.clear();
        self.groups.clear();
        self.manpower.clear();
        self.last_month = None;
        self.stale = true;
    }

    fn list_active_armies(&mut self) {
        self.active.clear();
        self.armies_of.clear();
        for &(country, handle) in &self.groups {
            if self.armies.get(&handle) != Some(&false) {
                continue;
            }
            if let Some(&slot) = self.links.get(&country) {
                let army = (country, (handle >> 32) as u32);
                if self.active.insert(army, slot).is_none() {
                    self.armies_of.entry(slot).or_default().push(army);
                }
            }
        }
    }

    fn losses_of(&self, slot: u32, month: i32) -> [Result<i32, &'static str>; 3] {
        let mut sums = [Ok(0_i32); 3];
        for &(country, army) in self.armies_of.get(&slot).into_iter().flatten() {
            for (_, entry) in self.manpower.range((country, army, 0)..=(country, army, u32::MAX)) {
                let Some(date) = entry.date else { return [Err(DATE_NOT_RECORDED); 3] };
                if month_bucket(date) != month {
                    continue;
                }
                for ((sum, lost), why) in sums.iter_mut().zip(entry.losses).zip([GROUND_NOT_RECORDED, AIR_NOT_RECORDED, NAVY_NOT_RECORDED]) {
                    *sum = sum.and_then(|sum| lost.map(|lost| sum.wrapping_add(lost)).ok_or(why));
                }
            }
        }
        sums
    }

    fn emit_all(&mut self, month: i32) {
        let live: BTreeSet<u32> = self.holding.slots().into_iter().filter(|&slot| self.holding.held(slot)).collect();
        let gone: Vec<u64> = self
            .out
            .keys()
            .filter(|&key| {
                let (slot, _) = views::series::split(key);
                u32::try_from(slot).is_ok_and(|s| !live.contains(&s))
            })
            .collect();
        for key in gone {
            self.out.gone(key);
        }
        self.emit(live, month);
    }

    fn emit(&mut self, slots: BTreeSet<u32>, month: i32) {
        let late = self.read_late();
        for slot in slots {
            let keys = [
                part_key(u64::from(slot), GROUND_PART),
                part_key(u64::from(slot), AIR_PART),
                part_key(u64::from(slot), NAVY_PART),
            ];
            let unlogged = if late { Some(READ_LATE) } else { self.unlogged.get(&slot).map(|&unread| if unread { LOGGING_UNREAD } else { NOT_LOGGED }) };
            for (key, value) in keys.into_iter().zip(self.losses_of(slot, month)) {
                let reading = match (value, unlogged) {
                    (Ok(0), Some(why)) => Reading::Missing(Arc::from(why)),
                    (Ok(v), Some(why)) => Reading::AtLeast(i64::from(v), Arc::from(why)),
                    (Ok(v), None) => Reading::Value(i64::from(v)),
                    (Err(why), _) => Reading::Missing(Arc::from(why)),
                };
                self.out.set(key, reading);
            }
        }
    }
}

impl Stream for LossesMonths {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        let started = self.start.read(&at.input(9));
        let rekeyed = self.holding.update(&at.input(0), &at.input(1));
        let (links, orders, groups, manpower) = (at.input(2), at.input(3), at.input(4), at.input(5));
        for input in [
            &links,
            &orders,
            &groups,
            &manpower,
        ] {
            if !input.complete() {
                self.reset_inputs();
                self.out.dark(Dark::Blind(Arc::from(input.refusal())));
                return;
            }
        }

        let mut dirty = self.stale || !rekeyed.is_empty() || started;
        let mut moved: BTreeSet<(u32, u32)> = BTreeSet::new();

        if links.whole || self.stale {
            self.links = links
                .rows()
                .into_iter()
                .filter_map(|(row, key)| Some((key as u32, u32::try_from(links.number(self.link_col, row)?).ok()?)))
                .collect();
            dirty = true;
        } else {
            for &(_, key) in links.deleted() {
                self.links.remove(&(key as u32));
                dirty = true;
            }
            for (row, key) in links.touched() {
                match links.number(self.link_col, row).and_then(|v| u32::try_from(v).ok()) {
                    Some(slot) => {
                        self.links.insert(key as u32, slot);
                    }
                    None => {
                        self.links.remove(&(key as u32));
                    }
                }
                dirty = true;
            }
        }

        if orders.whole || self.stale {
            self.armies = orders
                .rows()
                .into_iter()
                .filter_map(|(row, key)| Some((key as u64, orders.number(self.is_group_col, row)? != 0)))
                .collect();
            dirty = true;
        } else {
            for &(_, key) in orders.deleted() {
                self.armies.remove(&(key as u64));
                dirty = true;
            }
            for (row, key) in orders.touched() {
                match orders.number(self.is_group_col, row) {
                    Some(flag) => {
                        self.armies.insert(key as u64, flag != 0);
                    }
                    None => {
                        self.armies.remove(&(key as u64));
                    }
                }
                dirty = true;
            }
        }

        if groups.whole || self.stale {
            self.groups = groups.rows().into_iter().map(|(_, key)| decode_group_key(key)).collect();
            dirty = true;
        } else {
            for &(_, key) in groups.deleted() {
                self.groups.remove(&decode_group_key(key));
                dirty = true;
            }
            for (_, key) in groups.touched() {
                self.groups.insert(decode_group_key(key));
                dirty = true;
            }
        }

        if manpower.whole || self.stale {
            self.manpower = manpower
                .rows()
                .into_iter()
                .map(|(row, key)| (decode_manpower_key(key), read_manpower(&manpower, self.mp_cols, row)))
                .collect();
            dirty = true;
        } else {
            for &(_, key) in manpower.deleted() {
                let (country, army, leader) = decode_manpower_key(key);
                self.manpower.remove(&(country, army, leader));
                moved.insert((country, army));
            }
            for (row, key) in manpower.touched() {
                let (country, army, leader) = decode_manpower_key(key);
                self.manpower.insert((country, army, leader), read_manpower(&manpower, self.mp_cols, row));
                moved.insert((country, army));
            }
        }
        self.stale = false;

        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }

        let month = month_bucket(at.hour);
        if self.last_month != Some(month) {
            self.last_month = Some(month);
            dirty = true;
        }
        dirty |= self.note_logged(at.hour, month, &at.input(6), &at.input(7), &at.input(8));

        let lit = self.out.lit();
        if lit || dirty {
            self.list_active_armies();
            self.emit_all(month);
        } else {
            let slots = moved.iter().filter_map(|army| self.active.get(army).copied()).filter(|&slot| self.holding.held(slot)).collect();
            self.emit(slots, month);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.holding = Holding::default();
        self.reset_inputs();
        self.month = None;
        self.unlogged.clear();
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(handover::OWN, 0), self.memory_record().as_slice());
        self.start.export(START, out);
        self.out.export(handover::SERIES, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES, handover::OWN, START])?;
        self.told.import();
        self.start.import(START, records)?;
        self.month = None;
        self.unlogged.clear();
        for (_, bytes) in handover::of(records, handover::OWN) {
            (self.month, self.unlogged) = handover::read("land losses months' month memory", bytes, |r| {
                let month = r.opt(|r| {
                    let month = i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?;
                    Ok((month, i32::try_from(r.i64()?).map_err(|_| CodecError::BadNumber)?))
                })?;
                let count = r.usize()?;
                let mut unlogged = BTreeMap::new();
                for _ in 0..count {
                    let slot = u32::try_from(r.u64()?).map_err(|_| CodecError::BadNumber)?;
                    unlogged.insert(slot, r.bool()?);
                }
                Ok((month, unlogged))
            })?;
        }
        self.out.import(handover::SERIES, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let memory = self.told.changed(handover::key(handover::OWN, 0), self.memory_record(), out);
        let start = self.start.changed(START, out);
        let series = self.out.changed(handover::SERIES, out);
        memory && start && series
    }
}

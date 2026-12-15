use std::collections::{BTreeMap, BTreeSet, HashMap};

use dataset::banked::Banked;
use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, In, Input, Seed, Stored};
use dataset::handover::{self, Kept};
use dataset::rows::{Population, reason};
use dataset::uncounted::Uncounted;
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, NAME, PAINT, Shape, Shown, State, TAG};
use replay_data::rows::{BombingTotalRow, BuildingBombingDamageCause, TableId};

use crate::bombing::MISSED_HOURS;
use widget_data::model::{Cell, CodecError, Column, Reader, Writer};
use widget_data::{Bound, Fixed, Format, NumberFormat, Value};

pub const TAKEN_COL: ColumnSpec = ColumnSpec::new(
    "taken",
    CellKind::Value,
    "Cumulative applied aircraft bombing damage suffered across all buildings and states, in ten-millionths of a building level",
)
.label("Damage Suffered")
.unit("Building Levels")
.decimals(7);

pub const DEALT_COL: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "Cumulative applied aircraft bombing damage inflicted across all buildings and states, in ten-millionths of a building level",
)
.label("Damage Inflicted")
.unit("Building Levels")
.decimals(7);

pub static BOMBING_TOTALS: Descriptor = Descriptor {
    name: "air.bombing-totals",
    version: 8,
    title: "Bombing damage totals by country",
    shape: Shape::Table,
    key: "The holder's tag and recorded slot (TAG#slot); one row per country held at the hour, or with recorded aircraft bombing totals",
    columns: &[NAME, PAINT, ART, TAG, TAKEN_COL, DEALT_COL],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused while TagHolders or BombingTotals is not complete; unattributed bombing totals (slot = u32::MAX) that name a country count for the slot that country holds, and those that name none mark every country's affected totals as at-least lower bounds (with Population.refused); an unsupported bombing cause marks affected totals as at-least lower bounds with its named reason; an overflowed or unrecorded total cell is not recorded; a held country with no aircraft bombing totals bombed and was bombed by nothing the recorder counted, so its totals are zero. The recorder counts BombingTotals from zero at each run; a carried join hands this fold the branch's totals so far and they are added to the new run's. Once BuildingBombingDamage has been complete in the branch, a gap, a missed hour at a load, an incomplete read, or an aircraft bombing event without complete country links makes all subsequent totals lower bounds. The reason names what it may miss and when: a load whose run starts at an hour its parent read and was not handed the parent's reading of it (a run handed it misses nothing, as the game runs no hour while paused, ADR 0904), hours not recorded, or hours read only in part",
};

const FIELDS: [&str; 2] = ["dealt", "taken"];

pub static DATASET: Dataset = Dataset {
    descriptor: &BOMBING_TOTALS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::BombingTotals, columns: &FIELDS, keyed: false },
        Input { table: TableId::BuildingBombingDamage, columns: &["cause"], keyed: false },
        Input { table: TableId::CountryLinks, columns: &[], keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(BombingTotals::new(), facts, DATASET.inputs),
};

pub const ABSENT: &str = "Bombing damage was not recorded for this country at this hour";

const SCALARS: u8 = handover::OWN;
const RAW: u8 = handover::OWN + 1;
const BANK: u8 = handover::OWN + 2;
const UNCOUNTED: u8 = BANK + Banked::<RawKey, 4>::PARTS;

type RawKey = (u32, u32, u8);
pub const UNATTRIBUTED_TAKEN: &str = "Some bombing damage since the totals' start has no recorded victim; this country's share of it is not known";
pub const UNATTRIBUTED_DEALT: &str = "Some bombing damage since the totals' start has no recorded attacker; this country's share of it is not known";
pub const UNATTRIBUTED_BOTH: &str = "Some bombing damage since the totals' start has no recorded country; this country's share of it is not known";
pub const UNSUPPORTED_CAUSE: &str = "Some bombing totals carry an unsupported damage cause; whether it is aircraft bombing is not known";
pub const OVERFLOW_WHY: &str = "Bombing damage total overflowed or was not recorded at this hour";
const UNPLACED_WHY: &str = "Some bombing totals could not be placed on a country because who holds a tag is not known at this hour";

fn format_levels() -> Format {
    Format::Number(NumberFormat::new(2))
}

fn build_columns() -> Vec<Column> {
    vec![
        Column::new(NAME.key, NAME.label),
        Column::new(PAINT.key, PAINT.label),
        Column::new(ART.key, ART.label),
        Column::new(TAG.key, TAG.label),
        Column::new(TAKEN_COL.key, TAKEN_COL.label).format(format_levels()),
        Column::new(DEALT_COL.key, DEALT_COL.label).format(format_levels()),
    ]
}

fn fixed7(raw: i128, missing: u32, partial: Option<&str>) -> Value {
    if missing > 0 {
        return Value::NotRecorded(reason(OVERFLOW_WHY));
    }
    match Fixed::new(raw, 7) {
        Ok(fixed) => match partial {
            Some(why) => Value::partial(fixed, reason(why), Bound::AtLeast),
            None => Value::known(fixed),
        },
        Err(_) => Value::NotRecorded(reason(OVERFLOW_WHY)),
    }
}

fn join_reasons(first: Option<&'static str>, second: Option<&'static str>) -> Option<String> {
    join_all(&[first, second])
}

fn join_all(reasons: &[Option<&str>]) -> Option<String> {
    let given: Vec<&str> = reasons.iter().flatten().copied().collect();
    (!given.is_empty()).then(|| given.join("; "))
}


fn decode_key(key: u128) -> (u32, u32, u8) {
    ((key >> 40) as u32, (key >> 8) as u32, key as u8)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CauseKind {
    Air,
    Unsupported,
    Ignored,
}

fn classify_cause(cause: u8) -> CauseKind {
    match BuildingBombingDamageCause::try_from(cause) {
        Ok(BuildingBombingDamageCause::AirMission | BuildingBombingDamageCause::AirNaval) => CauseKind::Air,
        Ok(BuildingBombingDamageCause::Unknown) | Err(_) => CauseKind::Unsupported,
        Ok(_) => CauseKind::Ignored,
    }
}

fn has_air_damage(events: &In<'_>) -> bool {
    let cause = fold::column(TableId::BuildingBombingDamage, "cause");
    events.touched().into_iter().any(|(row, _)| {
        events.number(cause, row).is_none_or(|raw| classify_cause(raw as u8) != CauseKind::Ignored)
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RawEntry {
    dealt: Option<i128>,
    taken: Option<i128>,
    kind: CauseKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct HolderTotals {
    dealt_sum: i128,
    dealt_missing: u32,
    taken_sum: i128,
    taken_missing: u32,
    air_rows: u32,
    unsupported_rows: u32,
}

fn put_raw(entry: &RawEntry, w: &mut Writer) {
    w.opt(&entry.dealt, |w, v| w.i128(*v));
    w.opt(&entry.taken, |w, v| w.i128(*v));
}

fn raw_of(r: &mut Reader<'_>) -> Result<RawEntry, CodecError> {
    Ok(RawEntry { dealt: r.opt(|r| r.i128())?, taken: r.opt(|r| r.i128())?, kind: CauseKind::Air })
}

fn banked_of(entry: RawEntry) -> [i64; 4] {
    let part = |value: Option<i128>| value.and_then(|v| i64::try_from(v).ok());
    let (dealt, taken) = (part(entry.dealt), part(entry.taken));
    [dealt.unwrap_or(0), taken.unwrap_or(0), i64::from(dealt.is_none()), i64::from(taken.is_none())]
}

impl HolderTotals {
    fn merged(&self, other: &HolderTotals) -> HolderTotals {
        HolderTotals {
            dealt_sum: self.dealt_sum + other.dealt_sum,
            dealt_missing: self.dealt_missing.saturating_add(other.dealt_missing),
            taken_sum: self.taken_sum + other.taken_sum,
            taken_missing: self.taken_missing.saturating_add(other.taken_missing),
            air_rows: self.air_rows.saturating_add(other.air_rows),
            unsupported_rows: self.unsupported_rows.saturating_add(other.unsupported_rows),
        }
    }

    fn is_empty(&self) -> bool {
        self.air_rows == 0 && self.unsupported_rows == 0
    }

    fn apply(&mut self, entry: RawEntry, sign: i128) {
        match entry.kind {
            CauseKind::Ignored => {}
            CauseKind::Unsupported => {
                if sign > 0 {
                    self.unsupported_rows = self.unsupported_rows.saturating_add(1);
                } else {
                    self.unsupported_rows = self.unsupported_rows.saturating_sub(1);
                }
            }
            CauseKind::Air => {
                if sign > 0 {
                    self.air_rows = self.air_rows.saturating_add(1);
                } else {
                    self.air_rows = self.air_rows.saturating_sub(1);
                }
                match entry.dealt {
                    Some(v) => self.dealt_sum += sign * v,
                    None if sign > 0 => self.dealt_missing = self.dealt_missing.saturating_add(1),
                    None => self.dealt_missing = self.dealt_missing.saturating_sub(1),
                }
                match entry.taken {
                    Some(v) => self.taken_sum += sign * v,
                    None if sign > 0 => self.taken_missing = self.taken_missing.saturating_add(1),
                    None => self.taken_missing = self.taken_missing.saturating_sub(1),
                }
            }
        }
    }
}

pub struct BombingTotals {
    shown: Shown<u32>,
    raw_rows: Kept<RawKey, RawEntry>,
    by_holder: HashMap<(u32, u32), HolderTotals>,
    bank: Banked<RawKey, 4>,
    banked: HashMap<(u32, u32), HolderTotals>,
    uncounted: Uncounted,
    told: handover::Scalars,
    fields: [usize; 2],
    seen_holders: u64,
    global_flags: (bool, bool, bool),
    stale: bool,
    refused: bool,
    events_read: bool,
}

impl Default for BombingTotals {
    fn default() -> Self {
        Self::new()
    }
}

impl BombingTotals {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(build_columns()),
            raw_rows: Kept::new(),
            by_holder: HashMap::new(),
            bank: Banked::default(),
            banked: HashMap::new(),
            uncounted: Uncounted::new(),
            told: handover::Scalars::default(),
            fields: FIELDS.map(|f| fold::column(TableId::BombingTotals, f)),
            seen_holders: u64::MAX,
            global_flags: (false, false, false),
            stale: true,
            refused: false,
            events_read: false,
        }
    }

    fn read_entry(&self, input: &In<'_>, row_slot: u32, kind: CauseKind) -> RawEntry {
        RawEntry {
            dealt: input.number(self.fields[0], row_slot).map(i128::from),
            taken: input.number(self.fields[1], row_slot).map(i128::from),
            kind,
        }
    }

    fn rebank(&mut self) {
        self.banked.clear();
        let banked: Vec<(RawKey, [i64; 4])> = self.bank.banked_keys().filter_map(|key| self.bank.banked(key).map(|counts| (*key, *counts))).collect();
        for ((slot, id, cause), [dealt, taken, dealt_missing, taken_missing]) in banked {
            let entry = RawEntry { dealt: (dealt_missing == 0).then_some(i128::from(dealt)), taken: (taken_missing == 0).then_some(i128::from(taken)), kind: classify_cause(cause) };
            self.banked.entry((slot, id)).or_default().apply(entry, 1);
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| {
            w.bool(self.stale);
            w.bool(self.refused);
            w.bool(self.global_flags.0);
            w.bool(self.global_flags.1);
            w.bool(self.global_flags.2);
            w.bool(self.events_read);
        })
    }

    fn insert_raw(&mut self, key: (u32, u32, u8), entry: RawEntry) -> bool {
        if entry.kind == CauseKind::Ignored {
            return false;
        }
        self.bank.hold(key, banked_of(entry));
        let (slot, id, cause) = key;
        if let Some(old) = self.raw_rows.insert(key, entry).map(|old| RawEntry { kind: classify_cause(cause), ..old }) {
            if old == entry {
                return false;
            }
            if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
                holder.apply(old, -1);
            }
        }
        self.by_holder.entry((slot, id)).or_default().apply(entry, 1);
        true
    }

    fn remove_raw(&mut self, key: (u32, u32, u8)) -> bool {
        self.bank.release(&key);
        let Some(old) = self.raw_rows.remove(&key).map(|old| RawEntry { kind: classify_cause(key.2), ..old }) else {
            return false;
        };
        let (slot, id, _) = key;
        if let Some(holder) = self.by_holder.get_mut(&(slot, id)) {
            holder.apply(old, -1);
            if holder.is_empty() {
                self.by_holder.remove(&(slot, id));
            }
        }
        true
    }

    fn active_totals(&self, holders: &Holders, slot: u32) -> Option<HolderTotals> {
        holders.holding().ids_of_slot(slot).find_map(|id| {
            let keys = [(slot, id), (BombingTotalRow::NONE, id)];
            keys.iter().flat_map(|key| [self.by_holder.get(key), self.banked.get(key)]).flatten().cloned().reduce(|held, next| held.merged(&next))
        })
    }

    fn global_state(&self) -> (bool, bool, bool) {
        let mut taken = false;
        let mut dealt = false;
        let mut unsupported = false;
        for (&(slot, id), totals) in self.by_holder.iter().chain(&self.banked) {
            if slot == BombingTotalRow::NONE {
                unsupported |= totals.unsupported_rows > 0;
                if id == BombingTotalRow::NONE {
                    taken |= totals.taken_missing > 0 || totals.taken_sum != 0;
                    dealt |= totals.dealt_missing > 0 || totals.dealt_sum != 0;
                }
            }
        }
        (taken, dealt, unsupported)
    }

    fn missed(&self) -> Option<String> {
        self.bank.missed().then(|| self.uncounted.reason().unwrap_or_else(|| MISSED_HOURS.to_owned()))
    }

    fn emit_row(&mut self, slot: u32, holders: &Holders, global: (bool, bool, bool), missed: Option<&str>) {
        let held = holders.holding().held(slot).then(HolderTotals::default);
        let (Some(totals), Some(country)) = (self.active_totals(holders, slot).or(held), holders.country(slot)) else {
            self.shown.remove(slot);
            return;
        };
        let unsupported = global.2 || totals.unsupported_rows > 0;
        let taken_why = join_all(&[global.0.then_some(UNATTRIBUTED_TAKEN), unsupported.then_some(UNSUPPORTED_CAUSE), missed]);
        let dealt_why = join_all(&[global.1.then_some(UNATTRIBUTED_DEALT), unsupported.then_some(UNSUPPORTED_CAUSE), missed]);
        let mut cells = Vec::with_capacity(6);
        cells.extend(country.cells.iter().cloned());
        cells.push(Cell::Value(fixed7(totals.taken_sum, totals.taken_missing, taken_why.as_deref())));
        cells.push(Cell::Value(fixed7(totals.dealt_sum, totals.dealt_missing, dealt_why.as_deref())));
        self.shown.set(slot, country.key.clone(), cells);
    }

    fn population(&self, holders: &Holders, global: (bool, bool, bool)) -> Population {
        let holding = holders.holding();
        let mut count = 0_u32;
        let mut any_unsupported = global.2;
        for (&(slot, id), totals) in self.by_holder.iter().chain(&self.banked) {
            any_unsupported |= totals.unsupported_rows > 0;
            if slot == BombingTotalRow::NONE {
                continue;
            }
            let matched = holding.held(slot) && holding.ids_of_slot(slot).any(|held_id| held_id == id);
            if !matched {
                count = count.saturating_add(1);
            }
        }
        let unattr = match (global.0, global.1) {
            (true, true) => Some(UNATTRIBUTED_BOTH),
            (true, false) => Some(UNATTRIBUTED_TAKEN),
            (false, true) => Some(UNATTRIBUTED_DEALT),
            (false, false) => None,
        };
        let refused = join_reasons(unattr, any_unsupported.then_some(UNSUPPORTED_CAUSE))
            .map(|why| reason(&why))
            .or_else(|| (count > 0).then(|| reason(UNPLACED_WHY)))
            .or_else(|| holding.unresolved().map(|why| reason(&why)));
        Population { refused, unplaced: count, breakdown: None }
    }
}

impl Fold for BombingTotals {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holders_in = at.input(0);
        let table = at.input(2);
        let events = at.input(3);
        let links = at.input(4);

        let rekeyed = held.changed();
        let mut touched: BTreeSet<u32> = BTreeSet::new();
        let holders_moved = holding.version() != self.seen_holders;
        self.seen_holders = holding.version();

        let mut all = table.whole || table.moved || held.renamed() || held.whole();
        self.events_read |= events.complete();
        let uncredited = !links.complete() && has_air_damage(&events);
        if (uncredited || (self.events_read && !events.complete())) && !self.uncounted.paused_at_a_taken_up_load(at.hour) {
            all |= self.bank.miss();
            all |= self.uncounted.missed(at.hour);
        }
        if !table.complete() {
            self.raw_rows.clear();
            self.by_holder.clear();
            self.stale = true;
            self.bank.stale();
        } else if table.whole || self.stale {
            let mut next: BTreeMap<RawKey, RawEntry> = BTreeMap::new();
            for (row_slot, raw_key) in table.rows() {
                let key = decode_key(raw_key);
                let kind = classify_cause(key.2);
                if kind != CauseKind::Ignored {
                    next.insert(key, self.read_entry(&table, row_slot, kind));
                }
            }
            let gone: Vec<RawKey> = self.raw_rows.keys().filter(|key| !next.contains_key(key)).copied().collect();
            for key in gone {
                self.remove_raw(key);
            }
            self.bank.fresh();
            self.bank.hold_all(next.iter().map(|(&key, &entry)| (key, banked_of(entry))));
            for (key, entry) in next {
                if self.raw_rows.get(&key).map(|old| RawEntry { kind: classify_cause(key.2), ..*old }) != Some(entry) {
                    self.insert_raw(key, entry);
                }
            }
            self.stale = false;
            all = true;
        } else {
            for &(_, raw_key) in table.deleted() {
                let key = decode_key(raw_key);
                if self.remove_raw(key) {
                    if key.0 != BombingTotalRow::NONE {
                        touched.insert(key.0);
                    } else if key.1 != BombingTotalRow::NONE {
                        all = true;
                    }
                }
            }
            for (row_slot, raw_key) in table.touched() {
                let key = decode_key(raw_key);
                let kind = classify_cause(key.2);
                if kind == CauseKind::Ignored {
                    continue;
                }
                let entry = self.read_entry(&table, row_slot, kind);
                if self.insert_raw(key, entry) {
                    if key.0 != BombingTotalRow::NONE {
                        touched.insert(key.0);
                    } else if key.1 != BombingTotalRow::NONE {
                        all = true;
                    }
                }
            }
        }

        let why = holding
            .refused()
            .cloned()
            .or_else(|| (!table.complete()).then(|| table.refused("Bombing totals are")));
        if let Some(why) = why {
            if !self.refused || at.fresh || table.moved || holders_in.moved {
                self.shown.clear();
                self.shown.populate(Population::default());
                self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
                self.refused = true;
            }
            return;
        }

        if self.refused {
            self.shown.refuse(None);
            self.refused = false;
            all = true;
        }

        let global = self.global_state();
        if global != self.global_flags {
            self.global_flags = global;
            all = true;
        }

        if all || holders_moved {
            touched.extend(held.slots());
        }
        if all {
            touched.extend(self.shown.ids());
            touched.extend(self.by_holder.keys().chain(self.banked.keys()).filter_map(|&(slot, _)| (slot != BombingTotalRow::NONE).then_some(slot)));
        }
        touched.extend(rekeyed);
        let touched: Vec<u32> = touched.into_iter().collect();

        if !touched.is_empty() || holders_moved || all {
            let missed = self.missed();
            for &slot in &touched {
                self.emit_row(slot, held, global, missed.as_deref());
            }
            let population = self.population(held, global);
            self.shown.populate(population);
        }
    }

    fn gap_at(&mut self, hour: i32, why: &str) {
        if self.events_read {
            self.uncounted.gap(hour);
        }
        self.gap(why);
    }

    fn gap(&mut self, why: &str) {
        let mut shown = std::mem::replace(&mut self.shown, Shown::new(Vec::new()));
        let (mut bank, banked, uncounted, events_read) = (std::mem::take(&mut self.bank), std::mem::take(&mut self.banked), std::mem::take(&mut self.uncounted), self.events_read);
        if events_read {
            bank.miss();
        }
        *self = BombingTotals::new();
        (self.bank, self.banked, self.uncounted, self.events_read) = (bank, banked, uncounted, events_read);
        shown.clear();
        shown.populate(Population::default());
        shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.shown = shown;
        self.refused = true;
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.raw_rows.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.raw_rows.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {
        self.raw_rows.settle();
        self.bank.settle();
        self.uncounted.settle();
        self.shown.settle()
    }

    fn takes_up_load_hour(&self) -> bool {
        true
    }

    fn joined(&mut self, seam: dataset::fold::Seam) {
        self.uncounted.joined(seam);
        if self.bank.is_stale() {
            self.uncounted.read_in_part(seam.last);
        }
        for hour in seam.last.saturating_add(1)..seam.first {
            self.uncounted.gap(hour);
        }
        self.bank.joined(seam.missed());
        self.rebank();
        self.stale = true;
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(SCALARS, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.raw_rows.export(RAW, out, put_raw) && self.bank.export(BANK, out) && self.uncounted.export(UNCOUNTED, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[SCALARS, handover::SHOWN, RAW, BANK, BANK + 1, BANK + 2, UNCOUNTED, UNCOUNTED + 1])?;
        let mut scalars = handover::of(records, SCALARS);
        let (Some((0, bytes)), None) = (scalars.next(), scalars.next()) else {
            return Err("the bombing totals' loose fields are not one record".to_owned());
        };
        (self.stale, self.refused, self.global_flags, self.events_read) =
            handover::read("bombing totals' fields", bytes, |r| Ok((r.bool()?, r.bool()?, (r.bool()?, r.bool()?, r.bool()?), r.bool()?)))?;
        self.seen_holders = u64::MAX;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.bank.import(BANK, records)?;
        self.uncounted.import(UNCOUNTED, records)?;
        let mut raw: Kept<RawKey, RawEntry> = Kept::new();
        raw.import(RAW, records, raw_of)?;
        self.by_holder.clear();
        let entries: Vec<(RawKey, RawEntry)> = raw.iter().map(|(&key, &entry)| (key, RawEntry { kind: classify_cause(key.2), ..entry })).collect();
        for ((slot, id, _), entry) in entries {
            self.by_holder.entry((slot, id)).or_default().apply(entry, 1);
        }
        self.raw_rows = raw;
        self.rebank();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(SCALARS, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let raw = self.raw_rows.changed(RAW, out, put_raw);
        let bank = self.bank.changed(BANK, out);
        let uncounted = self.uncounted.changed(UNCOUNTED, out);
        scalars && shown && raw && bank && uncounted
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

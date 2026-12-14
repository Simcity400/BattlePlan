use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashMap};

use dataset::banked::Banked;
use dataset::fold::{self, Hour, In, Input, Seam};
use dataset::handover::Kept;
use dataset::rows::reason;
use dataset::uncounted::Uncounted;
use game_model::production_detail::PURPOSE_NEW;
use replay_data::rows::{EquipmentLossTotalRow, ProductionCoverageRow, TableId};
use widget_data::model::{CodecError, Reader, Writer};
use widget_data::{Bound, Fixed, Reason, Value};

const TOTAL_FIELDS: [&str; 3] = ["units", "inexact_rows", "spent"];
const COVERAGE_FIELDS: [&str; 2] = ["units_unknown_from", "spending_unknown_from"];
pub(crate) const TOTALS: Input = Input { table: TableId::ProductionTotals, columns: &TOTAL_FIELDS, keyed: false };
pub(crate) const COVERAGE: Input = Input { table: TableId::ProductionCoverage, columns: &COVERAGE_FIELDS, keyed: true };
const BUILD_COST: &str = "values[9]";
pub(crate) const STATS: Input = Input { table: TableId::VariantStats, columns: &[BUILD_COST], keyed: true };

pub const NO_COST: &str = "Neither production nor a build cost of this design is recorded, so it has no production cost.";
const SOME_UNPRICED: &str = "Some of this design's production has no recorded IC, so its average cost counts only the production whose IC was recorded.";
const INEXACT: &str = "Some of this design's produced units were not read exactly, so its average cost is approximate.";
const MISSED: &str = "Production in hours the recording did not read, at a gap or a load, is not in this average cost.";
const MISSED_THEN: &str = "This average cost may leave out what was produced in those hours";
const COVERAGE_PARTIAL: &str = "Production output or spending was not read at some hours, so this average cost counts only what was read.";
const TOO_LARGE: &str = "The production cost is too large to show";

const UNITS: usize = 0;
const SPENT: usize = 1;
const UNPRICED: usize = 2;
const INEXACT_ROWS: usize = 3;
const SCALE: u8 = 5;

type Tally = [i64; 4];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cost {
    units: i128,
    spent: i128,
    partial: Option<Reason>,
}

#[derive(Default)]
pub(crate) struct Changed {
    pub all: bool,
    pub designs: BTreeSet<u32>,
}

struct Fields {
    units: usize,
    inexact_rows: usize,
    spent: usize,
    units_unknown_from: usize,
    spending_unknown_from: usize,
    build_cost: usize,
}

pub(crate) struct DesignCosts {
    fields: Fields,
    rows: HashMap<u128, (u32, Tally)>,
    run: HashMap<u32, (Tally, u32)>,
    bank: Banked<u32, 4>,
    uncounted: Uncounted,
    missed_why: Option<Reason>,
    unread: Option<String>,
    coverage_partial: bool,
    rebuild: bool,
    first_cost: Kept<u32, i64>,
    rescan: bool,
    last_cost: HashMap<u32, Option<Cost>>,
}

fn same_cost(a: Option<&Cost>, b: Option<&Cost>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.partial == b.partial && a.units.checked_mul(b.spent).zip(b.units.checked_mul(a.spent)).is_some_and(|(x, y)| x == y),
        _ => false,
    }
}

fn put_cost(cost: &i64, w: &mut Writer) {
    w.i64(*cost);
}

fn cost_of(r: &mut Reader<'_>) -> Result<i64, CodecError> {
    r.i64()
}

fn add(into: &mut Tally, from: &Tally, sign: i64) {
    for (at, count) in into.iter_mut().enumerate() {
        *count = count.saturating_add(from[at].saturating_mul(sign));
    }
}

impl DesignCosts {
    pub(crate) fn new() -> Self {
        let c = fold::column;
        Self {
            fields: Fields {
                units: c(TableId::ProductionTotals, "units"),
                inexact_rows: c(TableId::ProductionTotals, "inexact_rows"),
                spent: c(TableId::ProductionTotals, "spent"),
                units_unknown_from: c(TableId::ProductionCoverage, "units_unknown_from"),
                spending_unknown_from: c(TableId::ProductionCoverage, "spending_unknown_from"),
                build_cost: c(TableId::VariantStats, BUILD_COST),
            },
            rows: HashMap::new(),
            run: HashMap::new(),
            bank: Banked::default(),
            uncounted: Uncounted::new(),
            missed_why: None,
            unread: None,
            coverage_partial: false,
            rebuild: true,
            first_cost: Kept::new(),
            rescan: true,
            last_cost: HashMap::new(),
        }
    }

    pub(crate) fn forget(&mut self) {
        self.rows.clear();
        self.run.clear();
        self.last_cost.clear();
        self.rebuild = true;
        self.rescan = true;
    }

    fn read_build_costs(&mut self, at: &Hour<'_>, stats: usize, changed: &mut Changed) {
        let stats = at.input(stats);
        if !stats.complete() {
            return;
        }
        let rows = if std::mem::take(&mut self.rescan) || at.fresh || stats.whole || stats.moved { stats.rows() } else { stats.touched() };
        for (slot, key) in rows {
            let Some(design) = EquipmentLossTotalRow::variant_id(key as u64) else { continue };
            if self.first_cost.contains_key(&design) {
                continue;
            }
            if let Some(cost) = stats.number(self.fields.build_cost, slot).filter(|&cost| cost >= 0) {
                self.first_cost.insert(design, cost);
                changed.designs.insert(design);
            }
        }
    }

    fn row(&self, totals: &In<'_>, slot: u32, key: u128) -> Option<(u32, Tally)> {
        if key as u8 != PURPOSE_NEW {
            return None;
        }
        let design = EquipmentLossTotalRow::variant_id((key >> 8) as u64)?;
        let units = totals.number(self.fields.units, slot);
        let inexact = totals.number(self.fields.inexact_rows, slot).unwrap_or(1).saturating_add(i64::from(units.is_none()));
        let units = units.unwrap_or(0);
        Some((design, match totals.number(self.fields.spent, slot) {
            Some(spent) => [units, spent, 0, inexact],
            None => [0, 0, units, inexact],
        }))
    }

    fn put(&mut self, key: u128, row: Option<(u32, Tally)>, changed: &mut BTreeSet<u32>) {
        match row {
            Some((design, now)) => match self.rows.entry(key) {
                Entry::Occupied(mut slot) => {
                    let (old_design, before) = *slot.get();
                    if old_design == design {
                        if before != now {
                            let (tally, _) = self.run.entry(design).or_default();
                            add(tally, &before, -1);
                            add(tally, &now, 1);
                            *slot.get_mut() = (design, now);
                            changed.insert(design);
                        }
                    } else {
                        let (tally, rows) = self.run.entry(old_design).or_default();
                        add(tally, &before, -1);
                        *rows -= 1;
                        changed.insert(old_design);
                        let (tally, rows) = self.run.entry(design).or_default();
                        add(tally, &now, 1);
                        *rows += 1;
                        *slot.get_mut() = (design, now);
                        changed.insert(design);
                    }
                }
                Entry::Vacant(slot) => {
                    let (tally, rows) = self.run.entry(design).or_default();
                    add(tally, &now, 1);
                    *rows += 1;
                    slot.insert((design, now));
                    changed.insert(design);
                }
            },
            None => {
                if let Some((design, before)) = self.rows.remove(&key) {
                    let (tally, rows) = self.run.entry(design).or_default();
                    add(tally, &before, -1);
                    *rows -= 1;
                    changed.insert(design);
                }
            }
        }
    }

    pub(crate) fn read(&mut self, at: &Hour<'_>, totals: usize, coverage: usize, stats: usize, convoys: &BTreeSet<u32>) -> Changed {
        let mut changed = Changed::default();
        self.read_build_costs(at, stats, &mut changed);
        let coverage = at.input(coverage);
        let partial = coverage.complete()
            && coverage.find(u128::from(ProductionCoverageRow::RUN) << 8 | u128::from(ProductionCoverageRow::LINES)).is_some_and(|slot| {
                [self.fields.units_unknown_from, self.fields.spending_unknown_from].into_iter().any(|column| coverage.number(column, slot).is_some_and(|from| from <= i64::from(at.hour)))
            });
        if partial != self.coverage_partial {
            self.coverage_partial = partial;
            self.last_cost.clear();
            changed.all = true;
        }
        let totals = at.input(totals);
        if !totals.complete() {
            self.bank.stale();
            let why = totals.refusal();
            if self.unread.as_deref() != Some(why.as_str()) {
                self.unread = Some(why.to_string());
                self.last_cost.clear();
                changed.all = true;
            }
            self.rebuild = true;
            return changed;
        }
        self.bank.fresh();
        if self.unread.take().is_some() {
            self.last_cost.clear();
            changed.all = true;
        }
        if std::mem::take(&mut self.rebuild) || at.fresh || totals.whole || totals.moved {
            self.rows.clear();
            self.run.clear();
            self.last_cost.clear();
            let mut ignored = BTreeSet::new();
            for (slot, key) in totals.rows() {
                let row = self.row(&totals, slot, key);
                self.put(key, row, &mut ignored);
            }
            self.bank.hold_all(self.run.iter().map(|(&design, &(tally, _))| (design, tally)));
            changed.all = true;
            return changed;
        }
        let mut designs = std::mem::take(&mut changed.designs);
        for &(_, key) in totals.deleted() {
            self.put(key, None, &mut designs);
        }
        for (slot, key) in totals.touched() {
            let row = self.row(&totals, slot, key);
            self.put(key, row, &mut designs);
        }
        let mut effective = BTreeSet::new();
        for &design in &designs {
            match self.run.get(&design) {
                Some(&(tally, rows)) if rows > 0 => self.bank.hold(design, tally),
                _ => {
                    self.run.remove(&design);
                    self.bank.release(&design);
                }
            }
            let now = self.cost_one(design).ok();
            let unchanged = self.last_cost.get(&design).is_some_and(|prev| same_cost(prev.as_ref(), now.as_ref()));
            self.last_cost.insert(design, now);
            if !unchanged || convoys.contains(&design) {
                effective.insert(design);
            }
        }
        changed.designs = effective;
        changed
    }

    fn partial(&self, tally: &Tally) -> Option<Reason> {
        if tally[UNPRICED] > 0 {
            Some(reason(SOME_UNPRICED))
        } else if tally[INEXACT_ROWS] > 0 {
            Some(reason(INEXACT))
        } else if self.bank.missed() {
            Some(self.missed_why.clone().unwrap_or_else(|| reason(MISSED)))
        } else if self.coverage_partial {
            Some(reason(COVERAGE_PARTIAL))
        } else {
            None
        }
    }

    pub(crate) fn cost_one(&self, design: u32) -> Result<Cost, String> {
        if let Some(why) = &self.unread {
            return Err(why.clone());
        }
        let now = self.run.get(&design).map_or([0; 4], |&(tally, _)| tally);
        let tally = if self.bank.carried() { self.bank.total(&design, now) } else { now };
        if tally[UNITS] <= 0 {
            return match self.first_cost.get(&design) {
                Some(&cost) => Ok(Cost { units: 1, spent: i128::from(cost), partial: None }),
                None => Err(NO_COST.to_owned()),
            };
        }
        Ok(Cost { units: i128::from(tally[UNITS]), spent: i128::from(tally[SPENT]), partial: self.partial(&tally) })
    }

    pub(crate) fn cost(&self, designs: impl IntoIterator<Item = u32> + Clone) -> Result<Cost, String> {
        if let Some(why) = &self.unread {
            return Err(why.clone());
        }
        let mut tally = [0; 4];
        let carried = self.bank.carried();
        for design in designs.clone() {
            let now = self.run.get(&design).map_or([0; 4], |&(tally, _)| tally);
            let added = if carried { self.bank.total(&design, now) } else { now };
            add(&mut tally, &added, 1);
        }
        if tally[UNITS] <= 0 {
            let (count, total) = designs.into_iter().filter_map(|design| self.first_cost.get(&design)).fold((0_i128, 0_i128), |(count, total), &cost| (count + 1, total + i128::from(cost)));
            return if count > 0 { Ok(Cost { units: count, spent: total, partial: None }) } else { Err(NO_COST.to_owned()) };
        }
        Ok(Cost { units: i128::from(tally[UNITS]), spent: i128::from(tally[SPENT]), partial: self.partial(&tally) })
    }

    pub(crate) fn joined(&mut self, seam: Seam) {
        let short = self.uncounted.restarted(seam, self.bank.is_stale());
        self.bank.joined(short);
        self.last_cost.clear();
        self.name_missed();
    }

    fn name_missed(&mut self) {
        self.missed_why = self.uncounted.reason().map(|words| reason(&format!("{words}. {MISSED_THEN}")));
    }

    pub(crate) fn settle(&mut self) {
        self.bank.settle();
        self.first_cost.settle();
        self.uncounted.settle();
    }

    const FIRST_COST: u8 = Banked::<u32, 4>::PARTS;
    const UNCOUNTED: u8 = Self::FIRST_COST + 1;
    pub(crate) const PARTS: u8 = Self::UNCOUNTED + Uncounted::PARTS;

    pub(crate) fn export(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.bank.export(first, out) && self.first_cost.export(first + Self::FIRST_COST, out, put_cost) && self.uncounted.export(first + Self::UNCOUNTED, out)
    }

    pub(crate) fn import(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.bank.import(first, records)?;
        self.first_cost.import(first + Self::FIRST_COST, records, cost_of)?;
        self.uncounted.import(first + Self::UNCOUNTED, records)?;
        self.name_missed();
        Ok(())
    }

    pub(crate) fn changed(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let bank = self.bank.changed(first, out);
        let first_cost = self.first_cost.changed(first + Self::FIRST_COST, out, put_cost);
        let uncounted = self.uncounted.changed(first + Self::UNCOUNTED, out);
        bank && first_cost && uncounted
    }

    pub(crate) fn export_kept(&self, first: u8, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.bank.export_kept(first, out) && self.first_cost.export_by_key(first + Self::FIRST_COST, out, put_cost) && self.uncounted.export_packed(first + Self::UNCOUNTED, out)
    }

    pub(crate) fn import_kept(&mut self, first: u8, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.bank.import_kept(first, records)?;
        self.first_cost.import_by_key(first + Self::FIRST_COST, records, cost_of)?;
        self.uncounted.import_packed(first + Self::UNCOUNTED, records)?;
        self.name_missed();
        Ok(())
    }

    pub(crate) fn changed_kept(&mut self, first: u8, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let bank = self.bank.changed_kept(first, out);
        let first_cost = self.first_cost.changed_by_key(first + Self::FIRST_COST, out, put_cost);
        let uncounted = self.uncounted.changed_packed(first + Self::UNCOUNTED, out);
        bank && first_cost && uncounted
    }
}

fn rounded(numerator: i128, denominator: i128) -> Option<i128> {
    let half = denominator / 2;
    if numerator >= 0 { numerator.checked_add(half)?.checked_div(denominator) } else { numerator.checked_sub(half)?.checked_div(denominator) }
}

pub(crate) fn priced(lost: &Value, cost: Result<&Cost, &str>) -> Value {
    let (measured, lost_bound) = match lost {
        Value::Known(v) => (v.get(), None),
        Value::Zero => (Fixed::ZERO, None),
        Value::Partial { value, reason, bound } => (*value, Some((reason.clone(), *bound))),
        other => return other.clone(),
    };
    let cost = match cost {
        Ok(cost) => cost,
        Err(why) => return Value::NotRecorded(reason(why)),
    };
    let ic = 10_i128
        .checked_pow(u32::from(measured.scale()))
        .and_then(|lift| cost.units.checked_mul(lift))
        .and_then(|denominator| rounded(measured.units().checked_mul(cost.spent)?, denominator))
        .and_then(|raw| Fixed::new(raw, SCALE).ok());
    let Some(ic) = ic else { return Value::NotRecorded(reason(TOO_LARGE)) };
    match (&cost.partial, lost_bound) {
        (Some(why), _) => Value::partial(ic, why.clone(), Bound::Partial),
        (None, Some((why, bound))) => Value::partial(ic, why, bound),
        (None, None) => Value::known(ic),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_units_are_priced_at_the_average_rounded_to_five_decimals() {
        let cost = Ok(&Cost { units: 3, spent: 1_000_000, partial: None });
        assert_eq!(priced(&Value::known(Fixed::new(200_000, 5).unwrap()), cost), Value::known(Fixed::new(666_667, 5).unwrap()), "2 units at 10 IC for 3 is 6.66667 IC");
        assert_eq!(priced(&Value::NotRecorded(reason("unread")), cost), Value::NotRecorded(reason("unread")), "losses not recorded stay so");
        assert_eq!(priced(&Value::known(Fixed::new(100_000, 5).unwrap()), Err(NO_COST)), Value::NotRecorded(reason(NO_COST)));
    }
}

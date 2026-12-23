use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use dataset::fold::{self, In, Input};
use dataset::stream::Reading;
use replay_data::rows::{OutputPurpose, ProducedValueRow as Row, ProductionCoverageRow as Coverage, ProductionTotalRow as Total, TableId};

pub const DESIGN: u32 = 1 << 31;
const BAND: u32 = 0b11 << 30;

pub(crate) const fn design_part(variant: u64) -> Option<u32> {
    let handle = (variant >> 32) as u32;
    if handle & BAND == 0 { Some(DESIGN | handle) } else { None }
}

pub const fn is_design(part: u32) -> bool {
    part & BAND == DESIGN
}

pub const INPUTS: [Input; 4] = [
    Input { table: TableId::ProductionTotals, columns: &["units", "inexact_rows", "spent"], keyed: true },
    Input { table: TableId::ProductionCoverage, columns: &["units_unknown_from", "spending_unknown_from", "spending_reason"], keyed: true },
    Input { table: TableId::RocketProductionOutput, columns: &["units", "units_exact", "spent_raw"], keyed: true },
    Input { table: TableId::ProductionCountryTotals, columns: &[], keyed: true },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Amount {
    Known(i128),
    Unknown(u8),
}

impl Amount {
    fn plus(self, other: Self) -> Self {
        match (self, other) {
            (Self::Known(a), Self::Known(b)) => a.checked_add(b).map_or(Self::Unknown(Row::OUT_OF_RANGE), Self::Known),
            (Self::Unknown(why), _) | (_, Self::Unknown(why)) => Self::Unknown(why),
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Sum {
    units: i128,
    inexact: bool,
    spent: Option<i128>,
}

impl Sum {
    const ZERO: Sum = Sum { units: 0, inexact: false, spent: Some(0) };

    fn add(&mut self, units: Option<i64>, inexact: bool, spent: Option<i64>) {
        self.units += i128::from(units.unwrap_or(0));
        self.inexact |= inexact || units.is_none();
        self.spent = self.spent.zip(spent).map(|(sum, spent)| sum + i128::from(spent));
    }

    fn amount(&self, units: bool) -> Amount {
        match (units, self.spent) {
            (true, _) if self.inexact => Amount::Unknown(Row::UNITS_INEXACT),
            (true, _) => Amount::Known(self.units),
            (false, Some(spent)) => Amount::Known(spent),
            (false, None) => Amount::Unknown(Row::SPENDING_UNAVAILABLE),
        }
    }
}

struct Unknown {
    lines: Option<u8>,
    rockets: Option<u8>,
    rocket_world: bool,
}

fn reason(code: Option<i64>) -> u8 {
    match code.and_then(|code| u8::try_from(code).ok()) {
        Some(Total::NOT_RECORDED) => Row::NOT_RECORDED,
        Some(Total::LOST_OUTPUT) => Row::LOST_OUTPUT,
        Some(Total::MISSED_PUBLICATION) => Row::MISSED_PUBLICATION,
        Some(Total::ROCKET_INPUT_INEXACT) => Row::ROCKET_INPUT_INEXACT,
        Some(Total::ROCKET_OWNER_UNREADABLE) => Row::ROCKET_OWNER_UNREADABLE,
        _ => Row::SPENDING_UNAVAILABLE,
    }
}

const fn coverage_key(country: u32, source: u8) -> u128 {
    (country as u128) << 8 | source as u128
}

struct Columns {
    units: usize,
    inexact: usize,
    spent: usize,
    units_unknown: usize,
    spending_unknown: usize,
    spending_reason: usize,
    rocket_units: usize,
    rocket_exact: usize,
    rocket_spent: usize,
}

pub struct Tables<'a> {
    pub totals: In<'a>,
    pub coverage: In<'a>,
    pub rockets: In<'a>,
    pub countries: In<'a>,
}

#[derive(Default)]
struct Affected {
    owners: BTreeSet<u32>,
    handles: BTreeMap<u32, BTreeSet<u32>>,
}

impl Affected {
    fn design(&mut self, owner: u32, variant: u64) {
        self.handles.entry(owner).or_default().insert((variant >> 32) as u32);
    }
}

pub struct Designs {
    units: bool,
    refits: bool,
    columns: Columns,
    totals: BTreeMap<u32, BTreeSet<u128>>,
    rockets: BTreeMap<u32, BTreeSet<u128>>,
    held: BTreeMap<u32, BTreeMap<u32, Reading>>,
    rocket_world: Option<bool>,
    rockets_dropped: bool,
    run_unknown: Option<(Option<u8>, Option<u8>)>,
    wake_at: BTreeMap<u32, i32>,
    wakes: BTreeSet<(i32, u32)>,
    stale: bool,
}

impl Designs {
    pub fn new(units: bool, refits: bool) -> Self {
        let c = fold::column;
        let columns = Columns {
            units: c(TableId::ProductionTotals, "units"),
            inexact: c(TableId::ProductionTotals, "inexact_rows"),
            spent: c(TableId::ProductionTotals, "spent"),
            units_unknown: c(TableId::ProductionCoverage, "units_unknown_from"),
            spending_unknown: c(TableId::ProductionCoverage, "spending_unknown_from"),
            spending_reason: c(TableId::ProductionCoverage, "spending_reason"),
            rocket_units: c(TableId::RocketProductionOutput, "units"),
            rocket_exact: c(TableId::RocketProductionOutput, "units_exact"),
            rocket_spent: c(TableId::RocketProductionOutput, "spent_raw"),
        };
        Self { units, refits, columns, totals: BTreeMap::new(), rockets: BTreeMap::new(), held: BTreeMap::new(), rocket_world: None, rockets_dropped: false, run_unknown: None, wake_at: BTreeMap::new(), wakes: BTreeSet::new(), stale: true }
    }

    pub fn forget(&mut self) {
        self.stale = true;
    }

    fn index(index: &mut BTreeMap<u32, BTreeSet<u128>>, input: &In<'_>, design_of: fn(u128) -> Option<(u32, u64)>, whole: bool, affected: &mut Affected) {
        if whole {
            index.clear();
            for (_, key) in input.rows() {
                if let Some((owner, _)) = design_of(key) {
                    index.entry(owner).or_default().insert(key);
                }
            }
            return;
        }
        for &(_, key) in input.deleted() {
            let Some((owner, variant)) = design_of(key) else { continue };
            if let Some(keys) = index.get_mut(&owner) {
                keys.remove(&key);
                if keys.is_empty() {
                    index.remove(&owner);
                }
            }
            affected.design(owner, variant);
        }
        for (_, key) in input.touched() {
            let Some((owner, variant)) = design_of(key) else { continue };
            index.entry(owner).or_default().insert(key);
            affected.design(owner, variant);
        }
    }

    pub fn refusal(t: &Tables<'_>) -> Option<widget_data::missing::Missing> {
        [&t.totals, &t.coverage, &t.countries].into_iter().find(|input| !input.complete() && !input.never_recorded()).map(In::refusal)
    }

    pub fn hour(&mut self, t: &Tables<'_>, listing: bool, hour: i32) -> Vec<((u32, u32), Option<Reading>)> {
        let mut out = Vec::new();
        let rocket_world = t.rockets.complete() && t.rockets.find(0).is_some();
        let whole = listing || self.stale || self.rocket_world != Some(rocket_world);
        self.rocket_world = Some(rocket_world);
        let mut affected = Affected::default();
        Self::index(&mut self.totals, &t.totals, |key| Some(((key >> 72) as u32, (key >> 8) as u64)), whole || t.totals.whole, &mut affected);
        let rockets_whole = whole || t.rockets.whole || !t.rockets.complete() || self.rockets_dropped;
        if t.rockets.complete() {
            Self::index(&mut self.rockets, &t.rockets, |key| Some(((key >> 64) as u32, key as u64)).filter(|&(owner, variant)| owner != 0 && variant != 0), rockets_whole, &mut affected);
        } else {
            self.rockets.clear();
        }
        self.rockets_dropped = !t.rockets.complete();
        let mut all = whole || t.totals.whole || rockets_whole || t.coverage.whole || t.countries.whole;
        for (_, key) in t.coverage.touched().into_iter().chain(t.coverage.deleted().iter().copied()) {
            match (key >> 8) as u32 {
                Coverage::RUN => all = true,
                owner => {
                    affected.owners.insert(owner);
                }
            }
        }
        affected.owners.extend(t.countries.touched().into_iter().chain(t.countries.deleted().iter().copied()).map(|(_, key)| key as u32));
        let run_unknown = (self.unknown_from(&t.coverage, Coverage::RUN, Coverage::LINES, hour), self.unknown_from(&t.coverage, Coverage::RUN, Coverage::ROCKET, hour));
        all |= self.run_unknown.replace(run_unknown) != Some(run_unknown);
        if all {
            self.wake_at.clear();
            self.wakes.clear();
        }
        while let Some(&(from, owner)) = self.wakes.first()
            && from <= hour
        {
            self.wakes.remove(&(from, owner));
            self.wake_at.remove(&owner);
            affected.owners.insert(owner);
        }
        self.stale = false;
        if all {
            affected.owners = self.totals.keys().chain(self.rockets.keys()).chain(self.held.keys()).copied().collect();
        }
        let unknown = |this: &Self, owner| Unknown {
            lines: run_unknown.0,
            rockets: this.unknown_from(&t.coverage, owner, Coverage::ROCKET, hour).or(run_unknown.1),
            rocket_world,
        };
        for (&owner, handles) in affected.handles.iter().filter(|(owner, _)| !affected.owners.contains(*owner)) {
            let listed = t.countries.find(u128::from(owner)).is_some();
            let unknown = unknown(self, owner);
            for &handle in handles {
                let Some(part) = design_part(u64::from(handle) << 32) else { continue };
                let now = self.latest(owner, handle).filter(|_| listed).and_then(|variant| self.of(t, owner, variant, &unknown));
                if self.held.get(&owner).and_then(|held| held.get(&part)) != now.as_ref() {
                    out.push(((owner, part), now));
                }
            }
        }
        for ((owner, part), now) in &out {
            let held = self.held.entry(*owner).or_default();
            match now {
                Some(reading) => held.insert(*part, reading.clone()),
                None => held.remove(part),
            };
        }
        for owner in affected.owners {
            let now = if t.countries.find(u128::from(owner)).is_some() { self.all_of(t, owner, &unknown(self, owner)) } else { BTreeMap::new() };
            if let Some(from) = self.wake_at.remove(&owner) {
                self.wakes.remove(&(from, owner));
            }
            if let Some(from) = self.rocket_from(&t.coverage, owner).filter(|&from| from > hour) {
                self.wake_at.insert(owner, from);
                self.wakes.insert((from, owner));
            }
            let was = self.held.remove(&owner).unwrap_or_default();
            out.extend(was.keys().filter(|part| !now.contains_key(part)).map(|&part| ((owner, part), None)));
            out.extend(now.iter().map(|(&part, reading)| ((owner, part), Some(reading.clone()))));
            if !now.is_empty() {
                self.held.insert(owner, now);
            }
        }
        out
    }

    fn rocket_from(&self, coverage: &In<'_>, owner: u32) -> Option<i32> {
        let slot = coverage.find(coverage_key(owner, Coverage::ROCKET))?;
        let column = if self.units { self.columns.units_unknown } else { self.columns.spending_unknown };
        coverage.number(column, slot).and_then(|from| i32::try_from(from).ok())
    }

    fn unknown_from(&self, coverage: &In<'_>, owner: u32, source: u8, hour: i32) -> Option<u8> {
        let slot = coverage.find(coverage_key(owner, source))?;
        let column = if self.units { self.columns.units_unknown } else { self.columns.spending_unknown };
        let from = coverage.number(column, slot)?;
        (from <= i64::from(hour)).then(|| reason(coverage.number(self.columns.spending_reason, slot)))
    }

    fn latest(&self, owner: u32, handle: u32) -> Option<u64> {
        let (first, last) = (u128::from(handle) << 32, u128::from(handle) << 32 | u128::from(u32::MAX));
        let owned = u128::from(owner);
        let line = self.totals.get(&owner).and_then(|keys| keys.range(owned << 72 | first << 8..=owned << 72 | last << 8 | 0xff).next_back()).map(|&key| (key >> 8) as u64);
        let rocket = self.rockets.get(&owner).and_then(|keys| keys.range(owned << 64 | first..=owned << 64 | last).next_back()).map(|&key| key as u64);
        line.max(rocket)
    }

    fn all_of(&self, t: &Tables<'_>, owner: u32, unknown: &Unknown) -> BTreeMap<u32, Reading> {
        let lines = self.totals.get(&owner).into_iter().flatten().map(|&key| (key >> 8) as u64);
        let rockets = self.rockets.get(&owner).into_iter().flatten().map(|&key| key as u64);
        let variants: BTreeSet<u64> = lines.chain(rockets).collect();
        variants.into_iter().filter_map(|variant| Some((design_part(variant)?, self.of(t, owner, variant, unknown)?))).collect()
    }

    fn of(&self, t: &Tables<'_>, owner: u32, variant: u64, unknown: &Unknown) -> Option<Reading> {
        let c = &self.columns;
        let lines_first = u128::from(owner) << 72 | u128::from(variant) << 8;
        let mut lines: Option<Sum> = None;
        for &key in self.totals.get(&owner).into_iter().flat_map(|keys| keys.range(lines_first..=lines_first | 0xff)) {
            let Some(slot) = t.totals.find(key) else { continue };
            let sum = lines.get_or_insert(Sum::ZERO);
            if self.refits || key as u8 != OutputPurpose::Refit.raw() {
                sum.add(t.totals.number(c.units, slot), t.totals.number(c.inexact, slot).unwrap_or(1) > 0, t.totals.number(c.spent, slot));
            }
        }
        let rocket_key = u128::from(owner) << 64 | u128::from(variant);
        let rocket = self.rockets.get(&owner).filter(|keys| keys.contains(&rocket_key)).and_then(|_| t.rockets.find(rocket_key));
        if lines.is_none() && rocket.is_none() {
            return None;
        }
        let made = match unknown.lines {
            Some(why) => Amount::Unknown(why),
            None => lines.map_or(Amount::Known(0), |sum| sum.amount(self.units)),
        };
        let launched = match (unknown.rocket_world, unknown.rockets) {
            (false, _) => Amount::Unknown(Row::ROCKET_TABLE_UNAVAILABLE),
            (true, Some(why)) => Amount::Unknown(why),
            (true, None) => rocket.map_or(Amount::Known(0), |slot| {
                let units = t.rockets.number(c.rocket_units, slot);
                match (self.units, units.filter(|_| t.rockets.number(c.rocket_exact, slot) == Some(1))) {
                    (true, None) => Amount::Unknown(Row::ROCKET_INPUT_INEXACT),
                    (true, Some(units)) => Amount::Known(i128::from(units)),
                    (false, _) => Amount::Known(i128::from(t.rockets.number(c.rocket_spent, slot).unwrap_or(0))),
                }
            }),
        };
        Some(self.reading(made.plus(launched)))
    }

    fn reading(&self, amount: Amount) -> Reading {
        let scale = if self.units { i128::from(crate::produced::UNIT_SCALE) } else { 1 };
        match amount {
            Amount::Known(value) => value.checked_mul(scale).and_then(|v| i64::try_from(v).ok()).map_or_else(|| Reading::Missing(Arc::from(crate::produced::unknown_reason(Row::OUT_OF_RANGE))), Reading::Value),
            Amount::Unknown(code) => Reading::Missing(Arc::from(crate::produced::unknown_reason(code))),
        }
    }
}

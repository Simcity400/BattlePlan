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

#[derive(Clone, Copy, Debug)]
struct Lines {
    all: Sum,
    without_refits: Sum,
}

#[derive(Clone, Copy, Debug, Default)]
struct Rocket {
    units: i128,
    exact: bool,
    spent: i128,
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

pub struct Designs {
    units: bool,
    refits: bool,
    columns: Columns,
    totals: BTreeMap<u32, BTreeSet<u128>>,
    rockets: BTreeMap<u32, BTreeSet<u128>>,
    held: BTreeMap<u32, BTreeSet<u32>>,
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

    fn index(index: &mut BTreeMap<u32, BTreeSet<u128>>, input: &In<'_>, owner_of: fn(u128) -> Option<u32>, whole: bool, affected: &mut BTreeSet<u32>) {
        if whole {
            index.clear();
            for (_, key) in input.rows() {
                if let Some(owner) = owner_of(key) {
                    index.entry(owner).or_default().insert(key);
                }
            }
            return;
        }
        for &(_, key) in input.deleted() {
            let Some(owner) = owner_of(key) else { continue };
            if let Some(keys) = index.get_mut(&owner) {
                keys.remove(&key);
                if keys.is_empty() {
                    index.remove(&owner);
                }
            }
            affected.insert(owner);
        }
        for (_, key) in input.touched() {
            let Some(owner) = owner_of(key) else { continue };
            index.entry(owner).or_default().insert(key);
            affected.insert(owner);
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
        let mut affected: BTreeSet<u32> = BTreeSet::new();
        Self::index(&mut self.totals, &t.totals, |key| Some((key >> 72) as u32), whole || t.totals.whole, &mut affected);
        let rockets_whole = whole || t.rockets.whole || !t.rockets.complete() || self.rockets_dropped;
        if t.rockets.complete() {
            Self::index(&mut self.rockets, &t.rockets, |key| Some((key >> 64) as u32).filter(|&owner| owner != 0 && key as u64 != 0), rockets_whole, &mut affected);
        } else {
            self.rockets.clear();
        }
        self.rockets_dropped = !t.rockets.complete();
        let mut all = whole || t.totals.whole || rockets_whole || t.coverage.whole || t.countries.whole;
        for (_, key) in t.coverage.touched().into_iter().chain(t.coverage.deleted().iter().copied()) {
            match (key >> 8) as u32 {
                Coverage::RUN => all = true,
                owner => {
                    affected.insert(owner);
                }
            }
        }
        affected.extend(t.countries.touched().into_iter().chain(t.countries.deleted().iter().copied()).map(|(_, key)| key as u32));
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
            affected.insert(owner);
        }
        self.stale = false;
        let owners: BTreeSet<u32> = if all { self.totals.keys().chain(self.rockets.keys()).chain(self.held.keys()).copied().collect() } else { affected };
        for owner in owners {
            let now = if t.countries.find(u128::from(owner)).is_some() { self.of(t, owner, rocket_world, hour) } else { BTreeMap::new() };
            if let Some(from) = self.wake_at.remove(&owner) {
                self.wakes.remove(&(from, owner));
            }
            if let Some(from) = self.rocket_from(&t.coverage, owner).filter(|&from| from > hour) {
                self.wake_at.insert(owner, from);
                self.wakes.insert((from, owner));
            }
            let was = self.held.remove(&owner).unwrap_or_default();
            out.extend(was.iter().filter(|part| !now.contains_key(part)).map(|&part| ((owner, part), None)));
            if !now.is_empty() {
                self.held.insert(owner, now.keys().copied().collect());
            }
            out.extend(now.into_iter().map(|(part, reading)| ((owner, part), Some(reading))));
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

    fn of(&self, t: &Tables<'_>, owner: u32, rocket_world: bool, hour: i32) -> BTreeMap<u32, Reading> {
        let c = &self.columns;
        let mut lines: BTreeMap<u64, Lines> = BTreeMap::new();
        for &key in self.totals.get(&owner).into_iter().flatten() {
            let Some(slot) = t.totals.find(key) else { continue };
            let (variant, purpose) = ((key >> 8) as u64, key as u8);
            let (units, inexact, spent) = (t.totals.number(c.units, slot), t.totals.number(c.inexact, slot).unwrap_or(1) > 0, t.totals.number(c.spent, slot));
            let design = lines.entry(variant).or_insert(Lines { all: Sum::ZERO, without_refits: Sum::ZERO });
            design.all.add(units, inexact, spent);
            if purpose != OutputPurpose::Refit.raw() {
                design.without_refits.add(units, inexact, spent);
            }
        }
        let mut rockets: BTreeMap<u64, Vec<Rocket>> = BTreeMap::new();
        for &key in self.rockets.get(&owner).into_iter().flatten() {
            let Some(slot) = t.rockets.find(key) else { continue };
            let units = t.rockets.number(c.rocket_units, slot);
            let exact = units.is_some() && t.rockets.number(c.rocket_exact, slot) == Some(1);
            let spent = t.rockets.number(c.rocket_spent, slot).unwrap_or(0);
            rockets.entry(key as u64).or_default().push(Rocket { units: i128::from(units.unwrap_or(0)), exact, spent: i128::from(spent) });
        }
        let lines_unknown = self.unknown_from(&t.coverage, Coverage::RUN, Coverage::LINES, hour);
        let rocket_unknown = self.unknown_from(&t.coverage, owner, Coverage::ROCKET, hour).or_else(|| self.unknown_from(&t.coverage, Coverage::RUN, Coverage::ROCKET, hour));
        let variants: BTreeSet<u64> = lines.keys().chain(rockets.keys()).copied().collect();
        let mut out = BTreeMap::new();
        for variant in variants {
            let Some(part) = design_part(variant) else { continue };
            let made = match (lines_unknown, lines.get(&variant)) {
                (Some(why), _) => Amount::Unknown(why),
                (None, Some(design)) => if self.refits { design.all } else { design.without_refits }.amount(self.units),
                (None, None) => Amount::Known(0),
            };
            let launched = match (rocket_world, rocket_unknown) {
                (false, _) => Amount::Unknown(Row::ROCKET_TABLE_UNAVAILABLE),
                (true, Some(why)) => Amount::Unknown(why),
                (true, None) => rockets.get(&variant).into_iter().flatten().fold(Amount::Known(0), |sum, rocket| {
                    sum.plus(match (self.units, rocket.exact) {
                        (true, false) => Amount::Unknown(Row::ROCKET_INPUT_INEXACT),
                        (true, true) => Amount::Known(rocket.units),
                        (false, _) => Amount::Known(rocket.spent),
                    })
                }),
            };
            out.insert(part, self.reading(made.plus(launched)));
        }
        out
    }

    fn reading(&self, amount: Amount) -> Reading {
        let scale = if self.units { i128::from(crate::produced::UNIT_SCALE) } else { 1 };
        match amount {
            Amount::Known(value) => value.checked_mul(scale).and_then(|v| i64::try_from(v).ok()).map_or_else(|| Reading::Missing(Arc::from(crate::produced::unknown_reason(Row::OUT_OF_RANGE))), Reading::Value),
            Amount::Unknown(code) => Reading::Missing(Arc::from(crate::produced::unknown_reason(code))),
        }
    }
}

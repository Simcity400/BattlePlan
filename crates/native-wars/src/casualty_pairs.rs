use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::{CasualtyLifetimeRow, TableId};
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Format, Value};

use crate::casualty_totals::{self, Totals, casualties};

pub const FROM: ColumnSpec = ColumnSpec::new(views::pairs::FROM, CellKind::Value, "The holder slot of the country that dealt the casualties, matching the #slot suffix in world.countries").label("Dealt by");
pub const TO: ColumnSpec = ColumnSpec::new(views::pairs::TO, CellKind::Value, "The holder slot of the country that took them on a pair row; empty on a country's own row").label("Taken by");
pub const DEALT: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "On a pair row, the personnel casualties the first country dealt to the second, summed over every war relation between them since the stretch began, an ended one at its last recorded count; on a country's own row, not applicable: the two were not at war in this stretch",
)
.label("Casualties dealt")
.unit("casualties");

pub static CASUALTY_PAIRS: Descriptor = Descriptor {
    name: "wars.casualty-pairs",
    version: 1,
    title: "Casualties between countries",
    shape: Shape::Table,
    key: "A country's holder slot (from) for its own row, one for every slot a country holds at the hour, or from>to for the casualties one country dealt another; only war relations between two countries that hold their slots at the hour",
    columns: &[FROM, TO, DEALT],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused while who holds each tag, CasualtyLifetimes or CasualtyTotals is not complete; a pair either of whose countries' war history fell partly in a recording gap is an at-least lower bound; the war relations of a country that no longer holds its slot are not shown; a running total from the start of the stretch, so a relation that ended before the stretch began is not counted",
};

pub static DATASET: Dataset = Dataset {
    descriptor: &CASUALTY_PAIRS,
    inputs: &[
        HOLDER_TABLES[0],
        HOLDER_TABLES[1],
        Input { table: TableId::CasualtyLifetimes, columns: &["taken_a", "taken_b"], keyed: false },
        Input { table: TableId::CasualtyTotals, columns: &casualty_totals::FIELDS, keyed: false },
    ],
    stored: Stored::Chain,
    seed: Seed::RunStart,
    series: false,
    open: |_, facts| fold::lent(CasualtyPairs::default(), facts, DATASET.inputs),
};

pub const NOT_AT_WAR: &str = "Not at war: these countries dealt each other no casualties in this stretch";
pub const TOO_LARGE: &str = "These casualties pass the largest figure the recording holds";

type Identity = (u32, u32);

fn ends(key: u128) -> (Identity, Identity) {
    let field = |shift: u32| (key >> shift) as u32 & CasualtyLifetimeRow::FIELD;
    ((field(104), field(80)), (field(56), field(32)))
}

fn owner_id(slot: u32) -> u64 {
    (u64::from(slot) << 32) | u64::from(u32::MAX)
}

fn pair_id(from: u32, to: u32) -> u64 {
    (u64::from(from) << 32) | u64::from(to)
}

pub fn table_columns() -> Vec<Column> {
    vec![Column::new(FROM.key, FROM.label).format(Format::Integer), Column::new(TO.key, TO.label).format(Format::Integer), Column::new(DEALT.key, DEALT.label).format(Format::Integer)]
}

pub struct CasualtyPairs {
    shown: Shown<u64>,
    columns: [usize; 2],
    lives: HashMap<u128, (i64, i64)>,
    totals: Totals,
    ids: BTreeSet<u64>,
    refused: Option<String>,
    seen: u64,
}

impl Default for CasualtyPairs {
    fn default() -> Self {
        Self {
            shown: Shown::new(table_columns()),
            columns: [fold::column(TableId::CasualtyLifetimes, "taken_a"), fold::column(TableId::CasualtyLifetimes, "taken_b")],
            lives: HashMap::new(),
            totals: Totals::default(),
            ids: BTreeSet::new(),
            refused: None,
            seen: u64::MAX,
        }
    }
}

impl CasualtyPairs {
    fn reset(&mut self) {
        self.lives.clear();
        self.totals.clear();
        self.seen = u64::MAX;
    }

    fn refuse(&mut self, why: String) {
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.ids.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(Arc::from(why.as_str())));
        self.refused = Some(why);
    }

    fn counters(&self, input: &fold::In<'_>, slot: u32) -> Option<(i64, i64)> {
        Some((input.number(self.columns[0], slot)?, input.number(self.columns[1], slot)?))
    }

    fn update_lives(&mut self, input: &fold::In<'_>, reload: bool) -> bool {
        if !reload && input.quiet() {
            return false;
        }
        let listed = if reload { input.rows() } else { input.touched() };
        let mut changed = reload;
        for (slot, key) in listed {
            if let Some(counters) = self.counters(input, slot) {
                changed |= self.lives.insert(key, counters) != Some(counters);
            }
        }
        changed | !input.deleted().is_empty()
    }

    fn rebuild(&mut self, holders: &Holders) {
        let holding = holders.holding();
        let current = |(slot, id): Identity| holders.country(slot).is_some() && holding.ids_of_slot(slot).any(|held| held == id);
        let mut sums: BTreeMap<(u32, u32), (Option<i128>, bool)> = BTreeMap::new();
        let owners: BTreeSet<u32> = holders.slots().collect();
        for (&key, &(taken_a, taken_b)) in &self.lives {
            let (a, b) = ends(key);
            if a.0 == b.0 || !current(a) || !current(b) {
                continue;
            }
            let partial = self.totals.partial(a) || self.totals.partial(b);
            for (from, to, dealt) in [(a.0, b.0, taken_b), (b.0, a.0, taken_a)] {
                let held = sums.entry((from, to)).or_insert((Some(0), false));
                held.0 = held.0.and_then(|sum| sum.checked_add(i128::from(dealt)));
                held.1 |= partial;
            }
        }
        let mut next: BTreeSet<u64> = BTreeSet::new();
        for slot in owners {
            let id = owner_id(slot);
            next.insert(id);
            self.shown.set(id, RowKey::new(slot.to_string()), vec![count(Some(i64::from(slot)), None, None), Cell::Empty, Cell::Value(Value::NotApplicable(reason(NOT_AT_WAR)))]);
        }
        for ((from, to), (dealt, partial)) in sums {
            let id = pair_id(from, to);
            next.insert(id);
            self.shown.set(id, RowKey::new(format!("{from}>{to}")), vec![count(Some(i64::from(from)), None, None), count(Some(i64::from(to)), None, None), casualties(dealt, partial, TOO_LARGE)]);
        }
        for &gone in self.ids.difference(&next) {
            self.shown.remove(gone);
        }
        self.ids = next;
    }
}

impl Fold for CasualtyPairs {
    fn hour(&mut self, at: &Hour<'_>) {
        if at.fresh {
            self.reset();
        }
        let held = at.holders();
        let holding = held.holding();
        let (lives, totals) = (at.input(2), at.input(3));
        let recovering = self.refused.is_some();
        let why = holding
            .refused()
            .map(str::to_owned)
            .or_else(|| (!lives.complete()).then(|| format!("Casualties between countries are not known at this hour: {}", lives.refusal(TableId::CasualtyLifetimes))))
            .or_else(|| (!totals.complete()).then(|| format!("Casualties between countries are not known at this hour: {}", totals.refusal(TableId::CasualtyTotals))));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let mut changed = self.update_lives(&lives, lives.whole || lives.moved || recovering);
        changed |= !self.totals.update(&totals, totals.whole || totals.moved || recovering).is_empty();
        changed |= held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if changed || recovering {
            self.rebuild(held);
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset();
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.shown.fault()
    }

    fn shown(&self) -> &State {
        self.shown.shown()
    }
}

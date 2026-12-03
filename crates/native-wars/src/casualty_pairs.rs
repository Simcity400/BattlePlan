use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Identities, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::casualties::{Counter, Identity, Lifetime, fold_pairs};
use replay_data::rows::TableId;
use widget_core::model::{Cell, Column, RowKey};
use widget_core::{Format, Value};

use crate::casualty_totals::{self, IdentityBook, LAST_HOUR, Totals, casualties};

pub const FROM: ColumnSpec = ColumnSpec::new(views::pairs::FROM, CellKind::Value, "The deterministic entity id of the country identity that dealt the casualties (ordinal << 32 | slot)").label("Dealt by");
pub const TO: ColumnSpec = ColumnSpec::new(views::pairs::TO, CellKind::Value, "The deterministic entity id of the country identity that took them on a pair row; empty on a country identity's own row").label("Taken by");
pub const DEALT: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "On a pair row, the personnel casualties the first country dealt to the second, summed over every war relation between them since the stretch began, an ended one at its last recorded count; on a country's own row, not applicable: the two were not at war in this stretch",
)
.label("Casualties dealt")
.unit("casualties");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "On an owner row, the canonical holder slot of the country identity").label("Slot");

pub static CASUALTY_PAIRS: Descriptor = Descriptor {
    name: "wars.casualty-pairs",
    version: 1,
    title: "Casualties between countries",
    shape: Shape::Table,
    key: "On an owner row, TAG#slot (while live) or TAG#slot@last (when departed), carrying its identity cells and entity id in from; on a pair row, from>to for the casualties one witnessed identity dealt another (including departed identities)",
    columns: &[FROM, TO, DEALT, NAME, PAINT, ART, TAG, LAST_HOUR, SLOT],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag, CasualtyLifetimes or CasualtyTotals is not complete; a pair either of whose countries' war history fell partly in a recording gap is an at-least lower bound; an unrecorded lifetime counter leaves that pair not recorded; departed identities keep their pairs under their last witnessed tag, identity and hour; a relation with an identity the branch never saw holding a slot is not shown, because no tag names it; a running total from the start of the stretch, so a relation that ended before the stretch began is not counted",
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
    seed: Seed::BranchStart,
    series: false,
    open: |_, facts| fold::lent(CasualtyPairs::new(facts), facts, DATASET.inputs),
};

pub const NOT_AT_WAR: &str = "Not at war: these countries dealt each other no casualties in this stretch";
pub const COUNTER_NOT_RECORDED: &str = "A war relation's casualties were not recorded at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum RowId {
    Owner(u32, u32),
    Pair(u32, u32, u32, u32),
}

fn end_tag(slot: u32, ordinal: u32) -> String {
    if ordinal == 0 { slot.to_string() } else { format!("{slot}.{ordinal}") }
}

pub fn table_columns() -> Vec<Column> {
    vec![
        Column::new(FROM.key, FROM.label).format(Format::Integer),
        Column::new(TO.key, TO.label).format(Format::Integer),
        Column::new(DEALT.key, DEALT.label).format(Format::Integer),
        Column::new(NAME.key, NAME.label),
        Column::new(PAINT.key, PAINT.label),
        Column::new(ART.key, ART.label),
        Column::new(TAG.key, TAG.label),
        Column::new(LAST_HOUR.key, LAST_HOUR.label).format(Format::Integer),
        Column::new(SLOT.key, SLOT.label).format(Format::Integer),
    ]
}

pub struct CasualtyPairs {
    shown: Shown<RowId>,
    identities: Arc<Identities>,
    book: IdentityBook,
    columns: [usize; 2],
    lives: HashMap<u128, Option<(i64, i64)>>,
    totals: Totals,
    ids: BTreeSet<RowId>,
    refused: Option<String>,
    seen: u64,
}

impl CasualtyPairs {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::new(table_columns()),
            identities: Arc::clone(&facts.identities),
            book: IdentityBook::new(),
            columns: [fold::column(TableId::CasualtyLifetimes, "taken_a"), fold::column(TableId::CasualtyLifetimes, "taken_b")],
            lives: HashMap::new(),
            totals: Totals::default(),
            ids: BTreeSet::new(),
            refused: None,
            seen: u64::MAX,
        }
    }

    fn reset_stretch(&mut self) {
        self.lives.clear();
        self.book.close_open();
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
            let counters = self.counters(input, slot);
            changed |= self.lives.insert(key, counters) != Some(counters);
        }
        changed | !input.deleted().is_empty()
    }

    fn rebuild(&mut self, holders: &Holders, hour: i32) {
        let counters: Vec<Counter> = self
            .lives
            .iter()
            .map(|(&key, &taken)| {
                let life = Lifetime::of(key);
                Counter { a: life.a, b: life.b, taken }
            })
            .collect();
        let pairs = fold_pairs(&counters, |id| self.book.get(id).is_some(), |id| self.totals.partial(id));

        let mut owners: BTreeSet<Identity> = self.book.live_ids().collect();
        for &(from, to) in pairs.keys() {
            owners.insert(from);
            owners.insert(to);
        }

        let mut next: BTreeSet<RowId> = BTreeSet::new();
        for id in owners {
            let Some(rec) = self.book.get(id) else { continue };
            let (Some(key), Some(id_cells)) = (self.book.row_key(id, holders), self.book.cells(id, holders, &self.identities, hour)) else {
                continue;
            };
            let row_id = RowId::Owner(rec.slot, rec.ordinal);
            next.insert(row_id);
            let entity = rec.entity_id();
            let last_hour = if rec.live { Cell::Empty } else { count(Some(i64::from(rec.last_hour)), None, None) };
            let mut cells = Vec::with_capacity(9);
            cells.push(count(i64::try_from(entity).ok(), None, None));
            cells.push(Cell::Empty);
            cells.push(Cell::Value(Value::NotApplicable(reason(NOT_AT_WAR))));
            cells.extend(id_cells);
            cells.push(last_hour);
            cells.push(count(Some(i64::from(rec.slot)), None, None));
            self.shown.set(row_id, key, cells);
        }

        for ((from, to), sum) in pairs {
            let (Some(from_rec), Some(to_rec)) = (self.book.get(from), self.book.get(to)) else { continue };
            let row_id = RowId::Pair(from_rec.slot, from_rec.ordinal, to_rec.slot, to_rec.ordinal);
            next.insert(row_id);
            let from_entity = from_rec.entity_id();
            let to_entity = to_rec.entity_id();
            let key = RowKey::new(format!("{}>{}", end_tag(from_rec.slot, from_rec.ordinal), end_tag(to_rec.slot, to_rec.ordinal)));
            let cells = vec![
                count(i64::try_from(from_entity).ok(), None, None),
                count(i64::try_from(to_entity).ok(), None, None),
                casualties(sum.dealt, sum.incomplete, COUNTER_NOT_RECORDED),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
            ];
            self.shown.set(row_id, key, cells);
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
            self.reset_stretch();
        }
        let book_dirty = self.book.update(&at.input(0), &at.input(1), at.hour);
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
        let mut changed = !book_dirty.is_empty();
        changed |= self.update_lives(&lives, lives.whole || lives.moved || recovering);
        changed |= !self.totals.update(&totals, totals.whole || totals.moved || recovering).is_empty();
        changed |= held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        if changed || recovering {
            self.rebuild(held, at.hour);
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset_stretch();
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }


    fn settle(&mut self) -> bool {

        self.shown.settle()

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

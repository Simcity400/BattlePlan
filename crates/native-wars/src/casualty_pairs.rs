use std::collections::BTreeSet;
use std::sync::Arc;

use dataset::fold::{self, Dataset, Facts, Fold, HOLDER_TABLES, Holders, Hour, Input, Seed, Stored};
use dataset::handover::{self, Scalars, StateKey};
use dataset::rows::{Population, count, label, reason};
use dataset::{ART, Cadence, CellKind, ColumnSpec, Descriptor, Identities, NAME, PAINT, Shape, Shown, State, TAG};
use game_model::casualties::{Identity, fold_pairs};
use replay_data::rows::TableId;
use widget_data::model::{Cell, CodecError, Column, Reader, RowKey, Writer};
use widget_data::{Format, Value};

use crate::casualty_lives::BranchLives;
use crate::casualty_totals::{self, IdentityBook, LAST_HOUR, Totals, casualties, one_record, put_why, why_of};

pub const FROM: ColumnSpec = ColumnSpec::new(views::pairs::FROM, CellKind::Value, "The deterministic entity id of the country identity that dealt the casualties (ordinal << 32 | slot)").label("Dealt By");
pub const TO: ColumnSpec = ColumnSpec::new(views::pairs::TO, CellKind::Value, "The deterministic entity id of the country identity that took them on a pair row; empty on a country identity's own row").label("Taken By");
pub const DEALT: ColumnSpec = ColumnSpec::new(
    "dealt",
    CellKind::Value,
    "On a pair row, the personnel casualties the first country dealt to the second, summed over every war relation between them since the branch began, across loads, an ended one at its last recorded count; on a country's own row, not applicable: the two were not at war on this branch",
)
.label("Casualties Dealt")
.unit("Casualties");
pub const SLOT: ColumnSpec = ColumnSpec::new("slot", CellKind::Value, "On an owner row, the canonical holder slot of the country identity").label("Slot");

pub static CASUALTY_PAIRS: Descriptor = Descriptor {
    name: "wars.casualty-pairs",
    version: 3,
    title: "Casualties between countries",
    shape: Shape::Table,
    key: "On an owner row, TAG#slot (while live) or TAG#slot@last (when departed), carrying its identity cells and entity id in from; on a pair row, from>to for the casualties one witnessed identity dealt another (including departed identities)",
    columns: &[FROM, TO, DEALT, NAME, PAINT, ART, TAG, LAST_HOUR, SLOT],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while who holds each tag, CasualtyLifetimes or CasualtyTotals is not complete; a pair either of whose countries' war history fell partly in a recording gap is an at-least lower bound; an unrecorded lifetime counter leaves that pair not recorded; departed identities keep their pairs under their last witnessed tag, identity and hour; a relation with an identity the branch never saw holding a slot is not shown, because no tag names it; a running total from the start of the branch, so a relation that ended before a load stays counted after it, and one live when the recording went dark and not seen again makes its countries' pairs at-least lower bounds",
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

pub const NOT_AT_WAR: &str = "Not at war";
pub const COUNTER_NOT_RECORDED: &str = "A war relation's casualties were not recorded at this hour";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum RowId {
    Owner(u32, u32),
    Pair(u32, u32, u32, u32),
}

impl StateKey for RowId {
    fn put(self, w: &mut Writer) {
        match self {
            RowId::Owner(slot, ordinal) => {
                w.u8(0);
                (slot, ordinal).put(w);
            }
            RowId::Pair(from_slot, from_ordinal, to_slot, to_ordinal) => {
                w.u8(1);
                (from_slot, from_ordinal, to_slot, to_ordinal).put(w);
            }
        }
    }

    fn take(r: &mut Reader<'_>) -> Result<Self, CodecError> {
        Ok(match r.u8()? {
            0 => {
                let (slot, ordinal) = <(u32, u32)>::take(r)?;
                RowId::Owner(slot, ordinal)
            }
            1 => {
                let (from_slot, from_ordinal, to_slot, to_ordinal) = <(u32, u32, u32, u32)>::take(r)?;
                RowId::Pair(from_slot, from_ordinal, to_slot, to_ordinal)
            }
            tag => return Err(CodecError::BadTag(tag)),
        })
    }
}

const FIELDS_PART: u8 = handover::OWN;
const BOOK_PART: u8 = handover::OWN + 2;
const LIVES_PART: u8 = handover::OWN + 7;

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
    lives: BranchLives,
    totals: Totals,
    ids: BTreeSet<RowId>,
    refused: Option<String>,
    seen: u64,
    told: Scalars,
}

impl CasualtyPairs {
    pub fn new(facts: &Facts) -> Self {
        Self {
            shown: Shown::compact(table_columns()),
            identities: Arc::clone(&facts.identities),
            book: IdentityBook::new(),
            lives: BranchLives::new(),
            totals: Totals::default(),
            ids: BTreeSet::new(),
            refused: None,
            seen: u64::MAX,
            told: Scalars::default(),
        }
    }

    fn scalars(&self) -> Vec<u8> {
        handover::bytes(|w| put_why(&self.refused, w))
    }

    fn reset_stretch(&mut self) {
        self.book.close_open();
        self.totals.clear();
        self.seen = u64::MAX;
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        self.lives.dark();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.ids.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }

    fn rebuild(&mut self, holders: &Holders, hour: i32) {
        let counters = self.lives.counters();
        let pairs = fold_pairs(&counters, |id| self.book.get(id).is_some(), |id| self.lives.partial(id));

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
            cells.push(Cell::Value(Value::NotApplicable(label(NOT_AT_WAR))));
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

    fn emit_owner_if_missing(&mut self, id: Identity, holders: &Holders, hour: i32) {
        let Some(rec) = self.book.get(id) else { return };
        let row_id = RowId::Owner(rec.slot, rec.ordinal);
        if self.ids.contains(&row_id) {
            return;
        }
        let (Some(key), Some(id_cells)) = (self.book.row_key(id, holders), self.book.cells(id, holders, &self.identities, hour)) else {
            return;
        };
        let entity = rec.entity_id();
        let last_hour = if rec.live { Cell::Empty } else { count(Some(i64::from(rec.last_hour)), None, None) };
        let mut cells = Vec::with_capacity(9);
        cells.push(count(i64::try_from(entity).ok(), None, None));
        cells.push(Cell::Empty);
        cells.push(Cell::Value(Value::NotApplicable(label(NOT_AT_WAR))));
        cells.extend(id_cells);
        cells.push(last_hour);
        cells.push(count(Some(i64::from(rec.slot)), None, None));
        self.shown.set(row_id, key, cells);
        self.ids.insert(row_id);
    }

    fn update_pair(&mut self, a: Identity, b: Identity, holders: &Holders, hour: i32) {
        if a == b {
            return;
        }
        let (Some(a_rec), Some(b_rec)) = (self.book.get(a).cloned(), self.book.get(b).cloned()) else {
            return;
        };
        let Some((ab, ba)) = self.lives.pair_sums(a, b) else {
            return;
        };
        self.emit_owner_if_missing(a, holders, hour);
        self.emit_owner_if_missing(b, holders, hour);
        for (from_rec, to_rec, sum) in [(&a_rec, &b_rec, ab), (&b_rec, &a_rec, ba)] {
            let row_id = RowId::Pair(from_rec.slot, from_rec.ordinal, to_rec.slot, to_rec.ordinal);
            self.ids.insert(row_id);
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
            .cloned()
            .or_else(|| (!lives.complete()).then(|| lives.refused("Casualties between countries are")))
            .or_else(|| (!totals.complete()).then(|| totals.refused("Casualties between countries are")));
        if let Some(why) = why {
            self.refuse(why);
            return;
        }
        let lives_reload = lives.whole || lives.moved || recovering;
        let (dirty_pairs, lower_changed) = self.lives.update_pairs(&lives, lives_reload);
        let reload = totals.whole || totals.moved || recovering;
        let touched = self.totals.update(&totals, reload);
        let checked: Vec<Identity> = if reload { self.totals.identities().collect() } else { touched.iter().copied().collect() };
        let flagged = self.lives.flag(&self.totals, checked);
        let holders_moved = held.whole() || held.renamed() || holding.version() != self.seen;
        self.seen = holding.version();
        if recovering {
            self.shown.refuse(None);
            self.refused = None;
        }
        let full = recovering || !book_dirty.is_empty() || holders_moved || lower_changed || !flagged.is_empty() || lives_reload;
        if full {
            self.rebuild(held, at.hour);
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        } else if !dirty_pairs.is_empty() {
            for (a, b) in dirty_pairs {
                self.update_pair(a, b, held, at.hour);
            }
            self.shown.populate(Population { refused: holding.unresolved().map(|why| reason(&why)), unplaced: 0, breakdown: None });
        }
    }

    fn gap(&mut self, why: &str) {
        self.reset_stretch();
        self.refused = None;
        self.refuse(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.lives.settle();
        self.book.settle();
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.lives.settle();
        self.book.settle();
        self.shown.take_changed(out)
    }


    fn settle(&mut self) -> bool {

        self.lives.settle();
        self.book.settle();
        self.shown.settle()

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

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        out(handover::key(FIELDS_PART, 0), self.scalars().as_slice());
        self.shown.export(handover::SHOWN, out) && self.lives.export(LIVES_PART, out) && self.book.export(BOOK_PART, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        let mut parts = vec![handover::SHOWN, FIELDS_PART];
        parts.extend(IdentityBook::parts(BOOK_PART));
        parts.extend(BranchLives::parts(LIVES_PART));
        handover::claimed(records, &parts)?;
        self.refused = one_record(records, FIELDS_PART, "casualty pairs' fields", why_of)?;
        self.told.import();
        self.shown.import(handover::SHOWN, records)?;
        self.lives.import(LIVES_PART, records)?;
        self.book.import(BOOK_PART, records)?;
        self.ids = self.shown.ids().collect();
        Ok(())
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        let scalars = self.told.changed(handover::key(FIELDS_PART, 0), self.scalars(), out);
        let shown = self.shown.changed(handover::SHOWN, out);
        let lives = self.lives.changed(LIVES_PART, out);
        let book = self.book.changed(BOOK_PART, out);
        scalars && shown && lives && book
    }
}

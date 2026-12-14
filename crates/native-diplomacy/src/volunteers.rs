use std::collections::{BTreeMap, BTreeSet};

use dataset::fold::{self, Dataset, Fold, Hour, In, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Shape, Shown, State};
use replay_data::rows::{MilitaryAidRow, TableId, TagHolderRow};
use widget_data::model::{Cell, Column, Paint, RowKey};
use widget_data::{Fixed, Format, Value};

pub const COL_FROM: &str = "from";
pub const COL_TO: &str = "to";
pub const COL_DIVISIONS: &str = "divisions";
pub const COL_VOLUNTEERS: &str = "part:volunteers";
pub const COL_EXPEDITIONARIES: &str = "part:expeditionaries";

pub const NOT_RECORDED: &str = "A sender's divisions were not recorded at this hour";
pub const UNLINKED: &str = "Which country these forces serve with, or come from, was not recorded at this hour";

pub static VOLUNTEERS: Descriptor = Descriptor {
    name: "diplomacy.volunteers",
    version: 1,
    title: "Volunteers & expeditionaries",
    shape: Shape::Table,
    key: "from>to for a sender and host canonical holder slot pair with active volunteer or expeditionary divisions, or from for a sender whose hosts were not recorded",
    columns: &[
        ColumnSpec::new(COL_FROM, CellKind::Value, "The sending country's canonical holder slot, matching the #slot suffix in world.countries").label("From"),
        ColumnSpec::new(COL_TO, CellKind::Value, "The hosting country's canonical holder slot on a pair row; empty on a sender coverage row").label("To"),
        ColumnSpec::new(COL_DIVISIONS, CellKind::Value, "Total volunteer and expeditionary divisions sent from this sender to this host, or not recorded when either channel is not recorded").label("Divisions"),
        ColumnSpec::new(COL_VOLUNTEERS, CellKind::Value, "Volunteer divisions sent from this sender to this host").label("Volunteers"),
        ColumnSpec::new(COL_EXPEDITIONARIES, CellKind::Value, "Expeditionary divisions sent from this sender to this host").label("Expeditionary Forces"),
    ],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is refused while MilitaryAid is not complete, carries an unsupported channel, or holds only unidentified or unrecorded coverage markers with no witnessed pair; a pair whose sender has an unrecorded channel marker keeps the witnessed channel and leaves the unrecorded channel and total not recorded",
};

const INPUTS: [Input; 1] = [Input { table: TableId::MilitaryAid, columns: &["divisions"], keyed: false }];

pub static DATASET: Dataset = Dataset {
    descriptor: &VOLUNTEERS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, _| Box::new(Volunteers::new()),
};

pub fn table_columns() -> Vec<Column> {
    vec![
        Column::new(COL_FROM, "From").format(Format::Integer),
        Column::new(COL_TO, "To").format(Format::Integer),
        Column::new(COL_DIVISIONS, "Divisions").format(Format::Integer),
        Column::new(COL_VOLUNTEERS, "Volunteers").format(Format::Integer).paint(Paint::Series(0)),
        Column::new(COL_EXPEDITIONARIES, "Expeditionary Forces").format(Format::Integer).paint(Paint::Series(1)),
    ]
}

fn decode_key(key: u128) -> (u32, u32, u8) {
    ((key >> 40) as u32, ((key >> 8) & u128::from(u32::MAX)) as u32, (key & 0xFF) as u8)
}

fn pair_key(sender: u32, host: u32) -> u64 {
    (u64::from(sender) << 32) | u64::from(host)
}

fn owner_key(sender: u32) -> u64 {
    (u64::from(sender) << 32) | u64::from(TagHolderRow::NONE)
}

fn channel_value(raw: Option<Option<i64>>, sender_unread: bool) -> Value {
    match raw {
        Some(Some(value)) => Value::known(Fixed::from(value)),
        Some(None) => Value::NotRecorded(reason(NOT_RECORDED)),
        None if sender_unread => Value::NotRecorded(reason(NOT_RECORDED)),
        None => Value::Zero,
    }
}

fn total_value(volunteers: &Value, expeditionaries: &Value) -> Value {
    if let Value::NotRecorded(why) = volunteers {
        return Value::NotRecorded(why.clone());
    }
    if let Value::NotRecorded(why) = expeditionaries {
        return Value::NotRecorded(why.clone());
    }
    let sum = volunteers.exact().map_or(0, |v| v.trunc()) + expeditionaries.exact().map_or(0, |v| v.trunc());
    if sum == 0 { Value::Zero } else { Value::known(Fixed::integer(sum)) }
}

pub struct Volunteers {
    shown: Shown<u64>,
    divisions_col: usize,
    rows: BTreeMap<(u32, u32, u8), Option<i64>>,
    complete: bool,
    keys: BTreeSet<u64>,
    refused: Option<String>,
}

impl Default for Volunteers {
    fn default() -> Self {
        Self::new()
    }
}

impl Volunteers {
    pub fn new() -> Self {
        Self {
            shown: Shown::new(table_columns()),
            divisions_col: fold::column(TableId::MilitaryAid, "divisions"),
            rows: BTreeMap::new(),
            complete: false,
            keys: BTreeSet::new(),
            refused: None,
        }
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }

    fn update_aid(&mut self, aid: &In<'_>) -> bool {
        if !aid.complete() {
            let changed = self.complete || !self.rows.is_empty();
            self.rows.clear();
            self.complete = false;
            return changed;
        }
        if aid.whole || !self.complete {
            self.rows.clear();
            for (slot, key) in aid.rows() {
                let decoded = decode_key(key);
                if decoded.2 == MilitaryAidRow::TALLIES {
                    continue;
                }
                self.rows.insert(decoded, aid.number(self.divisions_col, slot));
            }
            self.complete = true;
            return true;
        }
        if aid.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in aid.deleted() {
            let decoded = decode_key(key);
            if decoded.2 != MilitaryAidRow::TALLIES {
                changed |= self.rows.remove(&decoded).is_some();
            }
        }
        for (slot, key) in aid.touched() {
            let decoded = decode_key(key);
            if decoded.2 == MilitaryAidRow::TALLIES {
                continue;
            }
            let val = aid.number(self.divisions_col, slot);
            changed |= self.rows.insert(decoded, val) != Some(val);
        }
        changed
    }
}

impl Fold for Volunteers {
    fn hour(&mut self, at: &Hour<'_>) {
        let aid = at.input(0);
        let changed = self.update_aid(&aid);
        if !aid.complete() {
            self.refuse(aid.refusal());
            return;
        }
        if self.rows.keys().any(|&(_, _, channel)| channel != MilitaryAidRow::VOLUNTEERS && channel != MilitaryAidRow::EXPEDITIONARIES) {
            self.refuse("This kind of military aid is not one the recording names".to_owned());
            return;
        }
        if self.refused.is_none() && !changed {
            return;
        }

        let none = TagHolderRow::NONE;
        let mut pairs: BTreeMap<(u32, u32), (Option<Option<i64>>, Option<Option<i64>>)> = BTreeMap::new();
        let mut sender_unread: BTreeMap<u32, (bool, bool)> = BTreeMap::new();
        let mut unlinked = 0u32;

        for (&(sender, host, channel), &divisions) in &self.rows {
            if sender == none {
                unlinked = unlinked.saturating_add(1);
                continue;
            }
            if host == none {
                let entry = sender_unread.entry(sender).or_insert((false, false));
                if channel == MilitaryAidRow::VOLUNTEERS {
                    entry.0 = true;
                } else {
                    entry.1 = true;
                }
                continue;
            }
            if matches!(divisions, Some(value) if value <= 0) {
                continue;
            }
            let entry = pairs.entry((sender, host)).or_insert((None, None));
            if channel == MilitaryAidRow::VOLUNTEERS {
                entry.0 = Some(divisions);
            } else {
                entry.1 = Some(divisions);
            }
        }

        let unplaced = u32::try_from(sender_unread.len()).unwrap_or(u32::MAX).saturating_add(unlinked);
        if pairs.is_empty() && unplaced > 0 {
            let why = if unlinked > 0 { UNLINKED } else { NOT_RECORDED };
            self.refuse(why.to_owned());
            return;
        }

        if self.refused.take().is_some() {
            self.shown.refuse(None);
        }

        let mut next_keys: BTreeSet<u64> = BTreeSet::new();
        for (&(sender, host), &(vol_raw, exp_raw)) in &pairs {
            let (vol_unread, exp_unread) = sender_unread.get(&sender).copied().unwrap_or((false, false));
            let vol = channel_value(vol_raw, vol_unread);
            let exp = channel_value(exp_raw, exp_unread);
            let total = total_value(&vol, &exp);
            let key = pair_key(sender, host);
            next_keys.insert(key);
            self.shown.set(
                key,
                RowKey::new(format!("{sender}>{host}")),
                vec![
                    count(Some(i64::from(sender)), None, None),
                    count(Some(i64::from(host)), None, None),
                    Cell::Value(total),
                    Cell::Value(vol),
                    Cell::Value(exp),
                ],
            );
        }
        for (&sender, &(vol_unread, exp_unread)) in &sender_unread {
            let key = owner_key(sender);
            next_keys.insert(key);
            let vol = if vol_unread { Value::NotRecorded(reason(NOT_RECORDED)) } else { Value::Zero };
            let exp = if exp_unread { Value::NotRecorded(reason(NOT_RECORDED)) } else { Value::Zero };
            self.shown.set(
                key,
                RowKey::new(sender.to_string()),
                vec![
                    count(Some(i64::from(sender)), None, None),
                    Cell::Empty,
                    Cell::Value(Value::NotRecorded(reason(NOT_RECORDED))),
                    Cell::Value(vol),
                    Cell::Value(exp),
                ],
            );
        }
        for gone in self.keys.difference(&next_keys).copied() {
            self.shown.remove(gone);
        }
        self.keys = next_keys;

        let refused = (unplaced > 0).then(|| reason(if unlinked > 0 { UNLINKED } else { NOT_RECORDED }));
        self.shown.populate(Population { refused, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.rows.clear();
        self.complete = false;
        self.keys.clear();
        self.shown.clear();
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why)));
        self.refused = Some(why.to_owned());
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.shown.take(out)
    }

    fn take_changed(&mut self, out: &mut dataset::Changed) -> bool {
        self.shown.take_changed(out)
    }

    fn settle(&mut self) -> bool {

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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::make_campaign;
    use dataset::Facts;
    use dataset::testing::snapshot;
    use replay_data::rows::{MilitaryAidRow, Recorded, TableId, TagHolderRow};
    use widget_data::model::{Cell, RowKey};
    use widget_data::{Fixed, Value};

    fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
        let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key:?}"));
        let column = state.table.column(col).unwrap_or_else(|| panic!("missing column {col:?}"));
        state.table.cell(row, column)
    }

    fn row(sender: u32, host: u32, channel: u8, divisions: Recorded<i64>) -> MilitaryAidRow {
        MilitaryAidRow { sender, host, channel, divisions }
    }

    #[test]
    fn volunteers_records_channels_totals_coverage_markers_refusals_and_gaps() {
        let none = TagHolderRow::NONE;
        let campaign = make_campaign!(Facts::default(), 8, vec![(0, 0, 5), (0, 7, 7)], |s, h| {
            if h == 3 {
                return;
            }
            let rows = match h {
                0 => vec![
                    row(1, 2, MilitaryAidRow::VOLUNTEERS, Recorded::Value(3)),
                    row(1, 2, MilitaryAidRow::EXPEDITIONARIES, Recorded::Value(2)),
                    row(1, 2, MilitaryAidRow::TALLIES, Recorded::Value(9)),
                    row(3, 2, MilitaryAidRow::VOLUNTEERS, Recorded::Value(0)),
                    row(4, 2, MilitaryAidRow::EXPEDITIONARIES, Recorded::NotRecorded),
                ],
                1 => vec![
                    row(1, 2, MilitaryAidRow::VOLUNTEERS, Recorded::Value(4)),
                    row(1, none, MilitaryAidRow::EXPEDITIONARIES, Recorded::NotRecorded),
                    row(3, none, MilitaryAidRow::VOLUNTEERS, Recorded::NotRecorded),
                ],
                2 => vec![row(none, none, MilitaryAidRow::VOLUNTEERS, Recorded::NotRecorded)],
                4 => vec![
                    row(1, 2, MilitaryAidRow::VOLUNTEERS, Recorded::Value(5)),
                    row(none, none, MilitaryAidRow::EXPEDITIONARIES, Recorded::NotRecorded),
                ],
                5 => vec![row(1, 2, 7, Recorded::Value(1))],
                7 => vec![row(2, 1, MilitaryAidRow::EXPEDITIONARIES, Recorded::Value(6))],
                _ => Vec::new(),
            };
            snapshot(s, TableId::MilitaryAid, &rows);
        });

        let instance = VOLUNTEERS.instance(VOLUNTEERS.defaults());
        let states = dataset_fixtures::states(&campaign, dataset::Registration::Chain(&DATASET), &instance);

        assert_eq!(states[&0].missing, None);
        assert_eq!(cell(&states[&0], "1>2", COL_DIVISIONS), &Cell::Value(Value::known(Fixed::integer(5))));
        assert_eq!(cell(&states[&0], "1>2", COL_VOLUNTEERS), &Cell::Value(Value::known(Fixed::integer(3))));
        assert_eq!(cell(&states[&0], "1>2", COL_EXPEDITIONARIES), &Cell::Value(Value::known(Fixed::integer(2))));
        assert!(states[&0].table.position(&RowKey::from("3>2")).is_none(), "zero divisions is omitted");
        assert!(matches!(cell(&states[&0], "4>2", COL_DIVISIONS), Cell::Value(Value::NotRecorded(r)) if r.as_str() == NOT_RECORDED));
        assert_eq!(cell(&states[&0], "4>2", COL_VOLUNTEERS), &Cell::Value(Value::Zero));
        assert!(matches!(cell(&states[&0], "4>2", COL_EXPEDITIONARIES), Cell::Value(Value::NotRecorded(r)) if r.as_str() == NOT_RECORDED));

        assert_eq!(states[&1].missing, None);
        assert_eq!(cell(&states[&1], "1>2", COL_VOLUNTEERS), &Cell::Value(Value::known(Fixed::integer(4))));
        assert!(matches!(cell(&states[&1], "1>2", COL_EXPEDITIONARIES), Cell::Value(Value::NotRecorded(r)) if r.as_str() == NOT_RECORDED));
        assert!(matches!(cell(&states[&1], "1>2", COL_DIVISIONS), Cell::Value(Value::NotRecorded(r)) if r.as_str() == NOT_RECORDED));
        assert!(matches!(cell(&states[&1], "3", COL_VOLUNTEERS), Cell::Value(Value::NotRecorded(r)) if r.as_str() == NOT_RECORDED));
        assert_eq!(cell(&states[&1], "3", COL_TO), &Cell::Empty);
        let pop1 = dataset::rows::population(&states[&1]);
        assert_eq!(pop1.unplaced, 2);
        assert_eq!(pop1.refused.as_ref().map(|r| r.as_str()), Some(NOT_RECORDED));

        assert_eq!(states[&2].missing.as_deref(), Some(UNLINKED), "only an unlinked marker refuses the hour instead of showing empty");
        assert!(states[&3].missing.as_deref().is_some_and(|m| m.ends_with("not recorded at this hour")), "got {:?}", states[&3].missing);

        assert_eq!(states[&4].missing, None);
        assert_eq!(cell(&states[&4], "1>2", COL_DIVISIONS), &Cell::Value(Value::known(Fixed::integer(5))));
        let pop4 = dataset::rows::population(&states[&4]);
        assert_eq!(pop4.unplaced, 1);
        assert_eq!(pop4.refused.as_ref().map(|r| r.as_str()), Some(UNLINKED));

        assert!(states[&5].missing.as_deref().is_some_and(|m| m.contains("not one the recording names")), "got {:?}", states[&5].missing);
        assert!(states[&6].missing.is_some(), "gap hour is refused");

        assert_eq!(states[&7].missing, None);
        assert_eq!(cell(&states[&7], "2>1", COL_DIVISIONS), &Cell::Value(Value::known(Fixed::integer(6))));
        assert_eq!(cell(&states[&7], "2>1", COL_VOLUNTEERS), &Cell::Value(Value::Zero));
        assert_eq!(cell(&states[&7], "2>1", COL_EXPEDITIONARIES), &Cell::Value(Value::known(Fixed::integer(6))));

    }
}

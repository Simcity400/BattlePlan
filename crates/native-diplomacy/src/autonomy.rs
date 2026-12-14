use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use dataset::fold::{self, Dataset, Fold, HOLDER_TABLES, Holding, Hour, Input, Seed, Stored};
use dataset::rows::{Population, count, reason};
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Names, Shape, Shown, State};
use replay_data::rows::TableId;
use widget_data::model::{Cell, Column, RowKey};
use widget_data::{Fixed, Format, NumberFormat, Text, TextValue, Value};

pub const COL_SUBJECT_SLOT: &str = "subject.slot";
pub const COL_OVERLORD_SLOT: &str = "overlord.slot";
pub const COL_TIER: &str = "tier";
pub const COL_TIER_TOKEN: &str = "tier.token";
pub const COL_SCORE: &str = "score";
pub const COL_LOWER: &str = "lower";
pub const COL_UPPER: &str = "upper";
pub const COL_PROGRESS: &str = "progress";

pub const UNREADABLE_SUBJECT: &str = "When a subject relation began or ended was not recorded at this hour";
pub const NO_AUTONOMY_ROW: &str = "The game holds no autonomy level for this subject: its subject relation was applied without one";
pub const NO_TIER: &str = "The subject's autonomy tier is not recorded at this hour";
pub const NO_SCORE: &str = "The subject's autonomy score or bounds are not recorded at this hour";
pub const NO_HOLDER: &str = "This country is not known at this hour";

pub static AUTONOMY_LEVELS: Descriptor = Descriptor {
    name: "diplomacy.autonomy-levels",
    version: 1,
    title: "Autonomy levels",
    shape: Shape::Table,
    key: "The active subject relation's overlord and subject ids (overlord>subject); one row for every active subject relation at the hour",
    columns: &[
        ColumnSpec::new(COL_SUBJECT_SLOT, CellKind::Value, "The subject's canonical holder slot in world.countries, or not recorded when the subject id resolves to no held slot at this hour").label("Subject Slot"),
        ColumnSpec::new(COL_OVERLORD_SLOT, CellKind::Value, "The overlord's canonical holder slot in world.countries, or not recorded when the overlord id resolves to no held slot at this hour").label("Overlord Slot"),
        ColumnSpec::new(COL_TIER, CellKind::Text, "The subject's autonomy tier name from the recording's own localisation, or the recorded tier id where the localisation has no entry for it").label("Tier"),
        ColumnSpec::new(COL_TIER_TOKEN, CellKind::Text, "The subject's recorded autonomy tier id as the game spells it").label("Tier ID"),
        ColumnSpec::new(COL_SCORE, CellKind::Value, "The subject's recorded autonomy score in game units (Autonomy.score / 100,000)").label("Score").decimals(5),
        ColumnSpec::new(COL_LOWER, CellKind::Value, "The lower score bound of the subject's current autonomy tier in game units (Autonomy.lower_score / 100,000)").label("Lower").decimals(5),
        ColumnSpec::new(COL_UPPER, CellKind::Value, "The upper score bound of the subject's current autonomy tier in game units (Autonomy.upper_score / 100,000)").label("Upper").decimals(5),
        ColumnSpec::new(COL_PROGRESS, CellKind::Value, "Progress from the tier's lower bound to its upper bound in percent points, as the game's autonomy bar reads it: the score's distance above the lower bound over its distances above the lower and below the upper, clamped to 0 to 100").label("Within Level").unit("%").decimals(3),
    ],
    cadence: Cadence::Hourly,
    content: true,
    params: &[],
    missing: "The hour is refused while Subjects is not complete; while Autonomy is not complete the subject stays listed with its tier, score, bounds and progress marked not recorded with the reason; a subject the complete Autonomy holds no row for has no autonomy object in the game, and its tier, score, bounds and progress are not applicable",
};

const INPUTS: [Input; 5] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::CountryLinks, columns: &["canonical_slot"], keyed: false },
    Input { table: TableId::Subjects, columns: &["start_hour", "end_hour", "cancel"], keyed: false },
    Input { table: TableId::Autonomy, columns: &["score", "lower_score", "upper_score", "state"], keyed: false },
];

pub static DATASET: Dataset = Dataset {
    descriptor: &AUTONOMY_LEVELS,
    inputs: &INPUTS,
    stored: Stored::Chain,
    seed: Seed::HourBefore,
    series: false,
    open: |_, facts| fold::lent(AutonomyLevels::new(Arc::clone(&facts.names)), facts, DATASET.inputs),
};

pub fn table_columns() -> Vec<Column> {
    let score_fmt = Format::Number(NumberFormat::new(2));
    vec![
        Column::new(COL_SUBJECT_SLOT, "Subject Slot").format(Format::Integer),
        Column::new(COL_OVERLORD_SLOT, "Overlord Slot").format(Format::Integer),
        Column::new(COL_TIER, "Tier"),
        Column::new(COL_TIER_TOKEN, "Tier ID"),
        Column::new(COL_SCORE, "Score").format(score_fmt.clone()),
        Column::new(COL_LOWER, "Lower").format(score_fmt.clone()),
        Column::new(COL_UPPER, "Upper").format(score_fmt),
        Column::new(COL_PROGRESS, "Within Level").format(Format::RecordedPercent(widget_data::format::DEFAULT_PERCENT_DECIMALS)),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SubjectSpec {
    start: i32,
    end: i32,
    cancel: u8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct AutonomySpec {
    score: Option<i64>,
    lower: Option<i64>,
    upper: Option<i64>,
    state: Option<Vec<u8>>,
}

pub struct AutonomyLevels {
    shown: Shown<u64>,
    names: Arc<Names>,
    link_col: usize,
    subject_cols: [usize; 3],
    autonomy_cols: [usize; 4],
    links: HashMap<u32, u32>,
    links_complete: bool,
    subjects: BTreeMap<u64, Option<SubjectSpec>>,
    subjects_complete: bool,
    autonomy: HashMap<u32, AutonomySpec>,
    autonomy_refusal: Option<String>,
    keys: BTreeSet<u64>,
    next_expiry: Option<i32>,
    refused: Option<String>,
    seen_holding: u64,
    seen_holding_refused: Option<String>,
}

impl AutonomyLevels {
    pub fn new(names: Arc<Names>) -> Self {
        let subj = |name| fold::column(TableId::Subjects, name);
        let auto = |name| fold::column(TableId::Autonomy, name);
        Self {
            shown: Shown::new(table_columns()),
            names,
            link_col: fold::column(TableId::CountryLinks, "canonical_slot"),
            subject_cols: [subj("start_hour"), subj("end_hour"), subj("cancel")],
            autonomy_cols: [auto("score"), auto("lower_score"), auto("upper_score"), auto("state")],
            links: HashMap::new(),
            links_complete: false,
            subjects: BTreeMap::new(),
            subjects_complete: false,
            autonomy: HashMap::new(),
            autonomy_refusal: None,
            keys: BTreeSet::new(),
            next_expiry: None,
            refused: None,
            seen_holding: u64::MAX,
            seen_holding_refused: None,
        }
    }

    fn resolve(&self, holding: &Holding, id: u32) -> Option<u32> {
        let linked = self.links_complete.then(|| self.links.get(&id).copied().filter(|&s| holding.held(s))).flatten();
        linked.or_else(|| holding.slots_of_id(id).find(|&s| holding.held(s)))
    }

    fn refuse(&mut self, why: impl Into<widget_data::missing::Missing>) {
        let why: &widget_data::missing::Missing = &why.into();
        if self.refused.as_deref() == Some(why.as_str()) {
            return;
        }
        self.shown.clear();
        self.keys.clear();
        self.next_expiry = None;
        self.shown.populate(Population::default());
        self.shown.refuse(Some(widget_data::missing::Missing::from(why.as_str())));
        self.refused = Some(why.to_string());
    }

    fn read_subject(&self, input: &fold::In<'_>, slot: u32) -> Option<SubjectSpec> {
        let start = i32::try_from(input.number(self.subject_cols[0], slot)?).ok()?;
        let end = i32::try_from(input.number(self.subject_cols[1], slot)?).ok()?;
        let cancel = u8::try_from(input.number(self.subject_cols[2], slot)?).ok()?;
        Some(SubjectSpec { start, end, cancel })
    }

    fn read_autonomy(&self, input: &fold::In<'_>, slot: u32) -> AutonomySpec {
        AutonomySpec {
            score: input.number(self.autonomy_cols[0], slot),
            lower: input.number(self.autonomy_cols[1], slot),
            upper: input.number(self.autonomy_cols[2], slot),
            state: input.text(self.autonomy_cols[3], slot).map(<[u8]>::to_vec),
        }
    }

    fn update_links(&mut self, links_in: &fold::In<'_>) -> bool {
        if !links_in.complete() {
            let changed = self.links_complete;
            self.links.clear();
            self.links_complete = false;
            return changed;
        }
        if links_in.whole || !self.links_complete {
            self.links.clear();
            for (slot, key) in links_in.rows() {
                if let Some(canonical) = links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                    self.links.insert(key as u32, canonical);
                }
            }
            self.links_complete = true;
            return true;
        }
        if links_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in links_in.deleted() {
            changed |= self.links.remove(&(key as u32)).is_some();
        }
        for (slot, key) in links_in.touched() {
            let id = key as u32;
            match links_in.number(self.link_col, slot).and_then(|v| u32::try_from(v).ok()) {
                Some(canonical) => changed |= self.links.insert(id, canonical) != Some(canonical),
                None => changed |= self.links.remove(&id).is_some(),
            }
        }
        changed
    }

    fn update_subjects(&mut self, subjects_in: &fold::In<'_>) -> bool {
        if !subjects_in.complete() {
            let changed = self.subjects_complete;
            self.subjects.clear();
            self.subjects_complete = false;
            return changed;
        }
        if subjects_in.whole || !self.subjects_complete {
            self.subjects.clear();
            for (slot, key) in subjects_in.rows() {
                self.subjects.insert(key as u64, self.read_subject(subjects_in, slot));
            }
            self.subjects_complete = true;
            return true;
        }
        if subjects_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in subjects_in.deleted() {
            changed |= self.subjects.remove(&(key as u64)).is_some();
        }
        for (slot, key) in subjects_in.touched() {
            let spec = self.read_subject(subjects_in, slot);
            changed |= self.subjects.insert(key as u64, spec) != Some(spec);
        }
        changed
    }

    fn update_autonomy(&mut self, autonomy_in: &fold::In<'_>) -> bool {
        if !autonomy_in.complete() {
            let why = autonomy_in.refusal();
            let changed = self.autonomy_refusal.as_deref() != Some(why.as_str()) || !self.autonomy.is_empty();
            self.autonomy.clear();
            self.autonomy_refusal = Some(why.to_string());
            return changed;
        }
        if autonomy_in.whole || self.autonomy_refusal.is_some() {
            self.autonomy.clear();
            for (slot, key) in autonomy_in.rows() {
                self.autonomy.insert(key as u32, self.read_autonomy(autonomy_in, slot));
            }
            self.autonomy_refusal = None;
            return true;
        }
        if autonomy_in.quiet() {
            return false;
        }
        let mut changed = false;
        for &(_, key) in autonomy_in.deleted() {
            changed |= self.autonomy.remove(&(key as u32)).is_some();
        }
        for (slot, key) in autonomy_in.touched() {
            let spec = self.read_autonomy(autonomy_in, slot);
            changed |= self.autonomy.insert(key as u32, spec.clone()).as_ref() != Some(&spec);
        }
        changed
    }

    fn autonomy_cells(&self, subject_id: u32) -> [Cell; 6] {
        if let Some(_) = &self.autonomy_refusal {
            let why = reason("Autonomy is not recorded at this hour");
            return [
                Cell::Text(TextValue::NotRecorded(why.clone())),
                Cell::Text(TextValue::NotRecorded(why.clone())),
                Cell::Value(Value::NotRecorded(why.clone())),
                Cell::Value(Value::NotRecorded(why.clone())),
                Cell::Value(Value::NotRecorded(why.clone())),
                Cell::Value(Value::NotRecorded(why)),
            ];
        }
        let Some(reading) = self.autonomy.get(&subject_id) else {
            let why = reason(NO_AUTONOMY_ROW);
            return [
                Cell::Text(TextValue::NotApplicable(why.clone())),
                Cell::Text(TextValue::NotApplicable(why.clone())),
                Cell::Value(Value::NotApplicable(why.clone())),
                Cell::Value(Value::NotApplicable(why.clone())),
                Cell::Value(Value::NotApplicable(why.clone())),
                Cell::Value(Value::NotApplicable(why)),
            ];
        };
        let token = reading.state.as_deref().and_then(|bytes| std::str::from_utf8(bytes).ok()).filter(|s| !s.trim().is_empty());
        let (tier, tier_token) = match token {
            Some(t) => {
                let token_cell = Text::new(t).map_or_else(|_| TextValue::NotRecorded(reason(NO_TIER)), TextValue::Known);
                (Cell::Text(self.names.text(t)), Cell::Text(token_cell))
            }
            None => (Cell::Text(TextValue::NotRecorded(reason(NO_TIER))), Cell::Text(TextValue::NotRecorded(reason(NO_TIER)))),
        };
        let fixed5 = |raw: Option<i64>| match raw.and_then(|v| Fixed::from_i64(v, 5).ok()) {
            Some(v) => Cell::Value(Value::known(v)),
            None => Cell::Value(Value::NotRecorded(reason(NO_SCORE))),
        };
        let progress = match (reading.score, reading.lower, reading.upper) {
            (Some(sc), Some(lo), Some(hi)) => match Fixed::from_i64(game_model::autonomy::progress_milli(sc, lo, hi), 3) {
                Ok(milli) => Value::known(milli),
                Err(_) => Value::Zero,
            },
            _ => Value::NotRecorded(reason(NO_SCORE)),
        };
        [tier, tier_token, fixed5(reading.score), fixed5(reading.lower), fixed5(reading.upper), Cell::Value(progress)]
    }
}

impl Fold for AutonomyLevels {
    fn hour(&mut self, at: &Hour<'_>) {
        let held = at.holders();
        let holding = held.holding();
        let holding_refused_changed = self.seen_holding_refused.as_deref() != holding.refused().map(|why| why.as_str());
        let holders_changed = holding.version() != self.seen_holding || held.whole() || holding_refused_changed;
        self.seen_holding = holding.version();
        self.seen_holding_refused = holding.refused().cloned().map(String::from);

        let links_changed = self.update_links(&at.input(2));
        let subjects_in = at.input(3);
        let subjects_changed = self.update_subjects(&subjects_in);
        let autonomy_changed = self.update_autonomy(&at.input(4));

        if !subjects_in.complete() {
            self.refuse(subjects_in.refused("Subjects are"));
            return;
        }
        if self.subjects.values().any(Option::is_none) {
            self.refuse(UNREADABLE_SUBJECT.to_owned());
            return;
        }

        let expired = self.next_expiry.is_some_and(|e| at.hour >= e);
        let was_refused = self.refused.is_some();
        if was_refused {
            self.shown.refuse(None);
            self.refused = None;
        } else if !holders_changed && !links_changed && !subjects_changed && !autonomy_changed && !expired {
            return;
        }

        let mut next_keys: BTreeSet<u64> = BTreeSet::new();
        let mut next_expiry: Option<i32> = None;
        let mut unplaced: u32 = 0;
        let holding_refused = holding.refused();

        for (&key, spec) in &self.subjects {
            let Some(spec) = *spec else { continue };
            if !game_model::autonomy::is_active_subject(spec.start, spec.end, spec.cancel, at.hour) {
                continue;
            }
            if spec.end > spec.start {
                next_expiry = Some(next_expiry.map_or(spec.end, |cur| cur.min(spec.end)));
            }
            let overlord_id = (key >> 32) as u32;
            let subject_id = key as u32;
            let mut slot_cell = |id: u32| -> Cell {
                if let Some(why) = holding_refused {
                    return Cell::Value(Value::NotRecorded(reason(why)));
                }
                match self.resolve(holding, id) {
                    Some(slot) => count(Some(i64::from(slot)), None, None),
                    None => {
                        unplaced = unplaced.saturating_add(1);
                        Cell::Value(Value::NotRecorded(reason(NO_HOLDER)))
                    }
                }
            };
            let subject_slot = slot_cell(subject_id);
            let overlord_slot = slot_cell(overlord_id);
            let [tier, tier_token, score, lower, upper, progress] = self.autonomy_cells(subject_id);
            next_keys.insert(key);
            self.shown.set(
                key,
                RowKey::new(format!("{overlord_id}>{subject_id}")),
                vec![subject_slot, overlord_slot, tier, tier_token, score, lower, upper, progress],
            );
        }

        for &old in self.keys.difference(&next_keys) {
            self.shown.remove(old);
        }
        self.keys = next_keys;
        self.next_expiry = next_expiry;
        let pop_refused = holding_refused.map(|why| reason(why.as_str())).or_else(|| holding.unresolved().map(|w| reason(&w)));
        self.shown.populate(Population { refused: pop_refused, unplaced, breakdown: None });
    }

    fn gap(&mut self, why: &str) {
        self.links.clear();
        self.links_complete = false;
        self.subjects.clear();
        self.subjects_complete = false;
        self.autonomy.clear();
        self.autonomy_refusal = None;
        self.next_expiry = None;
        self.seen_holding = u64::MAX;
        self.seen_holding_refused = None;
        self.refused = None;
        self.refuse(why.to_owned());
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
    use crate::test_support::capture_states;
    use dataset::testing::{holder, snapshot};
    use dataset::{Facts, Names};
    use replay_data::rows::{AutonomyRow, CountryLinkRow, SubjectRow, TableId, TagNameRow};
    use widget_data::model::{Cell, RowKey};
    use widget_data::{Fixed, Text, TextValue, Value};

    fn cell<'a>(state: &'a State, key: &str, col: &str) -> &'a Cell {
        let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key:?}"));
        let column = state.table.column(col).unwrap_or_else(|| panic!("missing column {col:?}"));
        state.table.cell(row, column)
    }

    #[test]
    fn autonomy_fold_tracks_progress_expiry_mod_tiers_missing_autonomy_refusals_and_gaps() {
        let mut names = Names::default();
        names.insert("syn_tier_low", "Vassal Band");
        names.insert("syn_tier_high", "Chartered March");
        let facts = Facts { names: Arc::new(names), ..Facts::default() };

        let campaign = make_campaign!(facts, 9, vec![(0, 0, 6), (0, 8, 8)], |s, h| {
            let tags = [
                TagNameRow { number: 1, tag: b"KQA".to_vec() },
                TagNameRow { number: 2, tag: b"KQB".to_vec() },
                TagNameRow { number: 3, tag: b"KQC".to_vec() },
                TagNameRow { number: 4, tag: b"KQD".to_vec() },
            ];
            snapshot(s, TableId::TagNames, &tags);
            if h != 6 {
                snapshot(
                    s,
                    TableId::TagHolders,
                    &[holder("KQA", 1, 7, 9001), holder("KQB", 2, 8, 9002), holder("KQC", 3, 9, 9003), holder("KQD", 4, 10, 9004)],
                );
            }
            snapshot(
                s,
                TableId::CountryLinks,
                &[
                    CountryLinkRow { id: 9001, canonical_slot: 7 },
                    CountryLinkRow { id: 9002, canonical_slot: 8 },
                    CountryLinkRow { id: 9003, canonical_slot: 9 },
                    CountryLinkRow { id: 9004, canonical_slot: 10 },
                ],
            );
            if h == 5 {
                return;
            }
            let subjects = vec![
                SubjectRow { overlord: 9001, subject: 9002, start_hour: 0, end_hour: 0, cancel: 0, autonomy_ratio: 0, state: b"syn_tier_low".to_vec() },
                SubjectRow { overlord: 9001, subject: 9003, start_hour: 0, end_hour: 2, cancel: 0, autonomy_ratio: 0, state: b"syn_tier_low".to_vec() },
                SubjectRow { overlord: 9001, subject: 9004, start_hour: 0, end_hour: 0, cancel: 0, autonomy_ratio: 0, state: b"syn_tier_unlisted".to_vec() },
            ];
            snapshot(s, TableId::Subjects, &subjects);
            if h == 4 {
                return;
            }
            let score_2 = match h {
                3 => 1_125_000,
                4.. => 600_000,
                _ => 200_000,
            };
            let state_2 = if h >= 3 { b"syn_tier_high".to_vec() } else { b"syn_tier_low".to_vec() };
            let mut autonomy = vec![
                AutonomyRow { subject: 9002, score: score_2, lower_score: 0, upper_score: 1_000_000, state: state_2, ..AutonomyRow::default() },
                AutonomyRow { subject: 9003, score: 400_000, lower_score: 0, upper_score: 1_000_000, state: b"syn_tier_low".to_vec(), ..AutonomyRow::default() },
            ];
            if h == 1 {
                autonomy.push(AutonomyRow { subject: 9004, score: 500_000, lower_score: 1_000_000, upper_score: 1_000_000, state: b"syn_tier_unlisted".to_vec(), ..AutonomyRow::default() });
            }
            snapshot(s, TableId::Autonomy, &autonomy);
        });

        let instance = AUTONOMY_LEVELS.instance(AUTONOMY_LEVELS.defaults());
        let states = capture_states(&campaign, &DATASET, &instance);

        assert_eq!(states[0].missing, None);
        assert_eq!(cell(&states[0], "9001>9002", COL_SUBJECT_SLOT), &Cell::Value(Value::known(Fixed::integer(8))));
        assert_eq!(cell(&states[0], "9001>9002", COL_OVERLORD_SLOT), &Cell::Value(Value::known(Fixed::integer(7))));
        assert_eq!(cell(&states[0], "9001>9002", COL_TIER), &Cell::Text(TextValue::Known(Text::new("Vassal Band").unwrap())));
        assert_eq!(cell(&states[0], "9001>9002", COL_SCORE), &Cell::Value(Value::known(Fixed::from_i64(200_000, 5).unwrap())));
        assert_eq!(cell(&states[0], "9001>9002", COL_PROGRESS), &Cell::Value(Value::known(Fixed::from_i64(20_000, 3).unwrap())));
        assert!(matches!(cell(&states[0], "9001>9004", COL_PROGRESS), Cell::Value(Value::NotApplicable(r)) if r.as_str() == NO_AUTONOMY_ROW), "a subject the complete Autonomy table holds no row for has no autonomy in the game, which is no gap in the recording");
        assert!(matches!(cell(&states[0], "9001>9004", COL_TIER), Cell::Text(TextValue::NotApplicable(r)) if r.as_str() == NO_AUTONOMY_ROW));

        assert_eq!(cell(&states[1], "9001>9004", COL_PROGRESS), &Cell::Value(Value::Zero), "no room between the bounds and a score below them is an empty bar, as the game reads it");
        assert_eq!(cell(&states[1], "9001>9004", COL_TIER), &Cell::Text(TextValue::Known(widget_data::Text::new("syn_tier_unlisted").unwrap())), "a tier the localisation has no entry for is its id, as the game shows it");

        assert!(states[2].table.position(&RowKey::from("9001>9003")).is_none(), "subject expires at end_hour=2 with no Subjects edit");

        assert_eq!(cell(&states[3], "9001>9002", COL_TIER), &Cell::Text(TextValue::Known(Text::new("Chartered March").unwrap())));
        assert_eq!(cell(&states[3], "9001>9002", COL_PROGRESS), &Cell::Value(Value::known(Fixed::from_i64(100_000, 3).unwrap())), "a score past its tier's upper bound fills the bar and no more, as the game's ratio clamps");

        assert_eq!(states[4].missing, None, "missing Autonomy keeps subjects listed");
        assert!(matches!(cell(&states[4], "9001>9002", COL_PROGRESS), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Autonomy is not")));

        assert!(states[5].missing.as_deref().is_some_and(|m| m.contains("Subjects are not recorded")), "got {:?}", states[5].missing);

        assert_eq!(states[6].missing, None, "missing TagHolders keeps subjects listed with slot not recorded");
        assert!(matches!(cell(&states[6], "9001>9002", COL_SUBJECT_SLOT), Cell::Value(Value::NotRecorded(r)) if r.as_str().contains("Countries are not recorded")));

        assert!(states[7].missing.is_some(), "gap hour is refused");
        assert_eq!(states[8].missing, None);
        assert_eq!(cell(&states[8], "9001>9002", COL_PROGRESS), &Cell::Value(Value::known(Fixed::from_i64(60_000, 3).unwrap())));

    }
}

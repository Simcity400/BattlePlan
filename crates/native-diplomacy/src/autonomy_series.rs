use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::{self, Facts, HOLDER_TABLES, Holding, Hour, In, Input, Seed};
use dataset::stream::{Dark, Kind, Reading, Stream, StreamDataset};
use dataset::stream_out::SeriesOut;
use dataset::{Cadence, CellKind, ColumnSpec, Descriptor, Instance, Shape, handover};
use game_model::autonomy::{is_active_subject, progress_milli};
use replay_data::rows::TableId;

pub const ABSENT: &str = "The country is not a subject at this hour";
pub const NO_SCORE: &str = "The subject's autonomy score or bounds are not recorded at this hour";
pub const UNREADABLE: &str = "When a subject relation began or ended was not recorded at this hour";

pub const PROGRESS: ColumnSpec = ColumnSpec::new("progress", CellKind::Value, "Progress through the subject's current autonomy tier in percent points, as the game's autonomy bar reads it from Autonomy's score and bounds: the score's distance above the lower bound over its distances above the lower and below the upper, clamped to 0 to 100").label("Within Level").unit("%").decimals(3);

pub static AUTONOMY: Descriptor = Descriptor {
    name: "diplomacy.autonomy",
    version: 2,
    title: "Autonomy over time",
    shape: Shape::Series,
    key: "The subject's holder slot (the slot of world.countries' TAG#slot rows), resolved from the subject id Subjects holds through who holds each tag at the hour; a country has a value only while it is the subject of a relation that is not cancelled and not past its recorded end",
    columns: &[PROGRESS],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The hour is dark while Subjects or who holds each tag is not complete, or Subjects holds a relation it does not record in full; while Autonomy is not complete the subject's value is not recorded with the reason; a subject the complete Autonomy holds no row for has no autonomy object in the game and is absent, as is a country that is not a subject, never zero",
};

const INPUTS: [Input; 4] = [
    HOLDER_TABLES[0],
    HOLDER_TABLES[1],
    Input { table: TableId::Subjects, columns: &["start_hour", "end_hour", "cancel"], keyed: false },
    Input { table: TableId::Autonomy, columns: &["score", "lower_score", "upper_score"], keyed: false },
];

pub static DATASET: StreamDataset = StreamDataset { descriptor: &AUTONOMY, inputs: &INPUTS, kind: Kind::Series, seed: Seed::HourBefore, open, stored: dataset::Stored::Form(dataset::form::Form::new(dataset::form::Shape::Total, dataset::form::Carry::Local, dataset::form::Served::Windows)) };

fn open(_: &Instance, _: &Facts) -> Box<dyn Stream> {
    Box::new(AutonomySeries::default())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Relation {
    start: i32,
    end: i32,
    cancel: u8,
}

type Scores = [Option<i64>; 3];

fn mirror<T: PartialEq>(held: &mut BTreeMap<u64, T>, rows: &In<'_>, relist: bool, read: impl Fn(&In<'_>, u32) -> T) -> bool {
    if relist || rows.whole {
        let next: BTreeMap<u64, T> = rows.rows().into_iter().map(|(slot, key)| (key as u64, read(rows, slot))).collect();
        let changed = *held != next;
        *held = next;
        return changed;
    }
    if rows.quiet() {
        return false;
    }
    let mut changed = false;
    for &(_, key) in rows.deleted() {
        changed |= held.remove(&(key as u64)).is_some();
    }
    for (slot, key) in rows.touched() {
        let value = read(rows, slot);
        if held.get(&(key as u64)) != Some(&value) {
            held.insert(key as u64, value);
            changed = true;
        }
    }
    changed
}

pub struct AutonomySeries {
    out: SeriesOut,
    relation_columns: [usize; 3],
    score_columns: [usize; 3],
    holding: Holding,
    seen: u64,
    relations: BTreeMap<u64, Option<Relation>>,
    relations_known: bool,
    scores: BTreeMap<u64, Scores>,
    scores_refused: Option<String>,
    next_end: Option<i32>,
}

impl Default for AutonomySeries {
    fn default() -> Self {
        let subjects = |name| fold::column(TableId::Subjects, name);
        let autonomy = |name| fold::column(TableId::Autonomy, name);
        Self {
            out: SeriesOut::new(ABSENT),
            relation_columns: [subjects("start_hour"), subjects("end_hour"), subjects("cancel")],
            score_columns: [autonomy("score"), autonomy("lower_score"), autonomy("upper_score")],
            holding: Holding::default(),
            seen: u64::MAX,
            relations: BTreeMap::new(),
            relations_known: false,
            scores: BTreeMap::new(),
            scores_refused: Some(String::new()),
            next_end: None,
        }
    }
}

impl AutonomySeries {
    fn reading(&self, subject: u32) -> Option<Reading> {
        if let Some(_) = &self.scores_refused {
            return Some(Reading::Missing(Arc::from("Autonomy is not recorded at this hour".to_owned())));
        }
        let &[score, lower, upper] = self.scores.get(&u64::from(subject))?;
        let (Some(score), Some(lower), Some(upper)) = (score, lower, upper) else { return Some(Reading::Missing(Arc::from(NO_SCORE))) };
        Some(Reading::Value(progress_milli(score, lower, upper)))
    }

    fn place(&mut self, hour: i32) {
        let mut next: BTreeMap<u64, Reading> = BTreeMap::new();
        let mut next_end: Option<i32> = None;
        for (&key, relation) in &self.relations {
            let Some(relation) = relation else { continue };
            if !is_active_subject(relation.start, relation.end, relation.cancel, hour) {
                continue;
            }
            if relation.end > relation.start {
                next_end = Some(next_end.map_or(relation.end, |end| end.min(relation.end)));
            }
            let subject = key as u32;
            let Some(reading) = self.reading(subject) else { continue };
            for slot in self.holding.slots_of_id(subject).filter(|&slot| self.holding.held(slot)) {
                next.entry(u64::from(slot)).or_insert_with(|| reading.clone());
            }
        }
        let gone: Vec<u64> = self.out.keys().filter(|key| !next.contains_key(key)).collect();
        for key in gone {
            self.out.gone(key);
        }
        for (key, reading) in next {
            self.out.set(key, reading);
        }
        self.next_end = next_end;
    }
}

impl Stream for AutonomySeries {
    fn hour(&mut self, at: &Hour<'_>) {
        self.out.begin(at.hour);
        self.holding.update(&at.input(0), &at.input(1));
        let holders_changed = self.holding.version() != self.seen;
        self.seen = self.holding.version();

        let mut changed = false;
        let scores = at.input(3);
        if scores.complete() {
            let columns = self.score_columns;
            let read_scores = |rows: &In<'_>, slot: u32| columns.map(|column| rows.number(column, slot));
            changed |= mirror(&mut self.scores, &scores, self.scores_refused.is_some(), read_scores);
            changed |= self.scores_refused.take().is_some();
        } else {
            let why = scores.refusal();
            if self.scores_refused.as_deref() != Some(why.as_str()) {
                self.scores.clear();
                self.scores_refused = Some(why.to_string());
                changed = true;
            }
        }

        let relations = at.input(2);
        if !relations.complete() {
            self.relations.clear();
            self.relations_known = false;
            self.out.dark(Dark::Blind(Arc::from(relations.refused("Subjects are"))));
            return;
        }
        let columns = self.relation_columns;
        let read_relation = |rows: &In<'_>, slot: u32| {
            let start = i32::try_from(rows.number(columns[0], slot)?).ok()?;
            let end = i32::try_from(rows.number(columns[1], slot)?).ok()?;
            let cancel = u8::try_from(rows.number(columns[2], slot)?).ok()?;
            Some(Relation { start, end, cancel })
        };
        changed |= mirror(&mut self.relations, &relations, !self.relations_known, read_relation);
        self.relations_known = true;

        if let Some(why) = self.holding.refused() {
            self.out.dark(Dark::Blind(Arc::from(why)));
            return;
        }
        if self.relations.values().any(Option::is_none) {
            self.out.dark(Dark::Blind(Arc::from(UNREADABLE)));
            return;
        }
        let relit = self.out.lit();
        let ended = self.next_end.is_some_and(|end| at.hour >= end);
        if relit || changed || holders_changed || ended {
            self.place(at.hour);
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        let out = std::mem::replace(&mut self.out, SeriesOut::new(ABSENT));
        *self = Self { out, ..Self::default() };
        self.out.begin(hour);
        self.out.dark(Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.out.export(handover::SERIES, out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        handover::claimed(records, &[handover::SERIES])?;
        self.out.import(handover::SERIES, records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.out.changed(handover::SERIES, out)
    }
}

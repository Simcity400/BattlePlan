use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering as Counted};
use std::time::{Duration, Instant};

use bake::shapes::Hours;
use dataset::definitions::Definitions;
use dataset::stream::Kind;
use dataset::testing::{Campaign, Covering, Plan, plans};
use dataset::{Facts, Instance, Registration, State};
use proptest::strategy::{Strategy, ValueTree};
use proptest::test_runner::TestRunner;
use recorder_forms::RecordedForms;
use recorder_forms::back::{self, Route};
use recording::{Choices, Clock, Limits, ReadAt, Reader, RunId};
use recording_format::{CloseRules, Evidence, Join, RecordingFile, RunStart, StartReason};
use recording_writer::{Cadence, HourWriter, Settings};
use replay_data::scope::CaptureMode;
use timeline::Span;
use widget_core::TextValue;
use widget_core::model::Cell;

use super::OnReader;
use crate::live::{Answer, Ask, Generation, Live, Recorded, Recording, Refusal};

struct Old(Campaign);

impl Recorded for Old {
    fn recording(&self) -> &Recording {
        &self.0.recording
    }

    fn branch(&self) -> u64 {
        1
    }

    fn stretches(&self) -> &[(u32, i32, i32)] {
        &self.0.stretches
    }

    fn span(&self) -> Span {
        self.0.span
    }

    fn facts(&self) -> &Facts {
        &self.0.facts
    }

    fn scoped(&self, work: &mut dyn FnMut()) {
        work();
    }
}

struct Stepping {
    origin: Instant,
    step: Duration,
    calls: AtomicU32,
}

impl Clock for Stepping {
    fn now(&self) -> Instant {
        self.origin + self.step * self.calls.fetch_add(1, Counted::Relaxed)
    }
}

struct Dual {
    old: Arc<Old>,
    bytes: Arc<Vec<u8>>,
    tip: u64,
}

const DAILY_EPOCHS: CloseRules = {
    let daily = recording_format::CloseRule { ceiling: 24, ..recording_format::CloseRule::START };
    CloseRules { hourly: daily, daily, rare: daily }
};

fn settings() -> Settings {
    Settings { codec: recording_format::codec::CHOSEN, rules: DAILY_EPOCHS, cadence: Cadence::RECORDING, tables: recording_writer::recorded_tables(CaptureMode::Full, &[]) }
}

fn recorded_whole(plan: Plan) -> Plan {
    let mut plan = plan;
    for run in &mut plan.runs {
        for hour in &mut run.hours {
            hour.recorded = true;
        }
    }
    plan
}

fn dual(plan: &Plan, seed: u64, carried: bool) -> Dual {
    let covering = Covering::of(catalogue::datasets().flat_map(|registration| registration.inputs().iter().map(|input| input.table)), seed);
    let mut writer = HourWriter::create(Vec::new(), settings(), Box::new(RecordedForms::new(Arc::new(Definitions::default())))).expect("a recording in memory");
    let mut open: Option<(i32, u32)> = None;
    let mut runs = 0u32;
    let mut failed: Option<io::Error> = None;
    let campaign = plan.write_seen_covering(&covering, &mut |store, run, hour, recorded| {
        if failed.is_some() {
            return;
        }
        let mut step = || -> io::Result<()> {
            let continues = matches!(open, Some((last, at)) if at == run && last + 1 == hour);
            if (!recorded || !continues) && open.take().is_some() {
                writer.finish_run(&[])?;
            }
            if !recorded {
                return Ok(());
            }
            if !continues {
                let join = runs.checked_sub(1).map(|parent| Join { parent: RunId(parent), hour, evidence: Evidence::Only, carried });
                let reason = if join.is_some() { StartReason::Load } else { StartReason::Start };
                let committed = join.is_some().then(|| RecordingFile::open(Arc::new(writer.sink().clone()))).transpose().map_err(|why| io::Error::other(why.to_string()))?;
                writer.begin_run(RunId(runs), 1, RunStart { first: hour, reason, join, candidates: Vec::new(), branch: Some(1) }, committed.as_ref())?;
                runs += 1;
            }
            writer.hour(store, hour)?;
            open = Some((hour, run));
            Ok(())
        };
        if let Err(error) = step() {
            failed = Some(error);
        }
    });
    if let Some(error) = failed {
        panic!("the campaign was not written in the new format: {error}");
    }
    if open.is_some() {
        writer.finish_run(&[]).expect("the last run finishes");
    }
    Dual { old: Arc::new(Old(campaign)), bytes: Arc::new(writer.into_sink()), tip: u64::from(runs.saturating_sub(1)) }
}

impl Dual {
    fn reader(&self, clock: Option<Arc<dyn Clock>>) -> (Reader, recording::Line) {
        let file = Arc::clone(&self.bytes) as Arc<dyn ReadAt + Send + Sync>;
        let reader = match clock {
            Some(clock) => Reader::open_clocked(file, Limits::ASSIGNED, clock),
            None => Reader::open(file, Limits::ASSIGNED),
        }
        .expect("the reader opens the campaign");
        let line = reader.line(self.tip, &Choices::default()).expect("the line through the last run");
        (reader, line)
    }

    fn on_reader(&self, clock: Option<Arc<dyn Clock>>) -> (Arc<OnReader>, Live) {
        let (reader, line) = self.reader(clock);
        let on = Arc::new(OnReader::new(reader, line, self.old.0.facts.clone()));
        let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);
        (on, live)
    }

    fn old_live(&self) -> Live {
        Live::new(Arc::clone(&self.old) as Arc<dyn Recorded>, catalogue::dataset, catalogue::recorded_series)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Today {
    Folded,
    Walked,
    Baked,
    Named,
    Refused,
}

fn today(registration: Registration) -> Today {
    match (back::route(registration), registration) {
        (Route::Rows, Registration::Chain(_)) => Today::Folded,
        (Route::Rows, Registration::Stream(stream)) if stream.kind == Kind::Series => Today::Walked,
        (Route::Form(_), _) if registration.chain() && recorder_forms::named::naming_of(registration.name()).is_some() => Today::Named,
        (Route::Form(decl), _) if registration.chain() && back::names_resolve(decl, registration).is_ok() => Today::Baked,
        _ => Today::Refused,
    }
}

fn listed() -> Vec<(Registration, Instance, Today)> {
    catalogue::datasets().flat_map(|registration| bake::instances_of(registration.descriptor()).into_iter().map(move |instance| (registration, instance, today(registration)))).collect()
}

fn asks(live: &Live, listed: &[(Registration, Instance, Today)], hour: i32) -> Vec<Ask> {
    listed.iter().map(|(_, instance, _)| Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }).collect()
}

fn walked(old: &Campaign, registration: Registration, instance: &Instance, hour: i32) -> Option<Arc<State>> {
    let Registration::Stream(stream) = registration else { return None };
    dataset::live::walk(&old.recording, &old.stretches, &old.facts, stream, instance, hour, hour).ok().map(|walked| views::series::state(instance.descriptor, &walked.state))
}

fn baked(old: &Campaign, registration: Registration, instance: &Instance) -> BTreeMap<i32, State> {
    let mut out = BTreeMap::new();
    for &(run, first, last) in &old.stretches {
        if let Hours::Chain(states) = bake::shapes::fold(old, registration, instance, &[(run, first, last)], first..=last) {
            out.extend((first..=last).zip(states));
        }
    }
    out
}

fn same_refusal(old: &Refusal, new: &Refusal) -> bool {
    match (old, new) {
        (Refusal::Gap(a), Refusal::Gap(b)) => (a.first, a.last, &*a.reason) == (b.first, b.last, &*b.reason),
        (Refusal::Outside { .. }, Refusal::Outside { .. }) | (Refusal::Beyond { .. }, Refusal::Beyond { .. }) => old == new,
        _ => false,
    }
}

fn differs(old: &Result<Answer, Refusal>, new: &Result<Answer, Refusal>, standing: bool) -> Option<String> {
    match (old, new) {
        (Ok(old), Ok(new)) if *old.state != *new.state => Some("the state differs".to_owned()),
        (Ok(old), Ok(new)) if standing && old.standing != new.standing => Some(format!("the standing differs: {:?} against {:?}", old.standing, new.standing)),
        (Ok(_), Ok(_)) => None,
        (Err(old), Err(new)) if same_refusal(old, new) => None,
        (old, new) => Some(format!("today {:?}, through the reader {:?}", old.as_ref().err(), new.as_ref().err())),
    }
}

fn named_cell(cell: &Cell) -> bool {
    let named = |reason: &widget_core::Reason| reason.as_str().starts_with(recorder_forms::named::UNRESOLVED);
    match cell {
        Cell::Empty => true,
        Cell::Text(TextValue::NotRecorded(reason)) => named(reason),
        Cell::Value(widget_core::Value::NotRecorded(reason)) => named(reason),
        _ => false,
    }
}

fn named_differs(registration: Registration, old: &State, new: &State) -> Option<String> {
    let Route::Form(decl) = back::route(registration) else { return Some("not a form".to_owned()) };
    let naming = recorder_forms::named::naming_of(registration.name())?;
    if (old.table.columns(), &old.missing, &old.population) != (new.table.columns(), &new.missing, &new.population) {
        return Some("the columns, refusal or population differ".to_owned());
    }
    if old.table.rows().len() != new.table.rows().len() {
        return Some(format!("{} rows today, {} through the reader", old.table.rows().len(), new.table.rows().len()));
    }
    let refused = back::names_refused(decl, registration);
    for (old_row, new_row) in old.table.rows().iter().zip(new.table.rows()) {
        if old_row.key != new_row.key {
            return Some(format!("row {} today, {} through the reader", old_row.key.as_str(), new_row.key.as_str()));
        }
        let row_refused = naming.country.is_some_and(|country| matches!((country.row)(new_row.key.as_str()), recorder_forms::named::Row::Refused(_)));
        for ((column, was), now) in old.table.columns().iter().zip(&old_row.cells).zip(&new_row.cells) {
            let named = refused.iter().any(|key| *key == &*column.key) || (row_refused && naming.country_cell(&column.key));
            let missing_today = naming.country_cell(&column.key) && matches!(was, Cell::Text(TextValue::NotRecorded(_)));
            let same = if named { named_cell(now) } else { was == now || (missing_today && named_cell(now)) };
            if !same {
                return Some(format!("row {} column {}: today {was:?}, through the reader {now:?}", new_row.key.as_str(), column.key));
            }
        }
    }
    None
}

fn hours_both_ways(span: Span) -> Vec<i32> {
    (span.first()..=span.last()).rev().chain(span.first()..=span.last()).collect()
}

#[test]
fn every_listed_dataset_reads_through_the_reader_as_it_reads_today_at_every_hour_of_a_dual_written_campaign() {
    let listed = listed();
    let mut runner = TestRunner::deterministic();
    let strategy = plans().prop_map(recorded_whole);
    let mut diffs: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut compared: BTreeMap<Today, usize> = BTreeMap::new();
    let mut joined = 0usize;
    for case in 0..6u64 {
        let plan = strategy.new_tree(&mut runner).expect("a generated plan").current();
        let dual = dual(&plan, case, case % 2 == 0);
        let old = &dual.old.0;
        joined += usize::from(old.stretches.len() > 1);
        let old_live = dual.old_live();
        let (_, new_live) = dual.on_reader(None);
        let baked: Vec<Option<BTreeMap<i32, State>>> = listed.iter().map(|(registration, instance, how)| matches!(how, Today::Baked | Today::Named).then(|| baked(old, *registration, instance))).collect();
        let mut note = |name: String, hour: i32, what: String| {
            let held = diffs.entry(name).or_insert_with(|| (0, format!("case {case} hour {hour}: {what}")));
            held.0 += 1;
        };
        for hour in hours_both_ways(old.span) {
            let generation = Generation::new(1);
            let new = new_live.answer(&asks(&new_live, &listed, hour), &generation);
            let folded: Vec<usize> = (0..listed.len()).filter(|&at| listed[at].2 == Today::Folded).collect();
            let old_asks: Vec<Ask> = folded.iter().map(|&at| Ask { instance: listed[at].1.clone(), at: old_live.at(hour), sort: None, rows: None }).collect();
            let mut old_answers = old_live.answer(&old_asks, &generation).into_iter();
            for (at, ((registration, instance, how), new)) in listed.iter().zip(&new).enumerate() {
                let name = instance.to_string();
                *compared.entry(*how).or_default() += 1;
                let found = match how {
                    Today::Folded => {
                        let old = old_answers.next().expect("an answer for every folded ask");
                        differs(&old, new, true)
                    }
                    Today::Walked => match (walked(old, *registration, instance, hour), new) {
                        (_, Err(Refusal::Gap(_))) if old.stretches.iter().all(|&(_, first, last)| hour < first || last < hour) => None,
                        (Some(state), Ok(answer)) if *state == *answer.state => None,
                        (want, got) => Some(format!("walked today {:?}, through the reader {:?}", want.is_some(), got.as_ref().err())),
                    },
                    Today::Baked => match (baked[at].as_ref().and_then(|states| states.get(&hour)), new) {
                        (None, Err(Refusal::Gap(_))) => None,
                        (Some(state), Ok(answer)) if *state == *answer.state => None,
                        (Some(_), Ok(_)) => Some("the form read back differs from today's fold".to_owned()),
                        (want, got) => Some(format!("today held a state: {}, through the reader {:?}", want.is_some(), got.as_ref().err())),
                    },
                    Today::Named => match (baked[at].as_ref().and_then(|states| states.get(&hour)), new) {
                        (None, Err(Refusal::Gap(_))) => None,
                        (_, Err(Refusal::Refused { name, .. })) if *name == back::ACROSS_A_JOIN && old.stretches.len() > 1 => None,
                        (Some(state), Ok(answer)) => named_differs(*registration, state, &answer.state),
                        (want, got) => Some(format!("today held a state: {}, through the reader {:?}", want.is_some(), got.as_ref().err())),
                    },
                    Today::Refused => match new {
                        Err(Refusal::Refused { .. } | Refusal::Gap(_) | Refusal::Outside { .. } | Refusal::Beyond { .. }) => None,
                        Ok(_) => Some("a dataset this package does not put on the reader answered with a reading".to_owned()),
                        Err(other) => Some(format!("refused without a name: {other:?}")),
                    },
                };
                if let Some(what) = found {
                    note(name, hour, what);
                }
            }
        }
    }
    assert!(joined > 0, "no generated case held a load, so no join was compared");
    assert!([Today::Folded, Today::Baked, Today::Named].iter().all(|how| compared.get(how).copied().unwrap_or(0) > 0), "every shape was compared: {compared:?}");
    let report: Vec<String> = diffs.iter().map(|(name, (count, first))| format!("{name}: {count} hours differ; first {first}")).collect();
    assert!(report.is_empty(), "{} datasets read otherwise through the reader than today:\n{}", report.len(), report.join("\n"));
}

#[test]
fn a_dataset_asked_at_an_hour_never_visited_costs_one_batch_and_folds_no_hour_it_did_not_read() {
    let mut runner = TestRunner::deterministic();
    let strategy = plans().prop_map(recorded_whole).prop_filter("a stretch longer than two hours", |plan| plan.runs.iter().any(|run| run.hours.len() > 8));
    let plan = strategy.new_tree(&mut runner).expect("a generated plan").current();
    let dual = dual(&plan, 3, false);
    let old = &dual.old.0;
    let &(_, first, last) = old.stretches.iter().max_by_key(|&&(_, first, last)| last - first).expect("a stretch");
    let factories = dataset::factories::DATASET.descriptor.instance(dataset::factories::DATASET.descriptor.defaults());
    let (on, live) = dual.on_reader(None);
    let before = on.counts();
    let answers = live.answer(&[Ask { instance: factories.clone(), at: live.at(last), sort: None, rows: None }], &Generation::new(1));
    assert!(answers[0].is_ok(), "the last hour of the longest stretch reads: {:?}", answers[0].as_ref().err());
    let after = on.counts();
    assert_eq!(after.batches - before.batches, 1, "one batch answers the hour");
    assert_eq!(after.hours_read - before.hours_read, 2, "the batch reads the hour and the hour before it");
    assert_eq!(after.hours_fed - before.hours_fed, after.hours_read - before.hours_read, "no hour is folded that the batch did not read");
    let distance = last - first;
    assert!(distance > 2, "today's fold reaches back {distance} hours to the stretch's start; through the reader it reaches back none");
}

#[test]
fn a_late_answer_never_reaches_a_widget_as_a_reading() {
    let mut runner = TestRunner::deterministic();
    let plan = plans().prop_map(recorded_whole).new_tree(&mut runner).expect("a generated plan").current();
    let dual = dual(&plan, 5, false);
    let listed: Vec<(Registration, Instance, Today)> = listed().into_iter().filter(|(_, _, how)| matches!(how, Today::Folded | Today::Baked | Today::Named)).collect();
    let (_, calm) = dual.on_reader(None);
    let clock = Arc::new(Stepping { origin: recording::Wall.now(), step: Duration::from_millis(1), calls: AtomicU32::new(0) });
    let deadline = clock.origin;
    let (_, hurried) = dual.on_reader(Some(Arc::clone(&clock) as Arc<dyn Clock>));
    let mut late = 0usize;
    for hour in hours_both_ways(dual.old.0.span) {
        let generation = Generation::new(1);
        let want = calm.answer(&asks(&calm, &listed, hour), &generation);
        let got = hurried.answer_by(&asks(&hurried, &listed, hour), &generation, Some(deadline));
        for (((_, instance, _), want), got) in listed.iter().zip(&want).zip(&got) {
            match got {
                Err(Refusal::Late) => late += 1,
                Ok(answer) => assert!(want.as_ref().is_ok_and(|want| *want.state == *answer.state), "{instance} at hour {hour}: an answer published past its deadline is exactly the unhurried one"),
                Err(refusal) => assert_eq!(Some(refusal), want.as_ref().err(), "{instance} at hour {hour}: a refusal other than Late is the unhurried one"),
            }
        }
    }
    assert!(late > 0, "the deadline passed before a decode at least once, so Late was exercised");
}

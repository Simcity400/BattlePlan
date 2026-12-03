use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering as Counted};
use std::time::{Duration, Instant};

use bake::shapes::{HistoryState, Hours, LogState, OpenRun};
use dataset::definitions::Definitions;
use dataset::level::{bucket_of, bucket_start};
use dataset::stream::Kind;
use dataset::stream_replay::HistoryReplay;
use dataset::testing::{Campaign, Covering, HourPlan, Plan, RunPlan, plans};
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
use views::{Base, Gain, LogAsk, Scope};

use super::OnReader;
use crate::live::{Answer, Ask, Generation, Live, Recorded, Recording, Refusal, WindowAnswer, WindowAsk};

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

fn summarised() -> Vec<(usize, Vec<u16>)> {
    use replay_columnar::summary::{Shape, Source};
    replay_recording::summaries::registry()
        .expect("the summary registry")
        .into_iter()
        .filter_map(|(table, shape)| match shape {
            Shape::Values(columns) => {
                let fields: Vec<u16> = columns
                    .iter()
                    .filter_map(|column| match column.source {
                        Source::Cell(at) => u16::try_from(at).ok(),
                        Source::Computed { .. } => None,
                    })
                    .collect();
                (!fields.is_empty()).then_some((table, fields))
            }
            Shape::Lifetimes | Shape::Log(_) => None,
        })
        .collect()
}

fn settings() -> Settings {
    Settings { codec: recording_format::codec::CHOSEN, rules: DAILY_EPOCHS, cadence: Cadence::RECORDING, tables: recording_writer::recorded_tables(CaptureMode::Full, &summarised()) }
}

fn everything(seed: u64) -> Covering {
    Covering::of(catalogue::datasets().flat_map(|registration| registration.inputs().iter().map(|input| input.table)), seed)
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
    dual_covering(plan, &everything(seed), carried)
}

fn dual_covering(plan: &Plan, covering: &Covering, carried: bool) -> Dual {
    dual_with(plan, covering, carried, Box::new(RecordedForms::new(Arc::new(Definitions::default()))))
}

fn dual_with(plan: &Plan, covering: &Covering, carried: bool, forms: Box<dyn recording_writer::Forms>) -> Dual {
    let mut writer = HourWriter::create(Vec::new(), settings(), forms).expect("a recording in memory");
    let mut open: Option<(i32, u32)> = None;
    let mut runs = 0u32;
    let mut failed: Option<io::Error> = None;
    let campaign = plan.write_seen_covering(covering, &mut |store, run, hour, recorded| {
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
    Refused,
}

fn today(registration: Registration) -> Today {
    match (back::route(registration), registration) {
        (Route::Rows, Registration::Chain(_)) => Today::Folded,
        (Route::Rows, Registration::Stream(stream)) if stream.kind == Kind::Series => Today::Walked,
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

fn hours_both_ways(span: Span) -> Vec<i32> {
    (span.first()..=span.last()).rev().chain(span.first()..=span.last()).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WindowToday {
    Charted,
    Paged,
    Spanned,
    Refused,
}

const PAGE: u32 = 5;

fn chart_scopes() -> [Scope; 2] {
    [Scope { trailing: None, px: 64, zoom: None, log: None }, Scope { trailing: Some(24), px: 16, zoom: None, log: None }]
}

fn page_scope() -> Scope {
    Scope { trailing: None, px: 64, zoom: None, log: Some(LogAsk { offset: 0, limit: PAGE, filter: None }) }
}

fn logged(registration: Registration) -> bool {
    registration.streams().filter(|_| !registration.chain()) == Some(Kind::Log)
}

fn window_today(registration: Registration, instance: &Instance) -> WindowToday {
    let scope = if logged(registration) { page_scope() } else { chart_scopes()[0].clone() };
    match crate::reader_windows::windowed(catalogue::dataset, catalogue::recorded_series, instance, &scope) {
        Ok(crate::reader_windows::Windowed::Chart(..)) => WindowToday::Charted,
        Ok(crate::reader_windows::Windowed::Log(decl, held)) if back::names_resolve(decl, held).is_ok() => WindowToday::Paged,
        Ok(crate::reader_windows::Windowed::Spans(_)) => WindowToday::Spanned,
        Ok(crate::reader_windows::Windowed::Log(..)) | Err(_) => WindowToday::Refused,
    }
}

fn ask_window(live: &Live, instance: &Instance, scope: &Scope, hour: i32) -> Result<WindowAnswer, Refusal> {
    live.windows(&[WindowAsk { instance: instance.clone(), at: live.at(hour), scope: scope.clone() }], &Generation::new(1)).remove(0)
}

fn same_chart(old: &WindowAnswer, new: &WindowAnswer) -> Option<String> {
    if (old.first, old.last, old.shift) != (new.first, new.last, new.shift) {
        return Some(format!("the window's hours differ: {:?} against {:?}", (old.first, old.last, old.shift), (new.first, new.last, new.shift)));
    }
    if old.coverage != new.coverage {
        return Some(format!("the coverage differs: {:?} against {:?}", old.coverage, new.coverage));
    }
    let (Base::Series(today), Base::Series(read)) = (&old.slice.window.base, &new.slice.window.base) else {
        return Some("a window is not a series".to_owned());
    };
    if (today.shift, today.first) != (read.shift, read.first) || today.entered != read.entered {
        return Some("the window enters its open bucket otherwise".to_owned());
    }
    if !today.closed.iter().map(|held| &**held).eq(read.closed.iter().map(|held| &**held)) {
        return Some("the closed buckets differ".to_owned());
    }
    let gains = |answer: &WindowAnswer| answer.slice.window.gains(None, answer.slice.through, <[(i32, Gain)]>::to_vec);
    (gains(old) != gains(new)).then(|| "the open bucket's hours differ".to_owned())
}

fn same_page(answer: &WindowAnswer, want: &LogState) -> Option<String> {
    let Base::Log(page) = &answer.slice.window.base else { return Some("a log window is not a page".to_owned()) };
    if page.total != want.occurrences.len() as u64 {
        return Some(format!("the page counts {} occurrences where today holds {}", page.total, want.occurrences.len()));
    }
    let wanted: Vec<(u64, &dataset::log::Occurrence)> = want.occurrences.iter().enumerate().rev().take(PAGE as usize).map(|(at, occurrence)| (at as u64, occurrence)).collect();
    let got: Vec<(u64, &dataset::log::Occurrence)> = page.rows.iter().map(|row| (row.position, &row.occurrence)).collect();
    if got != wanted {
        return Some("the page's occurrences differ".to_owned());
    }
    (page.light != want.light).then(|| format!("the page's light {:?} where today's is {:?}", page.light, want.light))
}

fn same_history(answer: &WindowAnswer, want: &HistoryState) -> Option<String> {
    let mut replay = HistoryReplay::default();
    answer.slice.window.gains(None, answer.slice.through, |gains| {
        for (_, gain) in gains {
            if let Gain::History { hour, records } = gain {
                replay.hour(*hour, records);
            }
        }
    });
    let shown = replay.shown(i32::MIN);
    let mut open: Vec<OpenRun> = shown.open.iter().map(|run| OpenRun { key: run.key, lane: run.lane, id: run.id, start: run.start, held_before: run.held_before }).collect();
    open.sort_unstable();
    (open != want.open || shown.dark != want.dark).then(|| format!("open {open:?} dark {:?} where today holds open {:?} dark {:?}", shown.dark, want.open, want.dark))
}

fn windows_differ(dual: &Dual, old_live: &Live, new_live: &Live, listed: &[(Registration, Instance, Today)], compared: &mut BTreeMap<WindowToday, usize>) -> Vec<(String, i32, String)> {
    let old = &dual.old.0;
    let mut out = Vec::new();
    let Some(&first_stretch) = old.stretches.first() else { return out };
    let (run, first, last) = first_stretch;
    for &(registration, ref instance, _) in listed {
        let name = format!("{instance} window");
        let kind = window_today(registration, instance);
        *compared.entry(kind).or_default() += 1;
        match kind {
            WindowToday::Charted => {
                for scope in chart_scopes() {
                    for hour in hours_both_ways(old.span) {
                        let found = match (ask_window(old_live, instance, &scope, hour), ask_window(new_live, instance, &scope, hour)) {
                            (Ok(today), Ok(read)) => same_chart(&today, &read),
                            (Err(today), Err(read)) if today == read || matches!((&today, &read), (Refusal::Gap(_), Refusal::Gap(_))) => None,
                            (today, read) => Some(format!("today {:?}, through the reader {:?}", today.err(), read.err())),
                        };
                        if let Some(what) = found {
                            out.push((name.clone(), hour, what));
                        }
                    }
                }
            }
            WindowToday::Paged => {
                let Hours::Log(states, _) = bake::shapes::fold(old, registration, instance, &[first_stretch], first..=last) else { continue };
                for (hour, (_, _, state)) in (first..=last).zip(&states) {
                    let found = match ask_window(new_live, instance, &page_scope(), hour) {
                        Ok(answer) => same_page(&answer, state),
                        Err(refusal) => Some(format!("refused {refusal:?}")),
                    };
                    if let Some(what) = found {
                        out.push((name.clone(), hour, format!("session {run}: {what}")));
                    }
                }
            }
            WindowToday::Spanned => {
                let Hours::History(states) = bake::shapes::fold(old, registration, instance, &[first_stretch], first..=last) else { continue };
                for (hour, state) in (first..=last).zip(&states) {
                    let found = match ask_window(new_live, instance, &chart_scopes()[0], hour) {
                        Ok(answer) => same_history(&answer, state),
                        Err(refusal) => Some(format!("refused {refusal:?}")),
                    };
                    if let Some(what) = found {
                        out.push((name.clone(), hour, format!("session {run}: {what}")));
                    }
                }
            }
            WindowToday::Refused => {
                let scope = if logged(registration) { page_scope() } else { chart_scopes()[0].clone() };
                match ask_window(new_live, instance, &scope, first) {
                    Err(Refusal::Refused { .. } | Refusal::Gap(_) | Refusal::Outside { .. } | Refusal::Beyond { .. }) => {}
                    Ok(_) => out.push((name.clone(), first, "a window this package does not put on the reader answered with a reading".to_owned())),
                    Err(other) => out.push((name.clone(), first, format!("refused without a name: {other:?}"))),
                }
            }
        }
    }
    out
}

#[test]
fn every_listed_dataset_reads_through_the_reader_as_it_reads_today_at_every_hour_of_a_dual_written_campaign() {
    let listed = listed();
    let mut runner = TestRunner::deterministic();
    let strategy = plans().prop_map(recorded_whole);
    let mut diffs: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut compared: BTreeMap<Today, usize> = BTreeMap::new();
    let mut windows_compared: BTreeMap<WindowToday, usize> = BTreeMap::new();
    let mut joined = 0usize;
    for case in 0..6u64 {
        let plan = strategy.new_tree(&mut runner).expect("a generated plan").current();
        let dual = dual(&plan, case, case % 2 == 0);
        let old = &dual.old.0;
        joined += usize::from(old.stretches.len() > 1);
        let old_live = dual.old_live();
        let (_, new_live) = dual.on_reader(None);
        let baked: Vec<Option<BTreeMap<i32, State>>> = listed.iter().map(|(registration, instance, how)| (*how == Today::Baked).then(|| baked(old, *registration, instance))).collect();
        let mut note = |name: String, hour: i32, what: String| {
            let held = diffs.entry(name).or_insert_with(|| (0, format!("case {case} hour {hour}: {what}")));
            held.0 += 1;
        };
        for (name, hour, what) in windows_differ(&dual, &old_live, &new_live, &listed, &mut windows_compared) {
            note(name, hour, what);
        }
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
    assert!(compared.get(&Today::Folded).copied().unwrap_or(0) > 0 && compared.get(&Today::Baked).copied().unwrap_or(0) > 0, "every shape was compared: {compared:?}");
    assert!(
        [WindowToday::Charted, WindowToday::Paged, WindowToday::Spanned, WindowToday::Refused].iter().all(|kind| windows_compared.get(kind).copied().unwrap_or(0) > 0),
        "every kind of window was compared: {windows_compared:?}"
    );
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
    let listed: Vec<(Registration, Instance, Today)> = listed().into_iter().filter(|(_, _, how)| matches!(how, Today::Folded | Today::Baked)).collect();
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

#[test]
fn a_year_wide_chart_window_walks_no_hour_beyond_its_open_bucket() {
    const HOURS: usize = 8_784;
    let air = &native_world::air_force::AIR_FORCE;
    let instance = air.instance(air.defaults());
    let registration = catalogue::dataset(air.name).expect("the air force series is registered");
    let covering = Covering::of(registration.inputs().iter().map(|input| input.table), 11);
    let plan = Plan::new(vec![RunPlan::new((0..HOURS).map(|_| HourPlan::recorded(Vec::new())).collect())]);
    let dual = dual_with(&plan, &covering, false, Box::new(recording_writer::NoForms));
    let span = dual.old.0.span;
    let scope = Scope { trailing: None, px: 256, zoom: None, log: None };
    let hour = span.last();
    let (first, shift) = crate::store::window_at(span, &scope, hour);
    let window = i64::from(hour) - i64::from(first) + 1;
    assert!(window >= 8_760, "the window spans a year of hours: {window}");
    let (on, live) = dual.on_reader(None);
    let before = on.counts();
    let read = ask_window(&live, &instance, &scope, hour).expect("a year-wide window reads through the reader");
    let after = on.counts();
    let edge = i32::try_from(bucket_start(bucket_of(hour, shift), shift)).expect("an hour").max(span.first());
    let open = u64::try_from(i64::from(hour) - i64::from(edge) + 1 + i64::from(edge > span.first())).expect("a count");
    let fed = after.hours_fed - before.hours_fed;
    assert_eq!(fed, open, "the stream is fed the open bucket's hours and the hour before it, and no hour of a closed bucket");
    assert!(fed * 64 <= u64::try_from(window).expect("a count"), "today's bake folds every one of the window's {window} hours; through the reader the window folds {fed}");
    let today = ask_window(&dual.old_live(), &instance, &scope, hour).expect("today's window of the same campaign");
    assert_eq!(same_chart(&today, &read), None, "the year-wide window through the reader is today's");
}
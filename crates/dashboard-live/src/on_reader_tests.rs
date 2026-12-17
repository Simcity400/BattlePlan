use std::cell::Cell as Seen;
use std::collections::BTreeMap;
use std::io;
use std::path::Path;
use std::sync::{Arc, LazyLock};
use std::sync::atomic::{AtomicU32, Ordering as Counted};
use std::time::{Duration, Instant};

use dataset_fixtures::shapes::{HistoryState, Hours, LogState, OpenRun, Want};
use dataset::level::{bucket_of, bucket_start};
use dataset::stream::Kind;
use dataset::stream_replay::HistoryReplay;
use dataset::testing::{Campaign, Covering, HourPlan, Plan, RunPlan, plans};
use dataset::{Dataset, Facts, Instance, Registration, State};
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
use widget_core::TextValue;
use widget_core::model::Cell;

use super::OnReader;
use crate::core::{Content, Found, Request};
use crate::live::{Answer, Ask, Gap, Generation, Live, Refusal, WindowAnswer, WindowAsk};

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
    old: Arc<Campaign>,
    bytes: Arc<Vec<u8>>,
    tip: u64,
    records: Arc<recording_facts::commands::Records>,
}

fn commanded(plan: &Plan, campaign: &mut Campaign) -> Arc<recording_facts::commands::Records> {
    let packets = plan.packets();
    let records = Arc::new(recording_facts::commands::Records { sessions: packets.sessions, branches: Vec::new(), controls: Arc::from(packets.controls) });
    let (Some(&(_, first, _)), Some(&(_, _, last))) = (campaign.stretches.first(), campaign.stretches.last()) else { return records };
    let pieces = [recording_facts::commands::LinePiece { segment: dataset::testing::COMMANDS_BRANCH, first_hour: first, last_hour: last, declared: first, shares_first: false }];
    let index = recording_facts::commands::index(&records, &pieces, dataset::testing::COMMANDS_BRANCH, &recording_facts::commands::Scanned::default()).expect("the generated packets index");
    campaign.facts.commands = Arc::new(dataset_fixtures::commands::from_index(&campaign.recording, &campaign.stretches, &index));
    records
}

const DAILY_EPOCHS: CloseRules = {
    let daily = recording_format::CloseRule { ceiling: 24, ..recording_format::CloseRule::START };
    CloseRules { hourly: daily, daily, rare: daily }
};

fn settings() -> Settings {
    Settings { codec: recording_format::Codec::Packed, rules: DAILY_EPOCHS, cadence: Cadence::RECORDING, tables: recording_writer::recorded_tables(CaptureMode::Full) }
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

fn localised_but_one(plan: &Plan, seed: u64, carried: bool) -> Dual {
    let mut names = dataset::Names::default();
    names.insert("zz_only_entry", "Only Entry");
    let names = Arc::new(names);
    let forms = RecordedForms::new(Facts { names: Arc::clone(&names), groups: Arc::new(plan.groups()), ..Facts::default() });
    let mut dual = dual_with(plan, &everything(seed), carried, Box::new(forms), false);
    Arc::get_mut(&mut dual.old).expect("the campaign has one owner before it is read").facts.names = names;
    dual
}

fn dual_covering(plan: &Plan, covering: &Covering, carried: bool) -> Dual {
    dual_with(plan, covering, carried, Box::new(RecordedForms::new(Facts { groups: Arc::new(plan.groups()), ..Facts::default() })), false)
}

fn dual_with(plan: &Plan, covering: &Covering, carried: bool, forms: Box<dyn recording_writer::Forms>, still_written: bool) -> Dual {
    dual_holding(plan, covering, carried, forms, still_written, None)
}

fn dual_holding(plan: &Plan, covering: &Covering, carried: bool, forms: Box<dyn recording_writer::Forms>, still_written: bool, facts: Option<&[u8]>) -> Dual {
    let mut writer = HourWriter::create(Vec::new(), settings(), forms).expect("a recording in memory");
    if let Some(pack) = facts {
        writer.file().fact(recording_facts::SESSION_FACTS, recording_facts::SESSION_FACTS_FORMAT, pack).expect("the facts are written");
    }
    let mut open: Option<(i32, u32)> = None;
    let mut runs = 0u32;
    let mut failed: Option<io::Error> = None;
    let planned_through = plan.runs.iter().enumerate().fold(plan.first_hour(), |hour, (at, run)| hour + if at > 0 { i32::from(run.after) } else { 0 } + i32::try_from(run.hours.len()).unwrap_or(0)) - 1;
    let mut campaign = plan.write_seen_covering(covering, &mut |store, run, hour, recorded| {
        if failed.is_some() {
            return;
        }
        let mut step = || -> io::Result<()> {
            if still_written && hour > planned_through {
                return Ok(());
            }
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
                let loaded = join.is_some().then_some(hour);
                let committed = join.is_some().then(|| RecordingFile::open(Arc::new(writer.sink().clone()))).transpose().map_err(|why| io::Error::other(why.to_string()))?;
                writer.begin_run(RunId(runs), 1, RunStart { first: hour, reason, join, candidates: Vec::new(), branch: Some(1), loaded }, committed.as_ref())?;
                runs += 1;
            }
            writer.hour(store, hour)?;
            if still_written && hour == planned_through {
                writer.commit(Some(store), &[])?;
            }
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
    if open.is_some() && !still_written {
        writer.finish_run(&[]).expect("the last run finishes");
    }
    let records = commanded(plan, &mut campaign);
    Dual { old: Arc::new(campaign), bytes: Arc::new(writer.into_sink()), tip: u64::from(runs.saturating_sub(1)), records }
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
        let commands = recording_facts::commands::on_line(&reader, &line, Arc::clone(&self.records), Arc::new(recording_facts::commands::Scanned::default()));
        let tenures = Arc::new(recording_facts::tenures(&reader, &line));
        let on = Arc::new(OnReader::new(reader, line, Facts { commands: Arc::new(commands), tenures, ..self.old.facts.clone() }));
        let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);
        (on, live)
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Today {
    Folded,
    Walked,
    Charted,
    Hourly,
    Named,
    Refused,
}

fn today(registration: Registration) -> Today {
    match (back::route(registration), registration) {
        (Route::Rows, Registration::Chain(_)) => Today::Folded,
        (Route::Rows, Registration::Stream(stream)) if stream.kind == Kind::Series => Today::Walked,
        (Route::Form(_), Registration::Stream(stream)) if stream.kind == Kind::Series => Today::Charted,
        (Route::Form(_), _) if registration.chain() && recorder_forms::named::naming_of(registration.name()).is_some() => Today::Named,
        (Route::Form(decl), _) if registration.chain() && back::names_resolve(decl, registration).is_ok() => Today::Hourly,
        (Route::Walked, _) => Today::Hourly,
        _ => Today::Refused,
    }
}

fn listed() -> Vec<(Registration, Instance, Today)> {
    catalogue::datasets().flat_map(|registration| recorder_forms::instances(registration.descriptor()).into_iter().map(move |instance| (registration, instance, today(registration)))).collect()
}

fn asks(live: &Live, listed: &[(Registration, Instance, Today)], hour: i32) -> Vec<Ask> {
    listed.iter().map(|(_, instance, _)| Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }).collect()
}

fn charted_at(charts: &dataset_fixtures::Charts, instance: &Instance, hour: i32) -> Arc<State> {
    let read = charts.read(hour, hour, 0);
    let mut held = read.entered.clone();
    for gain in &read.gains {
        if let dataset::chart_read::Gain::Hour { hour: at, changes } = gain
            && *at <= hour
        {
            for (line, now) in changes {
                match now {
                    dataset::level::Held::Absent => held.remove(line),
                    now => held.insert(*line, now.clone()),
                };
            }
        }
    }
    views::series::state(instance.descriptor, &held)
}

fn union(prior: &dataset_fixtures::shapes::Rows, local: &dataset_fixtures::shapes::Rows) -> dataset_fixtures::shapes::Rows {
    let mut rows: BTreeMap<String, Vec<dataset_fixtures::shapes::V>> = prior.rows.iter().cloned().collect();
    rows.extend(local.rows.iter().cloned());
    dataset_fixtures::shapes::Rows { attrs: local.attrs.clone(), rows: rows.into_iter().collect() }
}

fn batch_hourly_states(old: &Campaign, listed: &[(Registration, Instance, Today)], carried_join: bool) -> Vec<Option<BTreeMap<i32, State>>> {
    let mut outs: Vec<Option<BTreeMap<i32, State>>> = listed.iter().map(|(_, _, how)| matches!(how, Today::Hourly | Today::Named).then(BTreeMap::new)).collect();
    let mut priors: Vec<Option<dataset_fixtures::shapes::Rows>> = vec![None; listed.len()];
    let meta: Vec<(bool, bool)> = listed
        .iter()
        .map(|(registration, _, _)| {
            let decl = match back::route(*registration) {
                Route::Form(decl) => Some(decl),
                Route::Rows | Route::Walked | Route::Unwritten(_) => None,
            };
            (carried_join && decl.is_some_and(|decl| recorder_forms::carried(decl, *registration)), decl.is_some_and(|decl| decl.carry == recording_format::Carry::Union))
        })
        .collect();
    for (at, &(_, first, last)) in old.stretches.iter().enumerate() {
        for seeded in [false, true] {
            let picked: Vec<usize> = listed
                .iter()
                .enumerate()
                .filter(|&(idx, (_, _, how))| matches!(how, Today::Hourly | Today::Named) && meta[idx].0 == seeded)
                .map(|(idx, _)| idx)
                .collect();
            if picked.is_empty() {
                continue;
            }
            let (from, earlier) = if seeded { (old.stretches[0].1, &old.stretches[..=at]) } else { (first, &old.stretches[at..=at]) };
            let joins: Vec<i32> = earlier.iter().skip(1).map(|&(_, first, _)| first).collect();
            let wants: Vec<Want<'_>> = picked
                .iter()
                .map(|&idx| Want { registration: listed[idx].0, instance: &listed[idx].1, series: false, joins: seeded.then_some(joins.as_slice()) })
                .collect();
            let offset = usize::try_from(first - from).expect("a stretch starts at or after the line");
            for (idx, folded) in picked.into_iter().zip(dataset_fixtures::shapes::folds(old, &wants, earlier, from..=last)) {
                let Hours::Chain(states) = folded else { continue };
                let own = &states[offset..];
                let out = outs[idx].as_mut().expect("hourly map");
                let unites = meta[idx].1;
                match priors[idx].as_ref().filter(|_| unites) {
                    Some(earlier_rows) => out.extend((first..=last).zip(own).map(|(hour, state)| (hour, dataset_fixtures::shapes::state_of(&union(earlier_rows, &dataset_fixtures::shapes::table_of(state)))))),
                    None => out.extend((first..=last).zip(own.iter().cloned())),
                }
                if let Some(state) = own.last().filter(|_| unites) {
                    let local = dataset_fixtures::shapes::table_of(state);
                    priors[idx] = Some(match &priors[idx] {
                        Some(earlier_rows) => union(earlier_rows, &local),
                        None => local,
                    });
                }
            }
        }
    }
    outs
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
    let named = |reason: &widget_core::Reason| recorder_forms::named::unresolved(reason.as_str());
    match cell {
        Cell::Empty => true,
        Cell::Text(TextValue::NotRecorded(reason)) => named(reason),
        Cell::Value(widget_core::Value::NotRecorded(reason)) => named(reason),
        _ => false,
    }
}

fn named_differs(registration: Registration, old: &State, new: &State, resolved: &mut usize) -> Option<String> {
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
        let row = naming.country.map(|country| (country.row)(new_row.key.as_str()));
        let row_refused = matches!(row, Some(recorder_forms::named::Row::Refused));
        let row_resolved = matches!(row, Some(recorder_forms::named::Row::Resolved));
        for ((column, was), now) in old.table.columns().iter().zip(&old_row.cells).zip(&new_row.cells) {
            let named = refused.iter().any(|key| *key == &*column.key) || (row_refused && naming.country_cell(&column.key));
            let missing_today = naming.country_cell(&column.key) && matches!(was, Cell::Text(TextValue::NotRecorded(_)));
            let same = if named { named_cell(now) } else { was == now || (missing_today && named_cell(now)) };
            *resolved += usize::from(!named && was == now && (naming.resolves(&column.key) || (row_resolved && naming.country_cell(&column.key))));
            if !same {
                return Some(format!("row {} column {}: today {was:?}, through the reader {now:?}", new_row.key.as_str(), column.key));
            }
        }
    }
    None
}

fn handed(found: Option<&Found>) -> String {
    match found {
        Some(Found::Gap(gap)) => format!("the gap {}..={}", gap.first, gap.last),
        Some(Found::Reading { content, .. }) => format!("a reading missing {:?}", content.missing()),
        Some(Found::Failed(why)) => format!("a failure: {why}"),
        Some(Found::NotOverTime(why)) => format!("not held over time: {why}"),
        Some(Found::NotShown(why)) => format!("not shown: {why}"),
        Some(Found::NotUpToDate(why)) => format!("not up to date: {why}"),
        Some(Found::Outside) => "outside the recording".to_owned(),
        Some(Found::Nothing) => "nothing".to_owned(),
        None => "no answer".to_owned(),
    }
}

fn valued_cell(column: &str, cell: &Cell) -> bool {
    match cell {
        Cell::Value(value) => !matches!(value, widget_core::Value::NotRecorded(_)),
        Cell::Int(_) => true,
        Cell::Text(TextValue::Known(_) | TextValue::Partial { .. }) => column != dataset::NAME.key && column != dataset::TAG.key,
        _ => false,
    }
}

fn fill(filled: &mut BTreeMap<String, [usize; 3]>, name: &str, state: Option<&State>) {
    let held = filled.entry(name.to_owned()).or_default();
    held[0] += 1;
    let Some(state) = state else { return };
    let table = &state.table;
    held[1] += usize::from(!table.rows().is_empty());
    held[2] += usize::from(table.rows().iter().any(|row| table.columns().iter().zip(&row.cells).any(|(column, cell)| valued_cell(&column.key, cell))));
}

fn hours_both_ways(span: Span) -> Vec<i32> {
    (span.first()..=span.last()).rev().chain(span.first()..=span.last()).collect()
}

struct Open {
    dataset: &'static str,
    reason: &'static str,
    removed_by: &'static str,
}

const OPEN: [Open; 0] = [];

const HOLDERS_RETURNED: &str = "wars.faction-pools";

const FEED: &str = "politics.feed";

const HOLDERS_UNKNOWN: &str = dataset::fold::COUNTRIES_ARE;

fn holders_recorded(on: &OnReader, hour: i32) -> bool {
    let mut batch = on.reader().batch(&Generation::new(1));
    let slot = batch.alive(&on.at(hour), recording::TableId::from(replay_data::rows::TableId::TagHolders), recording::Keys::All);
    let mut answers = batch.run(None);
    answers.take(slot).is_ok_and(|alive| matches!(alive.standing, recording::Standing::Complete | recording::Standing::Truncated { .. }))
}

fn holders_unknown(cell: &widget_core::model::Cell) -> bool {
    matches!(cell, widget_core::model::Cell::Text(widget_core::TextValue::NotRecorded(reason)) if reason.as_str().starts_with(HOLDERS_UNKNOWN))
}

fn named_where_today_did_not(old: &Answer, new: &Answer) -> bool {
    let (old_table, new_table) = (&old.state.table, &new.state.table);
    if old.standing != new.standing || old.state.missing != new.state.missing || old.state.population != new.state.population || old_table.columns() != new_table.columns() || old_table.rows().len() != new_table.rows().len() {
        return false;
    }
    let column = |key: &str| old_table.columns().iter().position(|column| *column.key == *key);
    let (Some(name), Some(tag)) = (column(dataset::NAME.key), column(dataset::TAG.key)) else { return false };
    let paint = column(dataset::PAINT.key);
    let mut named = 0usize;
    for (old_row, new_row) in old_table.rows().iter().zip(new_table.rows()) {
        if old_row.key != new_row.key {
            return false;
        }
        if old_row.cells == new_row.cells {
            continue;
        }
        let stale_today = holders_unknown(&old_row.cells[name]) && holders_unknown(&old_row.cells[tag]) && paint.is_none_or(|paint| old_row.cells[paint] == widget_core::model::Cell::Empty);
        let named_by_reader = !holders_unknown(&new_row.cells[name]) && !holders_unknown(&new_row.cells[tag]);
        let only_who = old_row.cells.iter().zip(&new_row.cells).enumerate().all(|(at, (old_cell, new_cell))| old_cell == new_cell || at == name || at == tag || Some(at) == paint);
        if !(stale_today && named_by_reader && only_who) {
            return false;
        }
        named += 1;
    }
    named > 0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum WindowToday {
    Charted,
    Hourly,
    Paged,
    Spanned,
    Refused,
}

const PAGE: u32 = 5;

const NEVER_GENERATED: [&str; 0] = [];

struct Unfilled {
    dataset: &'static str,
    reason: &'static str,
}

const CONTENT_ONLY: &str = "a list read only from the recording's content definitions, which the generated campaign does not record";
const EXECUTABLE_ONLY: &str = "a table read only from the recording's executable stat table, which the generated campaign does not record";
const NEVER_LIT: &str = "a series the generated campaign leaves dark at every hour, so it is never charted either (NEVER_CHARTED)";

const NEVER_FILLED: [Unfilled; 10] = [
    Unfilled { dataset: "politics.idea-categories", reason: CONTENT_ONLY },
    Unfilled { dataset: "production.building-types", reason: CONTENT_ONLY },
    Unfilled { dataset: "intelligence.agency-upgrade-definitions", reason: CONTENT_ONLY },
    Unfilled { dataset: "research.folders", reason: CONTENT_ONLY },
    Unfilled { dataset: "research.doctrine-folders", reason: CONTENT_ONLY },
    Unfilled { dataset: "land.leader-trait-values", reason: CONTENT_ONLY },
    Unfilled { dataset: "land.leader-skill-values", reason: CONTENT_ONLY },
    Unfilled { dataset: "production.stat-panels", reason: EXECUTABLE_ONLY },
    Unfilled { dataset: "production.spending-months?scope=air", reason: NEVER_LIT },
    Unfilled { dataset: "production.spending-months?scope=land", reason: NEVER_LIT },
];

const NEVER_CHARTED: [&str; 16] = [
    "air.force-parts?measure=manpower&ownership=effective",
    "naval.supremacy",
    "production.produced?count=ic&measure=day&refits=with",
    "production.produced?count=ic&measure=day&refits=without",
    "production.produced?count=ic&measure=month&refits=with",
    "production.produced?count=ic&measure=month&refits=without",
    "production.produced?count=ic&measure=week&refits=with",
    "production.produced?count=ic&measure=week&refits=without",
    "production.produced?count=units&measure=day&refits=with",
    "production.produced?count=units&measure=day&refits=without",
    "production.produced?count=units&measure=month&refits=with",
    "production.produced?count=units&measure=month&refits=without",
    "production.produced?count=units&measure=week&refits=with",
    "production.produced?count=units&measure=week&refits=without",
    "production.spending-months?scope=air",
    "production.spending-months?scope=land",
];

fn chart_scopes() -> [Scope; 2] {
    [Scope { trailing: None, px: 64, zoom: None, log: None }, Scope { trailing: Some(24), px: 16, zoom: None, log: None }]
}

fn page_scope() -> Scope {
    Scope { trailing: None, px: 64, zoom: None, log: Some(LogAsk { offset: 0, limit: PAGE, filter: None, shallow: false, feed_kinds: None, sift: Default::default() }) }
}

#[test]
fn event_feed_pages_count_visible_events_and_preserve_their_popup_subjects_across_seeks() {
    use views::table::kinds::{COUNTRY_EVENTS, WORLD_NEWS};
    let view = catalogue::views().find(|view| view.kind == "event-feed" && view.view == "default").unwrap();
    let dataset = view.reads[0].dataset;
    let instance = dataset.instance(dataset.defaults());
    let program = view.program.log().unwrap();
    let enabled = [COUNTRY_EVENTS, WORLD_NEWS];
    let options = view.options(view.options.iter().filter(|spec| views::table::kinds::section(spec.name).is_some())
        .map(|spec| (spec.name.to_owned(), views::OptionValue::Toggle(enabled.contains(&spec.name))))).unwrap();
    let plan = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 72])]);
    let dual = dual(&plan, 0, false);
    let (_, live) = dual.on_reader(None);
    let read = |hour, offset, limit, feed_kinds| {
        let scope = Scope { trailing: None, px: 0, zoom: None, log: Some(LogAsk { offset, limit, filter: None, shallow: false, feed_kinds, sift: Default::default() }) };
        let answer = ask_window(&live, &instance, &scope, hour).unwrap();
        let page = views::log::page(&answer.slice, hour).unwrap();
        let table = (program.project)(&options, &page, &views::Beside::NONE, hour).unwrap();
        let mut rows: Vec<_> = (0..table.len()).map(|i| {
            let row = table.rows().info(i);
            (table.rows().key(i).clone(), row.detail.as_ref().expect("each event opens").subject.clone())
        }).collect();
        rows.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        (page.total, rows)
    };
    let last = dual.old.span.last();
    for hour in [last - 24, last, last - 24] {
        let (raw, expected) = read(hour, 0, u32::MAX, None);
        assert!(expected.len() >= 2 && expected.len() < raw as usize, "the fixture includes event and non-event records");
        let mut paged = Vec::new();
        for offset in 0..expected.len() {
            let (total, mut rows) = read(hour, offset as u32, 1, Some(Arc::from(enabled)));
            assert_eq!(total as usize, expected.len());
            assert_eq!(rows.len(), 1);
            paged.append(&mut rows);
        }
        paged.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        assert_eq!(paged, expected, "every event, with its original popup, appears exactly once");
    }
}

fn searched_scope(needle: &str) -> Scope {
    let sift = dataset::log_sift::Sift { search: dataset::log_sift::Search::new(needle), ..Default::default() };
    Scope { trailing: None, px: 64, zoom: None, log: Some(LogAsk { offset: 0, limit: PAGE, filter: None, shallow: false, feed_kinds: None, sift }) }
}

fn needle_of(page: &dataset::log_read::Page) -> Option<String> {
    let newest = page.rows.first()?;
    newest.occurrence.cells.iter().filter_map(|cell| cell.text().and_then(widget_data::TextValue::text)).flat_map(|text| text.as_str().split_whitespace().map(str::to_owned).collect::<Vec<_>>()).find(|word| word.chars().count() >= 4 && word.chars().all(char::is_alphabetic))
}

fn searched(answer: &WindowAnswer, hour: i32, needle: &str) -> Option<String> {
    let page = match views::log::page(&answer.slice, hour) {
        Ok(page) => page,
        Err(why) => return Some(format!("a searched page does not read: {why}")),
    };
    let search = dataset::log_sift::Search::new(needle)?;
    if page.total == 0 {
        return Some(format!("searching for {needle:?}, a word its newest row shows, found nothing"));
    }
    page.rows.iter().find(|row| !search.finds(&row.occurrence.cells)).map(|row| format!("row {} born at {} does not show {needle:?}", row.occurrence.id, row.occurrence.born))
}

fn filtered_scope(filter: &dataset::log::Filter) -> Scope {
    Scope { trailing: None, px: 64, zoom: None, log: Some(LogAsk { offset: 0, limit: PAGE, filter: Some(filter.clone()), shallow: false, feed_kinds: None, sift: Default::default() }) }
}

fn filters_of(state: &LogState) -> Vec<dataset::log::Filter> {
    let mut counted: BTreeMap<(u8, u64), usize> = BTreeMap::new();
    for occurrence in &state.occurrences {
        for &pair in &occurrence.index {
            *counted.entry(pair).or_default() += 1;
        }
    }
    let mut ranked: Vec<((u8, u64), usize)> = counted.into_iter().collect();
    ranked.sort_by_key(|&(pair, count)| (std::cmp::Reverse(count), pair));
    let Some(&((column, value), _)) = ranked.first() else { return Vec::new() };
    let mut filters = vec![dataset::log::Filter::one(column, value)];
    if let Some(&((_, other), _)) = ranked.iter().find(|((held, other), _)| *held == column && *other != value) {
        filters.push(dataset::log::Filter::new(column, [value, other]));
    }
    filters
}

fn logged(registration: Registration) -> bool {
    registration.streams().filter(|_| !registration.chain()) == Some(Kind::Log)
}

fn window_today(registration: Registration, instance: &Instance) -> WindowToday {
    let scope = if logged(registration) { page_scope() } else { chart_scopes()[0].clone() };
    match crate::reader_windows::windowed(catalogue::dataset, catalogue::recorded_series, instance, &scope) {
        Ok(crate::reader_windows::Windowed::Chart(_)) => WindowToday::Charted,
        Ok(crate::reader_windows::Windowed::Form(_) | crate::reader_windows::Windowed::Walked(_)) => WindowToday::Hourly,
        Ok(crate::reader_windows::Windowed::Log(decl, held)) if back::names_resolve(decl, held).is_ok() => WindowToday::Paged,
        Ok(crate::reader_windows::Windowed::Raw(_)) => WindowToday::Paged,
        Ok(crate::reader_windows::Windowed::Spans(_)) => WindowToday::Spanned,
        Ok(crate::reader_windows::Windowed::Log(..)) | Err(_) => WindowToday::Refused,
    }
}

fn ask_window(live: &Live, instance: &Instance, scope: &Scope, hour: i32) -> Result<WindowAnswer, Refusal> {
    live.windows(&[WindowAsk { instance: instance.clone(), at: live.at(hour), scope: scope.clone() }], &Generation::new(1)).remove(0)
}

#[derive(Default)]
struct Held {
    values: usize,
    missing: usize,
    dark: usize,
}

impl Held {
    fn add(&mut self, answer: &WindowAnswer) {
        let Base::Series(read) = &answer.slice.window.base else { return };
        for i in 0..read.closed.len() {
            for (key, bucket) in read.closed.to_map(i) {
                match (key == dataset::level::RECORDED, bucket.reason.is_some(), bucket.sum.flags & widget_core::model::series::flag::VALUE != 0) {
                    (true, true, _) => self.dark += 1,
                    (false, true, _) => self.missing += 1,
                    (false, false, true) => self.values += 1,
                    _ => {}
                }
            }
        }
    }
}

fn same_window(answer: &WindowAnswer, reference: &dataset::chart_read::Read, shape: (i32, i32, u32)) -> Option<String> {
    if (answer.first, answer.last, answer.shift) != shape {
        return Some(format!("the window's hours differ: {:?} against {shape:?}", (answer.first, answer.last, answer.shift)));
    }
    let Base::Series(read) = &answer.slice.window.base else { return Some("a window is not a series".to_owned()) };
    if (read.shift, read.first, read.closed.len()) != (reference.shift, reference.first, reference.closed.len()) {
        return Some(format!("the buckets differ: {:?} against {:?}", (read.shift, read.first, read.closed.len()), (reference.shift, reference.first, reference.closed.len())));
    }
    if answer.coverage.len() != read.closed.len() || answer.coverage.iter().any(|covered| covered.hours != covered.recorded + covered.unrecorded + covered.gap) {
        return Some(format!("a closed bucket does not say what each of its hours was: {:?}", answer.coverage));
    }
    if let Some(at) = (0..read.closed.len()).position(|i| read.closed.to_map(i) != crate::windows::shown(reference.closed.to_map(i))) {
        return Some(format!("bucket {} differs: {:?} against today's {:?}", reference.first + at as i64, read.closed.to_map(at), reference.closed.to_map(at)));
    }
    if read.entered != reference.entered {
        return Some(format!("the window enters its open bucket with {:?} where today's enters with {:?}", read.entered, reference.entered));
    }
    let gains = answer.slice.window.gains(None, answer.slice.through, <[(i32, Gain)]>::to_vec);
    let today: Vec<(i32, Gain)> = reference
        .gains
        .iter()
        .filter_map(|gain| match gain {
            dataset::chart_read::Gain::Hour { hour, .. } => Some((*hour, Gain::Series(gain.clone()))),
            dataset::chart_read::Gain::Closed { .. } => None,
        })
        .collect();
    (gains != today).then(|| "the open bucket's hours differ".to_owned())
}

fn named_log_cells(registration: Registration, got: &[Cell], want: &[Cell], resolved: &mut usize) -> Option<String> {
    let columns = &registration.descriptor().columns;
    if got.len() != want.len() || got.len() != columns.len() {
        return Some(format!("{} cells read where today holds {} for {} columns", got.len(), want.len(), columns.len()));
    }
    let named = match (recorder_forms::decl::written_of(registration.name()), recorder_forms::named::naming_of(registration.name())) {
        (Some(decl), Some(naming)) => Some((back::names_refused(decl, registration), naming)),
        _ => None,
    };
    for ((column, now), was) in columns.iter().zip(got).zip(want) {
        let refusal = named.as_ref().filter(|(refused, _)| refused.contains(&column.key)).map(|(_, naming)| recorder_forms::named::refused_cell(column.kind, naming.rest));
        match refusal {
            Some(refused) if *now != refused => return Some(format!("column {}: {now:?} where its named refusal is {refused:?}", column.key)),
            Some(_) => {}
            None if now != was => return Some(format!("column {}: today {was:?}, through the reader {now:?}", column.key)),
            None => *resolved += usize::from(named.as_ref().is_some_and(|(_, naming)| naming.resolves(column.key))),
        }
    }
    None
}

fn same_child(registration: Registration, now: &dataset::log::Child, was: &dataset::log::Child, child_names: &mut usize) -> Option<String> {
    if now.hour != was.hour {
        return Some(format!("a child at hour {} where today's is at {}", now.hour, was.hour));
    }
    if now.named != was.named {
        return Some(format!("child at hour {}: its name key {:?} where today's is {:?}", was.hour, now.named, was.named));
    }
    if let Some(what) = named_log_cells(registration, &now.cells, &was.cells, &mut 0) {
        return Some(format!("child at hour {}: {what}", was.hour));
    }
    let Some(decl) = recorder_forms::decl::written_of(registration.name()) else { return None };
    *child_names += was.named.as_ref().and_then(|key| recorder_forms::logs::child_named_at(registration.descriptor(), decl, key)).map_or(0, |named| named.len());
    None
}

fn same_occurrence(registration: Registration, got: &dataset::log::Occurrence, want: &dataset::log::Occurrence, resolved: &mut usize, child_names: &mut usize) -> Option<String> {
    if (got.born, got.id, &got.index, got.amended) != (want.born, want.id, &want.index, want.amended) {
        return Some(format!("occurrence {} born {}: its id, index or amendment differs", want.id, want.born));
    }
    if got.children.len() != want.children.len() {
        return Some(format!("occurrence {}: {} children where today holds {}", want.id, got.children.len(), want.children.len()));
    }
    let cells = named_log_cells(registration, &got.cells, &want.cells, resolved).map(|what| format!("occurrence {}: {what}", want.id));
    cells.or_else(|| got.children.iter().zip(&want.children).find_map(|(now, was)| same_child(registration, now, was, child_names).map(|what| format!("occurrence {}: {what}", want.id))))
}

fn same_page(registration: Registration, answer: &WindowAnswer, want: &LogState, opening: bool, resolved: &mut usize, child_names: &mut usize) -> Option<String> {
    let Base::Log(page) = &answer.slice.window.base else { return Some("a log window is not a page".to_owned()) };
    if page.total != want.occurrences.len() as u64 {
        return Some(format!("the page counts {} occurrences where today holds {}", page.total, want.occurrences.len()));
    }
    let wanted: Vec<(u64, &dataset::log::Occurrence)> = want.occurrences.iter().enumerate().rev().take(PAGE as usize).map(|(at, occurrence)| (at as u64, occurrence)).collect();
    let got: Vec<(u64, &dataset::log::Occurrence)> = page.rows.iter().map(|row| (row.position, &row.occurrence)).collect();
    if got.iter().map(|(position, _)| position).ne(wanted.iter().map(|(position, _)| position)) {
        return Some("the page's positions differ".to_owned());
    }
    if let Some(what) = got.iter().zip(&wanted).find_map(|((_, now), (_, was))| same_occurrence(registration, now, was, resolved, child_names)) {
        return Some(what);
    }
    let light = if opening { None } else { want.light.clone() };
    (page.light != light).then(|| format!("the page's light {:?} where today's, complete at the line's first hour when its darkness ends there and no table read beside a raw log is dark, is {light:?}", page.light))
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

fn windows_differ(dual: &Dual, carried: bool, new_live: &Live, holders_at_opening: bool, listed: &[(Registration, Instance, Today)], charts: &[Option<dataset_fixtures::Charts>], compared: &mut BTreeMap<WindowToday, usize>, paged: &mut BTreeMap<String, usize>, resolved: &mut BTreeMap<String, usize>, child_names: &mut BTreeMap<String, usize>, held: &mut BTreeMap<String, Held>, sifted: &mut [usize; 2], shown: &mut BTreeMap<String, Held>) -> Vec<(String, i32, String)> {
    let old = &dual.old;
    let mut out = Vec::new();
    let Some(&first_stretch) = old.stretches.first() else { return out };
    let (run, first, last) = first_stretch;
    let kinds: Vec<WindowToday> = listed.iter().map(|(registration, instance, _)| window_today(*registration, instance)).collect();
    for &kind in &kinds {
        *compared.entry(kind).or_default() += 1;
    }

    let chart_items: Vec<(usize, WindowToday, bool, Option<dataset_fixtures::Charts>)> = listed
        .iter()
        .enumerate()
        .filter(|&(at, _)| matches!(kinds[at], WindowToday::Charted | WindowToday::Hourly))
        .map(|(at, &(registration, ref instance, _))| {
            let across = match back::route(registration) {
                Route::Form(decl) => !recorder_forms::carried(decl, registration) || carried,
                Route::Rows | Route::Walked | Route::Unwritten(_) => true,
            };
            let owned_chart = charts[at].is_none().then(|| dataset_fixtures::charts(old, registration, instance));
            (at, kinds[at], across, owned_chart)
        })
        .collect();
    for across in [true, false] {
        let group: Vec<&(usize, WindowToday, bool, Option<dataset_fixtures::Charts>)> = chart_items.iter().filter(|item| item.2 == across).collect();
        if group.is_empty() {
            continue;
        }
        let hours = if across { hours_both_ways(old.span) } else { hours_both_ways(Span::new(first, last).expect("a stretch")) };
        for scope in chart_scopes() {
            for &hour in &hours {
                let shape = crate::windows::shape(old.span, &scope, hour);
                let batch: Vec<WindowAsk> = group.iter().map(|&&(at, ..)| WindowAsk { instance: listed[at].1.clone(), at: new_live.at(hour), scope: scope.clone() }).collect();
                let answers = new_live.windows(&batch, &Generation::new(1));
                for (item, answer) in group.iter().zip(answers) {
                    let (at, kind, _, ref owned_chart) = **item;
                    let instance = &listed[at].1;
                    let reference = charts[at].as_ref().or(owned_chart.as_ref()).expect("chart reference");
                    let found = match answer {
                        Ok(read) => {
                            let counts = if kind == WindowToday::Charted { &mut *shown } else { &mut *held };
                            counts.entry(instance.to_string()).or_default().add(&read);
                            same_window(&read, &reference.read(shape.0, shape.1, shape.2), shape)
                        }
                        Err(refusal) => Some(format!("refused {refusal:?}")),
                    };
                    if let Some(what) = found {
                        out.push((format!("{instance} window"), hour, what));
                    }
                }
            }
        }
    }

    let paged_items: Vec<(usize, bool)> = listed
        .iter()
        .enumerate()
        .filter(|&(at, _)| kinds[at] == WindowToday::Paged)
        .map(|(at, &(registration, ..))| {
            let whole_line = match back::route(registration) {
                Route::Form(decl) => decl.carry == recording_format::Carry::Concatenate || (carried && recorder_forms::carried(decl, registration)),
                Route::Rows | Route::Walked | Route::Unwritten(_) => true,
            };
            (at, whole_line)
        })
        .collect();
    if !paged_items.is_empty() {
        let mut all_filters: Vec<Vec<dataset::log::Filter>> = vec![Vec::new(); paged_items.len()];
        let opening = first_stretch.1;
        for (stretch_at, &(run, first, last)) in old.stretches.iter().enumerate() {
            let mut stretch_states = vec![None; paged_items.len()];
            for whole_line in [false, true] {
                let picked: Vec<usize> = paged_items.iter().enumerate().filter(|&(_, &(_, wl))| wl == whole_line).map(|(i, _)| i).collect();
                if picked.is_empty() {
                    continue;
                }
                let earlier = if whole_line { &old.stretches[..=stretch_at] } else { &old.stretches[stretch_at..=stretch_at] };
                let from = earlier[0].1;
                let wants: Vec<Want<'_>> = picked.iter().map(|&i| {
                    let at = paged_items[i].0;
                    Want { registration: listed[at].0, instance: &listed[at].1, series: false, joins: None }
                }).collect();
                for (i, folded) in picked.into_iter().zip(dataset_fixtures::shapes::folds(old, &wants, earlier, from..=last)) {
                    if let Hours::Log(states, _) = folded {
                        stretch_states[i] = Some((from, states));
                    }
                }
            }
            for (i, &(at, _)) in paged_items.iter().enumerate() {
                let (registration, ref instance, _) = listed[at];
                let name = format!("{instance} window");
                let rows = paged.entry(instance.to_string()).or_default();
                let formed = matches!(back::route(registration), Route::Form(_));
                let counted = recorder_forms::decl::written_of(registration.name()).is_some_and(|decl| decl.shape == recorder_forms::decl::Shape::Counts);
                let raw_beside_holders = counted && registration.inputs().contains(&dataset::fold::HOLDER_TABLES[0]);
                let beside_lit = !raw_beside_holders || holders_at_opening;
                let Some((from, ref states)) = stretch_states[i] else { continue };
                if stretch_at == 0 && (formed || counted) {
                    all_filters[i] = states.last().map(|(_, _, state)| filters_of(state)).unwrap_or_default();
                }
                let passing = stretch_at == 0 && beside_lit && states.first().is_some_and(|(_, _, head)| states.get(1).is_none_or(|(_, _, next)| next.light != head.light));
                for (hour, (_, _, state)) in (from..=last).zip(states).filter(|(hour, _)| *hour >= first) {
                    *rows += state.occurrences.len().min(PAGE as usize);
                    shown.entry(instance.to_string()).or_default().values += state.occurrences.iter().rev().take(PAGE as usize).filter(|occurrence| !occurrence.children.is_empty()).count();
                    let mut batch = Vec::with_capacity(1 + all_filters[i].len());
                    batch.push(WindowAsk { instance: instance.clone(), at: new_live.at(hour), scope: page_scope() });
                    for filter in &all_filters[i] {
                        batch.push(WindowAsk { instance: instance.clone(), at: new_live.at(hour), scope: filtered_scope(filter) });
                    }
                    let mut answers = new_live.windows(&batch, &Generation::new(1)).into_iter();
                    let first = answers.next().expect("page answer");
                    let needle = first.as_ref().ok().filter(|_| hour == last).and_then(|answer| views::log::page(&answer.slice, hour).ok()).and_then(|page| needle_of(&page));
                    let found = match first {
                        Ok(answer) => same_page(registration, &answer, state, hour == opening && passing, resolved.entry(registration.name().to_owned()).or_default(), child_names.entry(registration.name().to_owned()).or_default()),
                        Err(refusal) => Some(format!("refused {refusal:?}")),
                    };
                    if let Some(what) = found {
                        out.push((name.clone(), hour, format!("session {run}: {what}")));
                    }
                    for (filter, answer) in all_filters[i].iter().zip(answers) {
                        let want = LogState { light: state.light.clone(), occurrences: state.occurrences.iter().filter(|occurrence| filter.matches_pairs(&occurrence.index)).cloned().collect() };
                        sifted[usize::from(filter.values().len() > 1)] += want.occurrences.len().min(PAGE as usize);
                        let found = match answer {
                            Ok(answer) => same_page(registration, &answer, &want, hour == opening && passing, resolved.entry(registration.name().to_owned()).or_default(), child_names.entry(registration.name().to_owned()).or_default()),
                            Err(refusal) => Some(format!("refused {refusal:?}")),
                        };
                        if let Some(what) = found {
                            out.push((format!("{name} filtered by {filter:?}"), hour, format!("session {run}: {what}")));
                        }
                    }
                    if let Some(needle) = needle {
                        let found = match ask_window(&new_live, instance, &searched_scope(&needle), hour) {
                            Ok(answer) => searched(&answer, hour, &needle),
                            Err(refusal) => Some(format!("refused {refusal:?}")),
                        };
                        if let Some(what) = found {
                            out.push((format!("{name} searched for {needle:?}"), hour, format!("session {run}: {what}")));
                        }
                    }
                }
            }
        }
    }

    let spanned_items: Vec<usize> = (0..listed.len()).filter(|&at| kinds[at] == WindowToday::Spanned).collect();
    if !spanned_items.is_empty() {
        let wants: Vec<Want<'_>> = spanned_items.iter().map(|&at| Want { registration: listed[at].0, instance: &listed[at].1, series: false, joins: None }).collect();
        let folded: Vec<Option<Vec<HistoryState>>> = dataset_fixtures::shapes::folds(old, &wants, &[first_stretch], first..=last)
            .into_iter()
            .map(|hours| match hours {
                Hours::History(states) => Some(states),
                _ => None,
            })
            .collect();
        let active: Vec<(usize, &Vec<HistoryState>)> = spanned_items.iter().zip(&folded).filter_map(|(&at, states)| states.as_ref().map(|s| (at, s))).collect();
        let scope = chart_scopes()[0].clone();
        for (offset, hour) in (first..=last).enumerate() {
            let batch: Vec<WindowAsk> = active.iter().map(|&(at, _)| WindowAsk { instance: listed[at].1.clone(), at: new_live.at(hour), scope: scope.clone() }).collect();
            let answers = new_live.windows(&batch, &Generation::new(1));
            for (&(at, states), answer) in active.iter().zip(answers) {
                let instance = &listed[at].1;
                let state = &states[offset];
                shown.entry(instance.to_string()).or_default().values += usize::from(!state.open.is_empty());
                let found = match answer {
                    Ok(answer) => same_history(&answer, state),
                    Err(refusal) => Some(format!("refused {refusal:?}")),
                };
                if let Some(what) = found {
                    out.push((format!("{instance} window"), hour, format!("session {run}: {what}")));
                }
            }
        }
    }

    let refused_items: Vec<usize> = (0..listed.len()).filter(|&at| kinds[at] == WindowToday::Refused).collect();
    if !refused_items.is_empty() {
        let batch: Vec<WindowAsk> = refused_items
            .iter()
            .map(|&at| {
                let scope = if logged(listed[at].0) { page_scope() } else { chart_scopes()[0].clone() };
                WindowAsk { instance: listed[at].1.clone(), at: new_live.at(first), scope }
            })
            .collect();
        for (&at, answer) in refused_items.iter().zip(new_live.windows(&batch, &Generation::new(1))) {
            let name = format!("{} window", listed[at].1);
            match answer {
                Err(Refusal::Refused { .. } | Refusal::Gap(_) | Refusal::Outside { .. } | Refusal::Beyond { .. }) => {}
                Ok(_) => out.push((name, first, "a window this package does not put on the reader answered with a reading".to_owned())),
                Err(other) => out.push((name, first, format!("refused without a name: {other:?}"))),
            }
        }
    }
    out
}

#[derive(Default)]
struct Tally {
    diffs: BTreeMap<String, (usize, String)>,
    compared: BTreeMap<Today, usize>,
    windows_compared: BTreeMap<WindowToday, usize>,
    paged: BTreeMap<String, usize>,
    resolved: BTreeMap<String, usize>,
    child_names: BTreeMap<String, usize>,
    held: BTreeMap<String, Held>,
    sifted: [usize; 2],
    joined: usize,
    returned: Vec<(u64, i32)>,
    walked_rows: BTreeMap<String, usize>,
    gap_hours: usize,
    filled: BTreeMap<String, [usize; 3]>,
    shown: BTreeMap<String, Held>,
    feed_gap_hours: usize,
}

impl Tally {
    fn add(&mut self, case: Tally) {
        for (name, (count, first)) in case.diffs {
            self.diffs.entry(name).or_insert((0, first)).0 += count;
        }
        let sum = |into: &mut BTreeMap<String, usize>, from: BTreeMap<String, usize>| from.into_iter().for_each(|(name, count)| *into.entry(name).or_default() += count);
        sum(&mut self.paged, case.paged);
        sum(&mut self.resolved, case.resolved);
        sum(&mut self.child_names, case.child_names);
        sum(&mut self.walked_rows, case.walked_rows);
        case.compared.into_iter().for_each(|(how, count)| *self.compared.entry(how).or_default() += count);
        case.windows_compared.into_iter().for_each(|(kind, count)| *self.windows_compared.entry(kind).or_default() += count);
        for (into, from) in [(&mut self.held, case.held), (&mut self.shown, case.shown)] {
            for (name, counts) in from {
                let held = into.entry(name).or_default();
                (held.values, held.missing, held.dark) = (held.values + counts.values, held.missing + counts.missing, held.dark + counts.dark);
            }
        }
        for (name, counts) in case.filled {
            let held = self.filled.entry(name).or_default();
            held.iter_mut().zip(counts).for_each(|(into, count)| *into += count);
        }
        self.sifted = [self.sifted[0] + case.sifted[0], self.sifted[1] + case.sifted[1]];
        self.joined += case.joined;
        self.returned.extend(case.returned);
        self.gap_hours += case.gap_hours;
        self.feed_gap_hours += case.feed_gap_hours;
    }
}

fn compared_case(case: u64, plan: &Plan, listed: &[(Registration, Instance, Today)], feed: &Instance) -> Tally {
    let mut diffs: BTreeMap<String, (usize, String)> = BTreeMap::new();
    let mut compared: BTreeMap<Today, usize> = BTreeMap::new();
    let mut windows_compared: BTreeMap<WindowToday, usize> = BTreeMap::new();
    let mut paged: BTreeMap<String, usize> = BTreeMap::new();
    let mut resolved: BTreeMap<String, usize> = BTreeMap::new();
    let mut child_names: BTreeMap<String, usize> = BTreeMap::new();
    let mut held: BTreeMap<String, Held> = BTreeMap::new();
    let mut sifted: [usize; 2] = [0usize; 2];
    let mut joined: usize = 0usize;
    let mut returned: Vec<(u64, i32)> = Vec::new();
    let mut walked_rows: BTreeMap<String, usize> = BTreeMap::new();
    let mut gap_hours: usize = 0usize;
    let mut filled: BTreeMap<String, [usize; 3]> = BTreeMap::new();
    let mut shown: BTreeMap<String, Held> = BTreeMap::new();
    let mut feed_gap_hours: usize = 0usize;
    let carried = case % 2 == 0;
    let dual = localised_but_one(&plan, case, carried);
    let old = &dual.old;
    joined += usize::from(old.stretches.len() > 1);
    let (on, new_live) = dual.on_reader(None);
    let folded_items: Vec<&(Registration, Instance, Today)> = listed.iter().filter(|(_, _, how)| *how == Today::Folded).collect();
    let folded_wants: Vec<Want<'_>> = folded_items.iter().map(|(registration, instance, _)| Want { registration: *registration, instance, series: false, joins: None }).collect();
    let folded_hours = dataset_fixtures::shapes::folds(old, &folded_wants, &old.stretches, old.hours());
    let folded: Vec<_> = folded_items
        .into_iter()
        .zip(folded_hours)
        .map(|((registration, _, _), hours)| {
            let Hours::Chain(states) = hours else { panic!("folded dataset has no table") };
            let states: BTreeMap<i32, State> = old.hours().zip(states).collect();
            let mut readings = BTreeMap::new();
            for &(run, first, last) in &old.stretches {
                let mut cursor = old.recording.cursor(run, registration.inputs());
                for hour in first..=last {
                    cursor.at(hour, hour == first);
                    readings.insert(hour, (Arc::new(states[&hour].clone()), cursor.standing()));
                }
            }
            readings
        })
        .collect();
    let walked_indices: Vec<usize> = listed.iter().enumerate().filter(|&(_, (_, _, how))| *how == Today::Walked).map(|(at, _)| at).collect();
    let walked_wants: Vec<Want<'_>> = walked_indices.iter().map(|&at| Want { registration: listed[at].0, instance: &listed[at].1, series: true, joins: None }).collect();
    let mut walked: Vec<Option<BTreeMap<i32, Arc<State>>>> = vec![None; listed.len()];
    for (at, hours) in walked_indices.into_iter().zip(dataset_fixtures::shapes::folds(old, &walked_wants, &old.stretches, old.hours())) {
        let Hours::Series(series) = hours else { continue };
        let descriptor = listed[at].1.descriptor;
        let map = old
            .hours()
            .zip(series)
            .map(|(hour, (light, lines))| {
                let mut state = BTreeMap::new();
                match &light.0 {
                    dataset::stream_out::Light::Dark(dark) => {
                        state.insert(dataset::level::RECORDED, dataset::level::Held::Dark(dark.clone()));
                    }
                    _ => {
                        state.insert(dataset::level::RECORDED, dataset::level::Held::Value(1));
                        for (key, reading) in lines {
                            state.insert(key, dataset::level::Held::of(&reading));
                        }
                    }
                }
                (hour, views::series::state(descriptor, &state))
            })
            .collect();
        walked[at] = Some(map);
    }
    let charts: Vec<Option<dataset_fixtures::Charts>> = listed.iter().map(|(registration, instance, how)| (*how == Today::Charted).then(|| dataset_fixtures::charts(old, *registration, instance))).collect();
    let reference = batch_hourly_states(old, listed, carried);
    let mut note = |name: String, hour: i32, what: String| {
        let held = diffs.entry(name).or_insert_with(|| (0, format!("case {case} hour {hour}: {what}")));
        held.0 += 1;
    };
    for (name, hour, what) in windows_differ(&dual, carried, &new_live, old.stretches.first().is_some_and(|&(_, opening, _)| holders_recorded(&on, opening)), listed, &charts, &mut windows_compared, &mut paged, &mut resolved, &mut child_names, &mut held, &mut sifted, &mut shown) {
        note(name, hour, what);
    }
    for hour in hours_both_ways(old.span) {
        let generation = Generation::new(1);
        let next = old.stretches.partition_point(|&(_, _, last)| last < hour);
        let gap = (!old.stretches.get(next).is_some_and(|&(_, first, _)| first <= hour)).then(|| Gap {
            first: next.checked_sub(1).map_or(old.span.first(), |previous| old.stretches[previous].2 + 1),
            last: old.stretches.get(next).map_or(old.span.last(), |&(_, first, _)| first - 1),
            reason: Arc::from(dataset::live::GAP),
        });
        let same_gap = |got: &Gap| gap.as_ref().is_some_and(|want| (want.first, want.last) == (got.first, got.last));
        let new = new_live.answer(&asks(&new_live, &listed, hour), &generation);
        let mut old_answers = folded.iter().map(|readings| {
            if let Some(gap) = &gap { return Err(Refusal::Gap(gap.clone())); }
            let (state, standing) = &readings[&hour];
            Ok(Answer { at: on.at(hour), generation: generation.load(), standing: standing.clone(), state: Arc::clone(state), sampled: None, frontier: None })
        });
        for (at, ((registration, instance, how), new)) in listed.iter().zip(&new).enumerate() {
            let name = instance.to_string();
            *compared.entry(*how).or_default() += 1;
            let found = match how {
                Today::Folded => {
                    let old_answer = old_answers.next().expect("an answer for every folded ask");
                    fill(&mut filled, &name, old_answer.as_ref().ok().map(|answer| &*answer.state));
                    match (differs(&old_answer, new, true), &old_answer, new) {
                        (Some(_), Ok(today), Ok(read))
                            if registration.name() == HOLDERS_RETURNED
                                && old.stretches.iter().any(|&(_, first, last)| first < hour && hour <= last)
                                && holders_recorded(&on, hour)
                                && !holders_recorded(&on, hour - 1)
                                && named_where_today_did_not(today, read) =>
                        {
                            returned.push((case, hour));
                            None
                        }
                        (found, ..) => found,
                    }
                }
                Today::Walked => match (walked[at].as_ref().and_then(|states| states.get(&hour).cloned()).inspect(|state| fill(&mut filled, &name, Some(&**state))), new) {
                    (_, Err(Refusal::Gap(got))) if same_gap(got) => None,
                    (Some(state), Ok(answer)) if *state == *answer.state => None,
                    (want, got) => Some(format!("walked today {:?}, through the reader {:?}", want.is_some(), got.as_ref().err())),
                },
                Today::Charted if matches!(back::route(*registration), Route::Form(decl) if recorder_forms::carried(decl, *registration) && !carried) && old.stretches.first().is_some_and(|&(_, first, last)| !(first..=last).contains(&hour)) => None,
                Today::Charted => match (charts[at].as_ref().map(|charts| charted_at(charts, instance, hour)).inspect(|state| fill(&mut filled, &name, Some(&**state))), new) {
                    (_, Err(Refusal::Gap(got))) if same_gap(got) => None,
                    (Some(state), Ok(answer)) if *state == *answer.state => None,
                    (want, got) => Some(format!("charted today {:?}, through the reader {:?}", want.is_some(), got.as_ref().err())),
                },
                Today::Hourly => match (reference[at].as_ref().and_then(|states| states.get(&hour)).inspect(|state| fill(&mut filled, &name, Some(*state))), new) {
                    (None, Err(Refusal::Gap(got))) if same_gap(got) => None,
                    (Some(state), Ok(answer)) if *state == *answer.state => {
                        if matches!(back::route(*registration), Route::Walked) {
                            *walked_rows.entry(registration.name().to_owned()).or_default() += usize::from(!state.table.rows().is_empty());
                        }
                        None
                    }
                    (Some(_), Ok(_)) => Some("the form read back differs from today's fold".to_owned()),
                    (want, got) => Some(format!("today held a state: {}, through the reader {:?}", want.is_some(), got.as_ref().err())),
                },
                Today::Named => match (reference[at].as_ref().and_then(|states| states.get(&hour)).inspect(|state| fill(&mut filled, &name, Some(*state))), new) {
                    (None, Err(Refusal::Gap(got))) if same_gap(got) => None,
                    (Some(state), Ok(answer)) => named_differs(*registration, state, &answer.state, resolved.entry(registration.name().to_owned()).or_default()),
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
        if let Some(want) = &gap {
            gap_hours += 1;
            for (_, instance, _) in listed.iter().filter(|(_, _, how)| *how != Today::Refused) {
                let request = Request { source: 0, hour, generation: 1, stretch: 0, serial: 0, window: None };
                match new_live.found(instance, &request) {
                    Some(Found::Gap(got)) if (got.first, got.last) == (want.first, want.last) => {}
                    other => note(format!("{instance} handed to its widget"), hour, format!("inside the recording gap {}..={} it is handed {}", want.first, want.last, handed(other.as_ref()))),
                }
            }
            feed_gap_hours += 1;
            let request = Request { source: 0, hour, generation: 1, stretch: 0, serial: 0, window: Some(page_scope()) };
            match new_live.found(&feed, &request) {
                Some(Found::Gap(got)) if (got.first, got.last) == (want.first, want.last) => {}
                Some(Found::Reading { content: Content::Window(slice), .. }) if matches!(&slice.window.base, Base::Log(page) if matches!(page.light, Some(dataset::stream::Dark::Gap(_)))) => {}
                other => note(format!("{feed} page handed to its widget"), hour, format!("inside the recording gap {}..={} it is handed {}", want.first, want.last, handed(other.as_ref()))),
            }
        }
    }

    Tally { diffs, compared, windows_compared, paged, resolved, child_names, held, sifted, joined, returned, walked_rows, gap_hours, filled, shown, feed_gap_hours }
}

#[test]
fn every_listed_dataset_reads_through_the_reader_as_it_reads_today_at_every_hour_of_a_dual_written_campaign() {
    let listed = listed();
    let mut runner = TestRunner::deterministic();
    let strategy = plans().prop_map(|plan| {
        let mut plan = recorded_whole(plan);
        for run in &mut plan.runs {
            run.hours.truncate(18);
        }
        plan
    });
    let feed = listed.iter().find(|(registration, ..)| registration.name() == FEED).map(|(_, instance, _)| instance.clone()).expect("the event feed is listed");
    let plans: Vec<Plan> = (0..6).map(|_| strategy.new_tree(&mut runner).expect("a generated plan").current()).collect();
    let (asked, feed) = (&listed, &feed);
    let cases: Vec<Tally> = std::thread::scope(|scope| {
        let running: Vec<_> = plans.iter().zip(0u64..).map(|(plan, case)| scope.spawn(move || compared_case(case, plan, asked, feed))).collect();
        running.into_iter().map(|case| case.join().unwrap_or_else(|stopped| std::panic::resume_unwind(stopped))).collect()
    });
    let mut tally = Tally::default();
    for case in cases {
        tally.add(case);
    }
    let Tally { diffs, compared, windows_compared, paged, resolved, mut child_names, held, sifted, joined, returned, walked_rows, gap_hours, filled, shown, feed_gap_hours } = tally;
    assert!(joined > 0, "no generated case held a load, so no join was compared");
    let mut by_today: BTreeMap<Today, usize> = BTreeMap::new();
    for (_, _, how) in &listed {
        *by_today.entry(*how).or_default() += 1;
    }
    println!("DATASETS at an hour, by how they are compared: {by_today:?}; walked datasets compared at hours holding rows: {walked_rows:?}");
    let empty: Vec<&String> = listed.iter().filter(|(_, _, how)| *how != Today::Refused).map(|(_, instance, _)| instance.to_string()).filter_map(|name| filled.get_key_value(&name).filter(|(_, held)| held[1] == 0).map(|(name, _)| name)).collect();
    let valueless: Vec<&String> = filled.iter().filter(|(_, held)| held[1] > 0 && held[2] == 0).map(|(name, _)| name).collect();
    println!("FILLED: {} datasets compared at an hour; compared only as empty against empty {}: {empty:?}; holding rows but never a recorded value {}: {valueless:?}", filled.len(), empty.len(), valueless.len());
    for unfilled in &NEVER_FILLED {
        println!("- {} holds no row in the generated campaign: {}", unfilled.dataset, unfilled.reason);
    }
    let unexpected: Vec<&&String> = empty.iter().filter(|name| !NEVER_FILLED.iter().any(|unfilled| unfilled.dataset == name.as_str())).collect();
    assert!(unexpected.is_empty(), "these datasets were compared only as empty against empty: give the generated campaign rows they fold into a row (dataset::testing), or name why it cannot in NEVER_FILLED: {unexpected:?}");
    let now_filled: Vec<&str> = NEVER_FILLED.iter().map(|unfilled| unfilled.dataset).filter(|name| filled.get(*name).is_some_and(|held| held[1] > 0)).collect();
    assert!(now_filled.is_empty(), "these NEVER_FILLED datasets now hold rows in the generated campaign, so their entries must be removed: {now_filled:?}");
    assert!(["players.apm", "players.player-apm", "players.clock"].iter().all(|name| walked_rows.get(*name).copied().unwrap_or(0) > 0), "the walked datasets were compared at hours holding rows: {walked_rows:?}");
    assert!(gap_hours > 0, "no generated case held an hour inside a recording gap, so no gap was compared");
    println!("{FEED}: its page compared at {feed_gap_hours} hours inside a recording gap");
    assert!([Today::Folded, Today::Hourly, Today::Named].iter().all(|how| compared.get(how).copied().unwrap_or(0) > 0), "every shape was compared: {compared:?}");
    assert!(
        [WindowToday::Charted, WindowToday::Hourly, WindowToday::Paged, WindowToday::Spanned, WindowToday::Refused].iter().all(|kind| windows_compared.get(kind).copied().unwrap_or(0) > 0),
        "every kind of window was compared: {windows_compared:?}"
    );
    let mut by_kind: BTreeMap<WindowToday, Vec<String>> = BTreeMap::new();
    for (registration, instance, _) in &listed {
        by_kind.entry(window_today(*registration, instance)).or_default().push(instance.to_string());
    }
    for (kind, names) in &by_kind {
        println!("WINDOWS {kind:?}: {} {names:?}", names.len());
    }
    let unread_series: Vec<String> = listed
        .iter()
        .filter(|(registration, instance, _)| registration.chain() && registration.streams() == Some(Kind::Series) && window_today(*registration, instance) == WindowToday::Refused)
        .map(|(_, instance, _)| instance.to_string())
        .collect();
    assert!(unread_series.is_empty(), "these chain tables are written with their series, and their windows are refused: {unread_series:?}");
    for (name, held) in &shown {
        println!("SHOWN {name}: charted buckets, spanned hours or paged occurrences with children holding a value {}, missing with a reason {}, dark with a reason {}", held.values, held.missing, held.dark);
    }
    println!("PAGED: occurrences compared per log {paged:?}");
    for (name, held) in &held {
        println!("HOURLY {name}: closed buckets compared holding a value {}, missing with a reason {}, dark with a reason {}", held.values, held.missing, held.dark);
    }
    let (unvalued, valued): (Vec<(&String, &Held)>, Vec<(&String, &Held)>) = held.iter().partition(|(name, _)| NEVER_CHARTED.contains(&name.as_str()));
    assert!(valued.iter().all(|(_, held)| held.values > 0 && held.dark > 0), "every chart checked against the hourly fold compared buckets holding a value and buckets dark with a reason");
    assert!(unvalued.iter().all(|(_, held)| held.values == 0), "a chart the generated campaign was held never to fill now holds values, so remove it from NEVER_CHARTED");
    assert!(held.values().any(|held| held.missing > 0), "a bucket whose reading is missing with its reason is kept and compared, never dropped as one holding no reading");
    println!("FILTERED: occurrences compared on pages filtered by one value {}, by two values {}", sifted[0], sifted[1]);
    assert!(sifted.iter().all(|&compared| compared > 0), "filtered pages compared occurrences, by one value from its counts and by two values by paging: {sifted:?}");
    let (unborn, born): (Vec<(&String, &usize)>, Vec<(&String, &usize)>) = paged.iter().partition(|(name, _)| NEVER_GENERATED.contains(&name.as_str()));
    assert!(born.iter().all(|(_, rows)| **rows > 0), "every paged log compared an occurrence: {paged:?}");
    assert!(unborn.iter().all(|(_, rows)| **rows == 0), "a log the generated campaign was held never to write now writes occurrences, so remove it from NEVER_GENERATED: {unborn:?}");
    let dataset_of = |name: &str| name.split('?').next().unwrap_or_default().to_owned();
    let open_of = |name: &str| OPEN.iter().find(|open| open.dataset == dataset_of(name));
    let line = |(name, (count, first)): (&String, &(usize, String))| format!("{name}: {count} hours differ; first {first}");
    println!("OPEN: {} datasets known to read otherwise through the reader, each until the branch named removes it:", OPEN.len());
    for open in &OPEN {
        println!("- {} ({}), removed by {}", open.dataset, open.reason, open.removed_by);
        for held in diffs.iter().filter(|(name, _)| dataset_of(name) == open.dataset) {
            println!("    {}", line(held));
        }
    }
    println!("RESOLVED: name cells the reader resolved from a kept key or the row key and compared with today's, by dataset: {resolved:?}");
    child_names.retain(|name, _| recorder_forms::named::naming_of(name).is_some_and(|naming| naming.child.is_some()));
    println!("CHILD NAMES: child-row cells the reader named from the child's own key, its key equal to today's, and compared with today's, by dataset: {child_names:?}");
    assert!(child_names.values().sum::<usize>() > 0, "no child row named from its own key was compared, so the logs' child names went unchecked");
    println!("{HOLDERS_RETURNED}: at {} hours whose tag holders are recorded after an hour where they were not, the reader names rows today's store leaves not known: {returned:?}", returned.len());
    let report: Vec<String> = diffs.iter().filter(|(name, _)| open_of(name).is_none()).map(line).collect();
    assert!(report.is_empty(), "{} datasets outside OPEN read otherwise through the reader than today:\n{}", report.len(), report.join("\n"));
    let closed: Vec<&str> = OPEN.iter().filter(|open| !diffs.keys().any(|name| dataset_of(name) == open.dataset)).map(|open| open.dataset).collect();
    assert!(closed.is_empty(), "these OPEN datasets now read through the reader as today, so their entries must be removed: {closed:?}");
}

#[test]
fn a_dataset_asked_at_an_hour_never_visited_reads_that_hour_alone_and_folds_no_hour_it_did_not_read() {
    let mut runner = TestRunner::deterministic();
    let strategy = plans().prop_map(recorded_whole).prop_filter("a stretch longer than two hours", |plan| plan.runs.iter().any(|run| run.hours.len() > 8));
    let plan = strategy.new_tree(&mut runner).expect("a generated plan").current();
    let dual = dual(&plan, 3, false);
    let old = &dual.old;
    let &(_, first, last) = old.stretches.iter().max_by_key(|&&(_, first, last)| last - first).expect("a stretch");
    let factories = dataset::factories::DATASET.descriptor.instance(dataset::factories::DATASET.descriptor.defaults());
    let (on, live) = dual.on_reader(None);
    let before = on.counts();
    let answers = live.answer(&[Ask { instance: factories, at: live.at(last), sort: None, rows: None }], &Generation::new(1));
    assert!(answers[0].is_ok(), "the last hour of the longest stretch reads: {:?}", answers[0].as_ref().err());
    let after = on.counts();
    assert_eq!(after.batches - before.batches, 1, "one batch answers the hour, as the dataset's seed asks");
    assert_eq!(after.hours_read - before.hours_read, 1, "the batch reads only the asked hour: the dataset's reading depends on that hour alone");
    assert_eq!(after.hours_fed - before.hours_fed, after.hours_read - before.hours_read, "no hour is folded that the batch did not read");
    let distance = last - first;
    assert!(distance > 2, "today's fold reaches back {distance} hours to the stretch's start; through the reader it reaches back none");
}

#[test]
fn a_late_answer_never_reaches_a_widget_as_a_reading() {
    let all = listed();
    let mut picked: Vec<(Registration, Instance, Today)> = Vec::new();
    for way in [Today::Folded, Today::Hourly, Today::Named] {
        picked.extend(all.iter().filter(|(_, _, how)| *how == way).take(3).cloned());
    }
    let covering = Covering::of(picked.iter().flat_map(|(registration, ..)| registration.inputs().iter().map(|input| input.table)), 5);
    let plan = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 8])]);
    let dual = dual_covering(&plan, &covering, false);
    let (_, calm) = dual.on_reader(None);
    let clock = Arc::new(Stepping { origin: recording::Wall.now(), step: Duration::from_millis(1), calls: AtomicU32::new(0) });
    let deadline = clock.origin;
    let (_, hurried) = dual.on_reader(Some(Arc::clone(&clock) as Arc<dyn Clock>));
    let mut late = 0usize;
    for hour in hours_both_ways(dual.old.span) {
        let generation = Generation::new(1);
        let want = calm.answer(&asks(&calm, &picked, hour), &generation);
        let got = hurried.answer_by(&asks(&hurried, &picked, hour), &generation, Some(deadline));
        for (((_, instance, _), want), got) in picked.iter().zip(&want).zip(&got) {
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
fn a_year_wide_chart_window_folds_no_hour() {
    const HOURS: usize = 8_784;
    let air = &native_world::air_force::AIR_FORCE;
    let instance = air.instance(air.defaults());
    let registration = catalogue::dataset(air.name).expect("the air force series is registered");
    let covering = Covering::of(registration.inputs().iter().map(|input| input.table), 11);
    let plan = Plan::new(vec![RunPlan::new((0..HOURS).map(|_| HourPlan::recorded(Vec::new())).collect())]);
    let dual = dual_with(&plan, &covering, false, Box::new(recording_writer::NoForms), false);
    let span = dual.old.span;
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
    assert!(hour > edge, "the window holds an open bucket of {} hours", hour - edge + 1);
    let fed = after.hours_fed - before.hours_fed;
    assert_eq!(fed, 0, "the reader builds the {window}-hour window and its open bucket from change points");
    assert_eq!(after.batches - before.batches, 4, "the closed buckets and the open bucket are two batches each, whatever the window's width");
    let reference = dataset_fixtures::chart(&dual.old, registration, &instance, first, hour, shift);
    assert_eq!(same_window(&read, &reference, (first, hour, shift)), None);
}
#[test]
fn the_hours_of_a_recording_still_written_past_its_newest_command_packet_read_as_not_reached() {
    let plan = Plan::new(vec![RunPlan::new(vec![HourPlan::recorded(Vec::new()); 20])]);
    let first = plan.first_hour();
    let dual = dual_with(&plan, &Covering::none(), false, Box::new(recording_writer::NoForms), true);
    let mut records = (*dual.records).clone();
    let arrived = 10;
    records.controls = records.controls[..arrived].to_vec().into();
    let dual = Dual { records: Arc::new(records), ..dual };
    let (on, live) = dual.on_reader(None);
    assert!(on.reader().branches().runs.iter().any(|run| run.live), "the last run is still being written");
    for name in ["players.apm", "players.player-apm", "players.clock"] {
        let registration = catalogue::dataset(name).expect("a catalogued dataset");
        let instance = registration.descriptor().instance(registration.descriptor().defaults());
        let ask = |hour: i32| live.answer(&[Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(1)).remove(0);
        let through = first + i32::try_from(arrived).unwrap() - 1;
        assert!(ask(through).is_ok(), "{name}: an hour whose packets are in the file reads: {:?}", ask(through).err());
        assert_eq!(ask(through + 1).err(), Some(Refusal::Beyond { through }), "{name}: the first hour past the newest packet is not reached");
        assert_eq!(ask(first + 19).err(), Some(Refusal::Beyond { through }), "{name}: the newest hour, whose packets have not arrived, is not reached");
    }
}

const STOPS: &str = "the test's fold stops";

static STOPPING: LazyLock<Dataset> = LazyLock::new(|| {
    let factories = &dataset::factories::DATASET;
    Dataset { descriptor: factories.descriptor, inputs: factories.inputs, stored: factories.stored, seed: dataset::Seed::HourBefore, series: factories.series, open: |_, _| panic!("{STOPS}") }
});

fn stopping(name: &str) -> Option<Registration> {
    match name == dataset::factories::DATASET.descriptor.name {
        true => Some(Registration::Chain(LazyLock::force(&STOPPING))),
        false => catalogue::dataset(name),
    }
}

struct Followed {
    bytes: Arc<Vec<u8>>,
    tip: u64,
    first: i32,
}

const FOLLOWED_RUN: i32 = 60;
const FOLLOWED_GAP: i32 = 3;
const FOLLOWED_HOURS: i32 = 140;

fn followed_campaign(countries: u32) -> Followed {
    use replay_data::rows::{CountryFactoriesRow, TableId, TagHolderRow, TagNameRow};
    let first = dataset::testing::FIRST_DAY * 24;
    let tag = |slot: u32| format!("T{slot:03}").into_bytes();
    let mut writer = HourWriter::create(Vec::new(), settings(), Box::new(RecordedForms::new(Facts::default()))).expect("a recording in memory");
    for (run, start, end) in [(0u32, 0, FOLLOWED_RUN), (1, FOLLOWED_RUN + FOLLOWED_GAP, FOLLOWED_HOURS)] {
        let hour = first + start;
        let join = run.checked_sub(1).map(|parent| Join { parent: RunId(parent), hour, evidence: Evidence::Only, carried: false });
        let reason = if join.is_some() { StartReason::Load } else { StartReason::Start };
        let loaded = join.is_some().then_some(hour);
        let committed = join.is_some().then(|| RecordingFile::open(Arc::new(writer.sink().clone())).unwrap());
        writer.begin_run(RunId(run), 1, RunStart { first: hour, reason, join, candidates: Vec::new(), branch: Some(1), loaded }, committed.as_ref()).unwrap();
        replay_journal::synthetic::stores_at(hour, (end - start) as u32, |synthetic, ordinal| {
            let at = start + i32::try_from(ordinal).expect("an hour");
            let held = |slot: u32| !(slot == 5 && (at / 10) % 2 == 1);
            let holders: Vec<TagHolderRow> = (0..countries).filter(|&slot| held(slot)).map(|slot| TagHolderRow { number: slot, epoch: 0, slot, id: 1_000 + slot, tag: tag(slot) }).collect();
            let names: Vec<TagNameRow> = (0..countries).map(|slot| TagNameRow { number: slot, tag: tag(slot) }).collect();
            let moving = [at.rem_euclid(4) as u32, 4 + at.rem_euclid(3) as u32];
            let built = |slot: u32| !(slot == 6 && (at / 6) % 2 == 1);
            let factories: Vec<CountryFactoriesRow> = (0..countries)
                .filter(|&slot| built(slot))
                .map(|slot| CountryFactoriesRow { country: 1_000 + slot, military_total_raw: (i64::from(slot) + if moving.contains(&slot) { i64::from(at) } else { 0 }) * 100_000, ..Default::default() })
                .collect();
            dataset::testing::snapshot(synthetic, TableId::TagHolders, &holders);
            dataset::testing::snapshot(synthetic, TableId::TagNames, &names);
            dataset::testing::snapshot(synthetic, TableId::CountryFactories, &factories);
        }, |store, hour| writer.hour(store, hour).unwrap());
        writer.finish_run(&[]).unwrap();
    }
    Followed { bytes: Arc::new(writer.into_sink()), tip: 1, first }
}

impl Followed {
    fn on_reader(&self) -> (Arc<OnReader>, Live) {
        let file = Arc::clone(&self.bytes) as Arc<dyn ReadAt + Send + Sync>;
        let reader = Reader::open(file, Limits::ASSIGNED).expect("the reader opens the campaign");
        let line = reader.line(self.tip, &Choices::default()).expect("the line through the last run");
        let on = Arc::new(OnReader::new(reader, line, Facts::default()));
        let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);
        (on, live)
    }
}

fn followed_asks(live: &Live, hour: i32) -> Vec<Ask> {
    [dataset::countries::DATASET.descriptor, dataset::factories::DATASET.descriptor].into_iter().map(|descriptor| Ask { instance: descriptor.instance(descriptor.defaults()), at: live.at(hour), sort: None, rows: None }).collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Leg {
    Follow,
    Drag,
    Back,
    Gap,
    Branch,
    Stride,
    Far,
}

fn followed_route(first: i32) -> Vec<(i32, Leg)> {
    let mut route: Vec<(i32, Leg)> = (2..=40).map(|at| (first + at, Leg::Follow)).collect();
    route.extend([45, 50, 55].map(|at| (first + at, Leg::Drag)));
    route.extend((30..=54).rev().map(|at| (first + at, Leg::Back)));
    route.extend([25, 20].map(|at| (first + at, Leg::Drag)));
    route.extend((58..=62).map(|at| (first + at, Leg::Gap)));
    route.extend((63..=80).map(|at| (first + at, Leg::Branch)));
    route.extend([104, 128].map(|at| (first + at, Leg::Stride)));
    route.extend((130..=139).map(|at| (first + at, Leg::Far)));
    route.extend((10..=15).map(|at| (first + at, Leg::Far)));
    route
}

fn same_answer(kept: &Result<Answer, Refusal>, fresh: &Result<Answer, Refusal>) -> bool {
    match (kept, fresh) {
        (Ok(kept), Ok(fresh)) => *kept.state == *fresh.state && kept.standing == fresh.standing,
        (Err(kept), Err(fresh)) => kept == fresh,
        _ => false,
    }
}

#[test]
fn a_dataset_whose_read_stops_in_a_batch_leaves_every_other_answer_as_it_is_alone() {
    let mut runner = TestRunner::deterministic();
    let plan = plans().prop_map(recorded_whole).new_tree(&mut runner).expect("a generated plan").current();
    let dual = dual(&plan, 7, false);
    let (reader, line) = dual.reader(None);
    let live = Live::on_reader(Arc::new(OnReader::new(reader, line, dual.old.facts.clone())), stopping, catalogue::recorded_series);
    let listed: Vec<(Registration, Instance, Today)> = listed().into_iter().filter(|(_, _, how)| matches!(how, Today::Folded | Today::Hourly | Today::Named)).collect();
    assert!(listed.iter().any(|(registration, ..)| registration.name() == dataset::factories::DATASET.descriptor.name), "the dataset that stops is asked in the batch");
    let span = dual.old.span;
    let mut compared = 0usize;
    for hour in [span.first(), span.last()] {
        let generation = Generation::new(1);
        let together = live.answer(&asks(&live, &listed, hour), &generation);
        for ((registration, instance, _), together) in listed.iter().zip(&together) {
            let alone = live.answer(&[Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }], &generation).remove(0);
            if registration.name() == dataset::factories::DATASET.descriptor.name {
                assert!(matches!(together, Err(Refusal::Refused { detail, .. }) if detail.contains(STOPS)), "{instance} at hour {hour}: the read that stops is refused by name, for it alone: {:?}", together.as_ref().err());
            }
            assert!(same_answer(together, &alone), "{instance} at hour {hour}: in the batch {:?}, alone {:?}", together.as_ref().err(), alone.as_ref().err());
            compared += usize::from(together.is_ok());
        }
    }
    assert!(compared > 0, "answers that read were compared");
}

thread_local! {
    static PROBED: Seen<Option<[u8; 32]>> = const { Seen::new(None) };
}

static PROBING: LazyLock<Dataset> = LazyLock::new(|| {
    let factories = &dataset::factories::DATASET;
    Dataset {
        descriptor: factories.descriptor,
        inputs: factories.inputs,
        stored: factories.stored,
        seed: factories.seed,
        series: factories.series,
        open: |instance, facts| Box::new(Probed((dataset::factories::DATASET.open)(instance, facts))),
    }
});

struct Probed(Box<dyn dataset::fold::Fold>);

impl dataset::fold::Fold for Probed {
    fn hour(&mut self, at: &dataset::fold::Hour<'_>) {
        PROBED.set(engine_executable::executable_tables::current().map(|tables| tables.identity().sha256));
        self.0.hour(at);
    }

    fn gap(&mut self, reason: &str) {
        self.0.gap(reason);
    }

    fn gap_at(&mut self, hour: i32, reason: &str) {
        self.0.gap_at(hour, reason);
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.0.take(out)
    }

    fn settle(&mut self) -> bool {
        self.0.settle()
    }

    fn take_day(&mut self, out: &mut Vec<u8>) -> bool {
        self.0.take_day(out)
    }

    fn fault(&self) -> Option<&str> {
        self.0.fault()
    }

    fn series(&mut self) -> Option<&mut dataset::stream_out::SeriesOut> {
        self.0.series()
    }

    fn shown(&self) -> &State {
        self.0.shown()
    }

    fn state(&self) -> Arc<State> {
        self.0.state()
    }

    fn export(&self, out: &mut dyn FnMut(u128, &[u8])) -> bool {
        self.0.export(out)
    }

    fn import(&mut self, records: &[(u128, Vec<u8>)]) -> Result<(), String> {
        self.0.import(records)
    }

    fn changed(&mut self, out: &mut dyn FnMut(u128, Option<&[u8]>)) -> bool {
        self.0.changed(out)
    }

    fn keys(&self) -> Option<&dataset::keyed::Keyed> {
        self.0.keys()
    }

    fn keys_mut(&mut self) -> Option<&mut dataset::keyed::Keyed> {
        self.0.keys_mut()
    }
}

fn probing(name: &str) -> Option<Registration> {
    match name == dataset::factories::DATASET.descriptor.name {
        true => Some(Registration::Chain(LazyLock::force(&PROBING))),
        false => catalogue::dataset(name),
    }
}

fn facts_pack(root: &Path, sha256: [u8; 32]) -> Vec<u8> {
    use content_reader_layers::content::facts;
    use engine_executable::executable_tables::synthetic::Parts;
    let tables = Parts { identity: engine_executable::build::ExecutableIdentity { size: 1, sha256 }, ..Parts::empty() }.assemble();
    let files = [
        ("hoi4.exe", "test"),
        ("user/settings.txt", "language=l_english"),
        ("user/dlc_load.json", r#"{"enabled_mods":[],"disabled_dlcs":[]}"#),
        ("localisation/languages.yml", "\u{feff}l_english:\n l_english: \"English\"\n"),
    ];
    for (path, text) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("the folder is made");
        std::fs::write(path, text).expect("the file is written");
    }
    std::fs::create_dir_all(root.join("dlc")).expect("the folder is made");
    let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions { game_dir: root.to_owned(), user_dir: root.join("user"), cache_dir: root.join("cache"), dlc_order: Some(Vec::new()) }).expect("the test game is gathered");
    let identity = gathered.identity("test".into(), sha256, 1, "test".into(), [1; 32]).expect("an identity");
    let source = facts::Source { layers: &gathered.layers, withheld: Default::default(), loaded: Default::default() };
    facts::write(&source, &identity, Ok(engine_executable::executable_tables::recorded::encode(tables)), &root.join("cache"), &|| false, |_| Err("no equipment in the test game".to_owned())).expect("the facts are packed").0
}

#[test]
fn every_read_of_a_recording_runs_in_the_executable_tables_its_own_facts_hold() {
    let root = std::env::temp_dir().join(format!("reader-tables-{}", std::process::id()));
    let registration = catalogue::dataset(dataset::factories::DATASET.descriptor.name).expect("factories are registered");
    let covering = Covering::of(registration.inputs().iter().map(|input| input.table), 13);
    let plan = Plan::new(vec![RunPlan::new((0..4).map(|_| HourPlan::recorded(Vec::new())).collect())]);
    let opened: Vec<([u8; 32], Live)> = [[0xA1; 32], [0xB2; 32]]
        .into_iter()
        .enumerate()
        .map(|(at, sha256)| {
            let pack = facts_pack(&root.join(at.to_string()), sha256);
            let dual = dual_holding(&plan, &covering, false, Box::new(recording_writer::NoForms), false, Some(&pack));
            let (reader, line) = dual.reader(None);
            (sha256, Live::on_reader(Arc::new(OnReader::new(reader, line, dual.old.facts.clone())), probing, catalogue::recorded_series))
        })
        .collect();
    std::fs::remove_dir_all(&root).expect("the test game is removed");
    let factories = dataset::factories::DATASET.descriptor.instance(dataset::factories::DATASET.descriptor.defaults());
    let read = |live: &Live, back: i32| -> Option<[u8; 32]> {
        PROBED.set(None);
        let hour = live.reader().span().expect("recorded hours").last() - back;
        let answer = live.answer(&[Ask { instance: factories.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(1)).remove(0);
        assert!(answer.is_ok(), "factories read: {:?}", answer.err());
        PROBED.get()
    };
    for ((sha256, live), back) in opened.iter().map(|opened| (opened, 0)).chain(opened.iter().rev().map(|opened| (opened, 1))) {
        assert_eq!(read(live, back), Some(*sha256), "a read of the recording runs in the tables its own facts hold");
    }
    std::thread::scope(|scope| {
        let reads: Vec<_> = opened.iter().map(|(sha256, live)| (sha256, scope.spawn(|| read(live, 0)))).collect();
        for (sha256, held) in reads {
            assert_eq!(held.join().expect("the read finishes"), Some(*sha256), "two recordings read at once each run in their own tables");
        }
    });
    assert_eq!(engine_executable::executable_tables::current().map(|tables| tables.identity().sha256), None, "no recording's tables stay in scope after its reads");
}

fn spent(after: recorder_forms::back::Work, before: recorder_forms::back::Work) -> recorder_forms::back::Work {
    recorder_forms::back::Work {
        batches: after.batches - before.batches,
        tables_read: after.tables_read - before.tables_read,
        built: after.built - before.built,
        stepped: after.stepped - before.stepped,
        reused: after.reused - before.reused,
        hours_fed: after.hours_fed - before.hours_fed,
        keys_placed: after.keys_placed - before.keys_placed,
        cells_written: after.cells_written - before.cells_written,
        compared: after.compared - before.compared,
    }
}

fn lane_spent(after: recording::LaneWork, before: recording::LaneWork) -> recording::LaneWork {
    recording::LaneWork { moves: after.moves - before.moves, rebuilt: after.rebuilt - before.rebuilt, copied: after.copied - before.copied, applied: after.applied - before.applied }
}

#[test]
fn following_an_hour_places_and_writes_only_what_it_changed_and_answers_as_a_fresh_read_at_every_hour() {
    const SIZES: [u32; 2] = [16, 128];
    let mut followed: Vec<Vec<(Leg, recorder_forms::back::Work)>> = Vec::new();
    let mut lanes: Vec<Vec<(Leg, recording::LaneWork, u64)>> = Vec::new();
    let mut fresh_cells: Vec<u64> = Vec::new();
    for countries in SIZES {
        let campaign = followed_campaign(countries);
        let (on, live) = campaign.on_reader();
        let mut legs = Vec::new();
        let mut moved = Vec::new();
        for (hour, leg) in followed_route(campaign.first) {
            let before = on.counts().work;
            let lane_before = on.reader().lane_work();
            let kept = live.answer(&followed_asks(&live, hour), &Generation::new(1));
            let work = spent(on.counts().work, before);
            moved.push((leg, lane_spent(on.reader().lane_work(), lane_before), work.compared));
            let (fresh_on, fresh_live) = campaign.on_reader();
            let fresh = fresh_live.answer(&followed_asks(&fresh_live, hour), &Generation::new(1));
            for (kept, fresh) in kept.iter().zip(&fresh) {
                assert!(same_answer(kept, fresh), "{countries} countries, hour {hour} ({leg:?}): the kept answer is the fresh read's: {:?} against {:?}", kept.as_ref().err(), fresh.as_ref().err());
            }
            if leg == Leg::Follow && hour == campaign.first + 2 {
                fresh_cells.push(fresh_on.counts().work.cells_written);
            }
            legs.push((leg, work));
        }
        let follows: Vec<&recorder_forms::back::Work> = legs.iter().filter(|(leg, _)| *leg == Leg::Follow).skip(1).map(|(_, work)| work).collect();
        let (placed, written, compared) = follows.iter().fold((0, 0, 0), |(p, w, c), work| (p + work.keys_placed, w + work.cells_written, c + work.compared));
        println!(
            "FOLLOWED {countries} countries: {} followed hours, {} stepped, {} built; keys placed {placed}, cells written {written}, ordinals compared {compared}; a fresh read writes {} cells; kept bytes {}",
            follows.len(),
            follows.iter().map(|work| work.stepped).sum::<u64>(),
            follows.iter().map(|work| work.built).sum::<u64>(),
            fresh_cells.last().copied().unwrap_or(0),
            on.kept_bytes()
        );
        for leg in [Leg::Follow, Leg::Drag, Leg::Back, Leg::Gap, Leg::Branch, Leg::Stride, Leg::Far] {
            let held: Vec<&recorder_forms::back::Work> = legs.iter().filter(|(at, _)| *at == leg).map(|(_, work)| work).collect();
            let read: Vec<&recording::LaneWork> = moved.iter().filter(|(at, ..)| *at == leg).map(|(_, work, _)| work).collect();
            println!(
                "  {leg:?}: {} asks, {} stepped, {} built, keys placed {}, cells written {}, ordinals compared {}; lane moves {}, planes rebuilt {}, ordinals copied {}, changes applied {}",
                held.len(),
                held.iter().map(|work| work.stepped).sum::<u64>(),
                held.iter().map(|work| work.built).sum::<u64>(),
                held.iter().map(|work| work.keys_placed).sum::<u64>(),
                held.iter().map(|work| work.cells_written).sum::<u64>(),
                held.iter().map(|work| work.compared).sum::<u64>(),
                read.iter().map(|work| work.moves).sum::<u64>(),
                read.iter().map(|work| work.rebuilt).sum::<u64>(),
                read.iter().map(|work| work.copied).sum::<u64>(),
                read.iter().map(|work| work.applied).sum::<u64>()
            );
        }
        assert!(follows.iter().all(|work| work.built == 0 && work.stepped == 2 && work.batches == 0), "{countries} countries: every followed hour steps both datasets from the hour shown, rebuilds neither and runs no batch for the hour before");
        assert!(legs.iter().filter(|(leg, _)| *leg == Leg::Stride).all(|(_, work)| work.built == 0 && work.stepped == 2 && work.batches == 0), "{countries} countries: a stride of a day steps both datasets straight to the hour, which alone their reading depends on, reads no hour before and rebuilds neither");
        assert!(legs.iter().any(|(leg, work)| *leg == Leg::Back && work.stepped > 0), "{countries} countries: a drag back steps the kept datasets");
        assert!(legs.iter().any(|(leg, work)| *leg == Leg::Branch && work.built > 0), "{countries} countries: the first hour after a load is built fresh");
        followed.push(legs);
        lanes.push(moved);
    }
    let following = |moved: &[(Leg, recording::LaneWork, u64)]| -> Vec<(recording::LaneWork, u64)> { moved.iter().filter(|(leg, ..)| matches!(leg, Leg::Follow | Leg::Stride)).skip(1).map(|&(_, work, compared)| (work, compared)).collect() };
    let (small, large) = (following(&lanes[0]), following(&lanes[1]));
    let crossing = large.iter().filter(|(work, _)| work.rebuilt > 0).count();
    println!("FOLLOWED STEPS rebuilding a plane: {crossing} of {}", large.len());
    assert_eq!(crossing, 0, "epochs meet, so no followed hour or stride rebuilds a plane, across an epoch's first hour too");
    for (at, ((small, small_compared), (large, large_compared))) in small.iter().zip(&large).enumerate() {
        assert_eq!(
            (small.moves, small.rebuilt, small.copied, small.applied, *small_compared),
            (large.moves, 0, 0, large.applied, *large_compared),
            "followed step {at}: the reader moves and applies the same, rebuilds and copies no plane, and the step compares only the ordinals the lane moves touched, at {} and at {} countries, across an epoch's first hour too",
            SIZES[0],
            SIZES[1]
        );
    }
    let per_hour = |legs: &[(Leg, recorder_forms::back::Work)]| -> Vec<(u64, u64)> { legs.iter().filter(|(leg, _)| matches!(leg, Leg::Follow | Leg::Drag | Leg::Back | Leg::Stride)).skip(1).map(|(_, work)| (work.keys_placed, work.cells_written)).collect() };
    assert_eq!(per_hour(&followed[0]), per_hour(&followed[1]), "following, dragging and stepping back place and write the same keys and cells at {} and at {} countries: the work is what each hour changed, not the live keys", SIZES[0], SIZES[1]);
    assert!(per_hour(&followed[1]).iter().all(|&(placed, written)| placed <= 8 && written <= 80), "no followed hour places more than the rows born or gone nor writes more than their cells and the changed counts: {:?}", per_hour(&followed[1]));
    assert!(fresh_cells[1] >= 4 * fresh_cells[0] && fresh_cells[1] >= u64::from(SIZES[1]), "a fresh read writes every live key's cells, so it grows with the countries: {fresh_cells:?}");
}

#[test]
fn every_chart_views_marker_log_and_history_beside_its_chart_reads_through_the_reader() {
    let companions: Vec<(&'static views::View, Instance, Scope)> = catalogue::views()
        .filter(|view| matches!(view.program, views::Program::TimeChart(_)))
        .flat_map(|view| {
            view.beside().iter().filter_map(move |read| {
                let scope = match read.dataset.shape {
                    dataset::Shape::Log => Scope { trailing: None, px: 0, zoom: None, log: Some(LogAsk { offset: 0, limit: u32::MAX, filter: None, shallow: false, feed_kinds: None, sift: Default::default() }) },
                    dataset::Shape::History => Scope { trailing: None, px: 0, zoom: None, log: None },
                    dataset::Shape::Table | dataset::Shape::Series => return None,
                };
                Some((view, read.dataset.instance(read.dataset.defaults()), scope))
            })
        })
        .collect();
    assert!(companions.iter().any(|(_, instance, _)| instance.name() == "world.threat-events"), "the world tension charts read their threat events beside them");
    let mut runner = TestRunner::deterministic();
    let plan = plans().prop_map(recorded_whole).new_tree(&mut runner).expect("a generated plan").current();
    let dual = dual(&plan, 0, true);
    let (_, live) = dual.on_reader(None);
    let mut read = vec![0usize; companions.len()];
    for hour in hours_both_ways(dual.old.span).into_iter().step_by(7) {
        for ((view, instance, scope), read) in companions.iter().zip(&mut read) {
            match ask_window(&live, instance, scope, hour) {
                Ok(_) => *read += 1,
                Err(Refusal::Gap(_) | Refusal::Outside { .. } | Refusal::Beyond { .. }) => {}
                Err(other) => panic!("{} beside {}/{} at hour {hour} is refused through the reader: {other:?}", instance, view.kind, view.view),
            }
        }
    }
    for ((view, instance, _), read) in companions.iter().zip(&read) {
        assert!(*read > 0, "{} beside {}/{} was never read", instance, view.kind, view.view);
    }
}

#[test]
fn a_chain_table_charts_from_its_written_series_and_a_recording_without_it_refuses_as_not_up_to_date_until_built() {
    let plan = recorded_whole(plans().new_tree(&mut TestRunner::deterministic()).expect("a generated plan").current());
    let hour = plan.first_hour();
    let (_, written) = dual(&plan, 3, false).on_reader(None);
    let (_, older) = dual_with(&plan, &everything(3), false, Box::new(recording_writer::NoForms), false).on_reader(None);
    let charted: Vec<Instance> = listed().into_iter().filter(|(registration, _, _)| registration.chain() && registration.streams() == Some(Kind::Series) && matches!(back::route(*registration), Route::Rows)).map(|(_, instance, _)| instance).collect();
    assert!(charted.iter().any(|instance| instance.name() == dataset::catalogue::ARMY.name), "the army is charted from its series: {charted:?}");
    for instance in &charted {
        if let Err(refusal) = ask_window(&written, instance, &chart_scopes()[0], hour) {
            panic!("{instance} is refused a window on a recording the recorder wrote its series into: {refusal:?}");
        }
        let refusal = ask_window(&older, instance, &chart_scopes()[0], hour).err().unwrap_or_else(|| panic!("{instance} answered a window from a recording holding no series of it"));
        let Refusal::Refused { name, detail } = &refusal else { panic!("{instance} is refused by name: {refusal:?}") };
        assert_eq!(*name, back::NOT_CURRENT, "{instance}: {detail}");
    }
    for instance in [dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults()), dataset::catalogue::FACTORIES.instance(dataset::catalogue::FACTORIES.defaults())] {
        assert!(catalogue::dataset(instance.name()).is_some_and(Registration::chain), "{instance} is folded from the recording's tables");
        let refusal = ask_window(&older, &instance, &chart_scopes()[0], hour).err().expect("no window is read from a recording with no stored series");
        let Refusal::Refused { name, detail } = &refusal else { panic!("{instance} is refused by name: {refusal:?}") };
        assert_eq!(*name, back::NOT_CURRENT, "{instance}: {detail}");
        let Some(Found::NotUpToDate(kept)) = crate::live::refusal_found(refusal.clone()) else { panic!("{instance} reaches the widget as not up to date, not a failure") };
        let mut engine = crate::core::Engine::new();
        let source = engine.source(instance.clone(), Some(chart_scopes()[0].clone()));
        let clock = crate::cadence::Clock { position: 100.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        let request = engine.frame(&clock).requests.remove(0);
        assert!(engine.deliver(crate::core::Delivery { request, found: Found::NotUpToDate(kept.clone()) }).accepted());
        assert_eq!(engine.decide(source, false).body, widget_core::Body::NotUpToDate { reason: kept }, "{instance} waits for its lazy series form");
        assert!(engine.retry_not_up_to_date(source), "{instance} clears NotUpToDate when its form shard arrives");
        let retry_request = engine.frame(&clock).requests.remove(0);
        let ready = ask_window(&written, &instance, &chart_scopes()[0], hour).expect("series window reads once written");
        assert!(engine.deliver(crate::core::Delivery {
            request: retry_request,
            found: Found::Reading { shows: 100, quality: timeline::Quality::Exact, content: crate::core::Content::Window(ready.slice) },
        }).accepted());
        assert_eq!(engine.decide(source, false).body, widget_core::Body::Picture, "{instance} renders once retried after attachment");
    }
}

#[test]
fn a_dataset_this_recording_cannot_give_is_refused_plainly_never_as_a_failure_to_retry() {
    let plan = recorded_whole(plans().new_tree(&mut TestRunner::deterministic()).expect("a generated plan").current());
    let (_, live) = dual(&plan, 7, false).on_reader(None);
    let hour = plan.first_hour();
    for name in ["intelligence.decryption", "air.bombing"] {
        let registration = catalogue::dataset(name).unwrap_or_else(|| panic!("{name} is catalogued"));
        let instance = registration.descriptor().instance(registration.descriptor().defaults());
        let answer = live.answer(&[Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(1)).remove(0);
        assert!(answer.is_ok(), "{instance} is written by the recorder and read with its names resolved: {:?}", answer.err());
    }
    for name in ["intelligence.decryption", "air.bombing"] {
        let registration = catalogue::dataset(name).unwrap_or_else(|| panic!("{name} is catalogued"));
        let instance = registration.descriptor().instance(registration.descriptor().defaults());
        let refusal = crate::on_reader::refusal(back::unwritten(registration, "an older recorder wrote no form for this dataset"));
        let Some(Found::NotShown(kept)) = crate::live::refusal_found(refusal.clone()) else { panic!("{instance} reaches the widget as what the recording cannot show, not a failure: {refusal:?}") };
        let mut engine = crate::core::Engine::new();
        let source = engine.source(instance.clone(), None);
        let request = engine.frame(&crate::cadence::Clock { position: 100.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 }).requests.remove(0);
        assert!(engine.deliver(crate::core::Delivery { request, found: Found::NotShown(kept.clone()) }).accepted());
        assert_eq!(engine.decide(source, false).body, widget_core::Body::NotShown { detail: kept }, "{instance} says plainly what the recording cannot show");
    }
    let registration = catalogue::dataset("air.bombing").expect("air.bombing is catalogued");
    let instance = registration.descriptor().instance(registration.descriptor().defaults());
    let damaged = Arc::<str>::from("air.bombing's form does not read back: BadText");
    let stale = recorder_forms::back::refused(recorder_forms::back::NOT_CURRENT, recorder_forms::back::NOT_UPDATED.to_owned());
    for (refusal, face) in [
        (crate::on_reader::refusal(stale), widget_core::Body::NotUpToDate { reason: recorder_forms::back::NOT_UPDATED.to_owned() }),
        (Refusal::Refused { name: "damaged", detail: Arc::clone(&damaged) }, widget_core::Body::Failed { failure: widget_data::body::Failure { reason: None, detail: damaged.to_string() }, retry: widget_data::body::Retry::Local }),
    ] {
        let found = crate::live::refusal_found(refusal.clone()).unwrap_or_else(|| panic!("{refusal:?} reaches the widget"));
        let mut engine = crate::core::Engine::new();
        let source = engine.source(instance.clone(), None);
        let clock = crate::cadence::Clock { position: 100.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
        let request = engine.frame(&clock).requests.remove(0);
        assert!(engine.deliver(crate::core::Delivery { request, found }).accepted());
        let decided = engine.decide(source, false);
        assert_eq!(decided.body, face, "analytics this version has not prepared are the app's own state, and a read that fails keeps its internal message behind Details");
        if matches!(face, widget_core::Body::NotUpToDate { .. }) {
            assert_eq!(decided.chip, widget_core::TimeChip::Live { playing: false }, "a stale tile keeps its resting time chip instead of saying Reading");
        }
        let retried = engine.retry_not_up_to_date(source);
        assert_eq!(retried, matches!(face, widget_core::Body::NotUpToDate { .. }), "retry_not_up_to_date clears only NotUpToDate answers");
        if retried {
            assert!(!engine.frame(&clock).requests.is_empty(), "cleared NotUpToDate source re-asks on the next frame");
        }
    }
}


#[test]
fn a_named_form_read_hour_after_hour_reads_as_each_hour_reads_alone() {
    let registration = catalogue::dataset("production.losses").expect("production.losses is registered");
    let instance = registration.descriptor().instance(registration.descriptor().defaults());
    let covering = Covering::of(registration.inputs().iter().map(|input| input.table), 7);
    let plan = Plan::new(vec![RunPlan::new((0..96).map(|_| HourPlan::recorded(Vec::new())).collect())]);
    let dual = dual_covering(&plan, &covering, false);
    let span = dual.old.span;
    let (_, stepped) = dual.on_reader(None);
    let mut read = 0usize;
    for hour in span.first()..=span.last() {
        let ask = |live: &Live| vec![Ask { instance: instance.clone(), at: live.at(hour), sort: None, rows: None }];
        let got = stepped.answer(&ask(&stepped), &Generation::new(1)).remove(0);
        let (_, alone) = dual.on_reader(None);
        let want = alone.answer(&ask(&alone), &Generation::new(1)).remove(0);
        match (&got, &want) {
            (Ok(got), Ok(want)) => {
                assert_eq!(*got.state, *want.state, "hour {hour}: read after the hour before, the form reads as it reads alone");
                read += 1;
            }
            (got, want) => assert_eq!(got.as_ref().err(), want.as_ref().err(), "hour {hour}: read after the hour before, the form answers as it answers alone"),
        }
    }
    assert!(read > 48, "the form reads at most hours, so stepping was exercised: {read}");
}

#[test]
fn cache_accounting_charges_output_and_indexes_enforces_hard_bounds_and_releases_on_switch() {
    use std::sync::atomic::AtomicBool;

    struct DummyScripted {
        released: Arc<AtomicBool>,
    }
    impl dataset::ScriptedSource for DummyScripted {
        fn expand(&self, _: dataset::Scope<'_>, _: i32, _: &str, text: &str) -> Result<String, String> {
            Ok(text.to_owned())
        }
        fn cache_bytes(&self) -> usize {
            if self.released.load(Counted::Relaxed) { 0 } else { 4096 }
        }
        fn release_caches(&self) {
            self.released.store(true, Counted::Relaxed);
        }
    }

    let released = Arc::new(AtomicBool::new(false));
    let registration = catalogue::dataset("production.losses").expect("production.losses");
    let form_instance = registration.descriptor().instance(registration.descriptor().defaults());
    let factories = catalogue::dataset(dataset::factories::DATASET.descriptor.name).expect("factories");
    let followed_instance = factories.descriptor().instance(factories.descriptor().defaults());
    let plan = Plan::new(vec![RunPlan::new((0..8).map(|_| HourPlan::recorded(Vec::new())).collect())]);
    let dual = dual(&plan, 11, false);
    let (reader, line) = dual.reader(None);
    let mut facts = dual.old.facts.clone();
    facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(DummyScripted { released: Arc::clone(&released) })));
    let on = Arc::new(OnReader::new(reader, line, facts));
    let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);
    let hour = dual.old.span.first();

    let answers = live.answer(
        &[
            Ask { instance: form_instance, at: live.at(hour), sort: None, rows: None },
            Ask { instance: followed_instance, at: live.at(hour), sort: None, rows: None },
        ],
        &Generation::new(1),
    );
    assert!(answers.iter().all(Result::is_ok), "both reads succeed: {:?}", answers.iter().map(|r| r.as_ref().err()).collect::<Vec<_>>());

    let mem = live.memory();
    assert!(mem.formed_count >= 1 && mem.formed_bytes > 0, "formed cache charges retained state and form cache indexes: {mem:?}");
    assert!(mem.followed_bytes > 0, "followed cache charges store and folded output state: {mem:?}");
    assert_eq!(mem.scripted_bytes, 4096, "scripted cache bytes are reported in LiveMemory");
    assert!(mem.followed_bytes <= super::FOLLOWED_BYTES, "followed cache respects hard budget");
    assert!(mem.formed_bytes <= super::FORMED_BYTES + super::FORMED_CACHE_BYTES, "formed cache respects hard budget");

    live.release_inactive_caches();
    let after = live.memory();
    assert_eq!(after.followed_bytes, 0, "release_inactive_caches drops followed cache");
    assert_eq!(after.formed_count, 0, "release_inactive_caches drops formed cache");
    assert_eq!(after.formed_bytes, 0, "release_inactive_caches zeroes formed bytes");
    assert_eq!(after.scripted_bytes, 0, "release_inactive_caches clears scripted caches");
    assert!(released.load(Counted::Relaxed), "scripted.release_caches was called");
}

fn write_synthetic_recording(source: &dataset::testing::Recording, facts: &Facts, hours: i32) -> Arc<dyn ReadAt + Send + Sync> {
    let mut writer = HourWriter::create(Vec::new(), settings(), Box::new(RecordedForms::new(facts.clone()))).expect("writer");
    writer
        .begin_run(
            RunId(0),
            1,
            RunStart { first: 0, reason: StartReason::Start, join: None, candidates: Vec::new(), branch: Some(1), loaded: None },
            None,
        )
        .expect("begin_run");
    let mut cursor = source.cursor(0, &[]);
    for hour in 0..hours {
        cursor.at(hour, hour == 0);
        writer.hour(cursor.store(), hour).expect("hour");
    }
    writer.finish_run(&[]).expect("finish_run");
    Arc::new(writer.into_sink())
}

#[test]
fn oversized_pure_followed_and_formed_reuse_weak_state_on_quiet_hours() {
    use dataset::definitions::{self, DefinitionSource, Definitions, Hasher, TokenOf};
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{
        CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, TableId as Raw, TagNameRow, VariantDefinitionRow,
        VariantDesignState, VariantStatEntry, VariantStatsRow,
    };

    struct StatDefs;
    impl DefinitionSource for StatDefs {
        fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<definitions::Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> { Ok(None) }
        fn event(&self, _: &str) -> Result<Option<definitions::Event>, String> { Ok(None) }
        fn equipment_stat(&self, index: u32) -> Result<Option<definitions::EquipmentStat>, String> {
            Ok((index < 16).then(|| definitions::EquipmentStat {
                keyword: format!("stat_{index}"),
                label_key: format!("STAT_{index}"),
                higher_is_better: true,
            }))
        }
        fn digest(&self, hash: &mut Hasher) { hash.update(b"b1-stats"); }
    }

    let source = recording_runs(&[(0, 3)], |synthetic, _, hour| {
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, Raw::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        snapshot(synthetic, Raw::CountryAppearance, &[CountryAppearanceRow { country: 100, ..Default::default() }]);
        snapshot(synthetic, Raw::LexicalTokens, &[LexicalTokenRow { token: 1, literal: b"rifle_1".to_vec() }]);
        let val = if hour < 2 { 100_000 } else { 200_000 };
        snapshot(
            synthetic,
            Raw::VariantDefinitions,
            &[VariantDefinitionRow {
                id: 500,
                equipment_token: 1,
                archetype_token: 1,
                creator_link: 100,
                display_name: b"Rifle Mk1".to_vec(),
                design: replay_data::rows::Recorded::Value(Arc::new(VariantDesignState {
                    stat_cache: vec![VariantStatEntry { index: 3, value: val }],
                    ..Default::default()
                })),
                ..Default::default()
            }],
        );
        snapshot(
            synthetic,
            Raw::VariantStats,
            &[VariantStatsRow { variant: 500, values: [Some(val); 10], ..Default::default() }],
        );
    });

    let mut facts = Facts::default();
    facts.definitions = Arc::new(Definitions::with_source(Arc::new(StatDefs)));
    let bytes = write_synthetic_recording(&source, &facts, 3);

    let design_stats_reg = catalogue::dataset("production.design-stats").expect("design-stats");
    let design_stats_inst = design_stats_reg.descriptor().instance(design_stats_reg.descriptor().defaults());
    let losses_reg = catalogue::dataset("production.losses").expect("production.losses");
    let losses_inst = losses_reg.descriptor().instance(losses_reg.descriptor().defaults());
    let countries_reg = catalogue::dataset(dataset::countries::DATASET.descriptor.name).expect("countries");
    let countries_inst = countries_reg.descriptor().instance(countries_reg.descriptor().defaults());

    let reader = Reader::open_with(Arc::clone(&bytes), Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let line = reader.line(0, &Choices::default()).expect("line");
    let on = Arc::new(OnReader::new(reader, line, facts.clone()));
    on.set_caps_for_test(1, 1, 1);
    let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);

    let cold_read = |inst: &Instance, hour: i32| -> Arc<State> {
        let r = Reader::open_with(Arc::clone(&bytes), Limits::ASSIGNED, recording::Threads::Inline).expect("cold reader");
        let l = r.line(0, &Choices::default()).expect("cold line");
        let cold_on = Arc::new(OnReader::new(r, l, facts.clone()));
        let cold_live = Live::on_reader(cold_on, catalogue::dataset, catalogue::recorded_series);
        cold_live
            .answer(&[Ask { instance: inst.clone(), at: cold_live.at(hour), sort: None, rows: None }], &Generation::new(1))
            .remove(0)
            .expect("cold ok")
            .state
    };

    let ans0 = live.answer(
        &[
            Ask { instance: design_stats_inst.clone(), at: live.at(0), sort: None, rows: None },
            Ask { instance: losses_inst.clone(), at: live.at(0), sort: None, rows: None },
            Ask { instance: countries_inst.clone(), at: live.at(0), sort: None, rows: None },
        ],
        &Generation::new(1),
    );
    let stats0 = ans0[0].as_ref().expect("stats0").state.clone();
    let losses0 = ans0[1].as_ref().expect("losses0").state.clone();
    let _countries0 = ans0[2].as_ref().expect("countries0").state.clone();
    assert_eq!(live.memory().followed_bytes, 0, "oversized followed entry is not retained strongly");
    assert_eq!(live.memory().formed_bytes, 0, "oversized formed entry is not retained strongly");
    assert_eq!(*stats0, *cold_read(&design_stats_inst, 0));
    assert_eq!(*losses0, *cold_read(&losses_inst, 0));

    let before = on.counts();
    let ans1 = live.answer(
        &[
            Ask { instance: design_stats_inst.clone(), at: live.at(1), sort: None, rows: None },
            Ask { instance: losses_inst.clone(), at: live.at(1), sort: None, rows: None },
            Ask { instance: countries_inst, at: live.at(1), sort: None, rows: None },
        ],
        &Generation::new(2),
    );
    let after = on.counts();
    let stats1 = ans1[0].as_ref().expect("stats1").state.clone();
    let losses1 = ans1[1].as_ref().expect("losses1").state.clone();
    assert!(Arc::ptr_eq(&stats0, &stats1), "oversized pure DesignStats must reuse live displayed Arc on quiet hour");
    assert!(Arc::ptr_eq(&losses0, &losses1), "oversized formed table must reuse live displayed Arc on quiet hour");
    assert_eq!(after.work.built, before.work.built, "quiet hour over limit must not rebuild DesignStats");
    assert_eq!(after.hours_fed, before.hours_fed, "quiet hour over limit must not feed DesignStats");
    assert_eq!(*stats1, *cold_read(&design_stats_inst, 1));
    assert_eq!(*losses1, *cold_read(&losses_inst, 1));

    let ans2 = live.answer(
        &[Ask { instance: design_stats_inst.clone(), at: live.at(2), sort: None, rows: None }],
        &Generation::new(3),
    );
    let stats2 = ans2[0].as_ref().expect("stats2").state.clone();
    assert!(!Arc::ptr_eq(&stats1, &stats2), "changed input column must invalidate weak followed state and rebuild");
    assert_eq!(*stats2, *cold_read(&design_stats_inst, 2));
}

#[test]
fn cache_caps_evict_aggregate_entries_and_skip_oversized() {
    let mut indexed = widget_core::model::Table::new(vec![widget_core::model::Column::new("v", "V")]);
    for i in 0..200 {
        indexed.push(widget_core::model::RowKey::new(format!("row_{i}")), vec![Cell::Int(i)]).unwrap();
    }
    let with_index = indexed.memory_bytes();
    indexed.clear_index();
    let without_index = indexed.memory_bytes();
    assert!(with_index > without_index + 4_000, "Table::memory_bytes must charge its row-key index ({with_index} vs {without_index})");

    let plan = Plan::new(vec![RunPlan::new((0..4).map(|_| HourPlan::recorded(Vec::new())).collect())]);
    let dual = dual(&plan, 19, false);
    let (reader, line) = dual.reader(None);
    let on = Arc::new(OnReader::new(reader, line, dual.old.facts.clone()));
    let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);
    let hour = dual.old.span.first();

    let f1 = catalogue::dataset(dataset::factories::DATASET.descriptor.name).unwrap();
    let f2 = catalogue::dataset(dataset::army::DATASET.descriptor.name).unwrap();
    let i1 = f1.descriptor().instance(f1.descriptor().defaults());
    let i2 = f2.descriptor().instance(f2.descriptor().defaults());
    let form1 = catalogue::dataset("production.losses").unwrap();
    let form2 = catalogue::dataset("production.spending").unwrap();
    let fi1 = form1.descriptor().instance(form1.descriptor().defaults());
    let fi2 = form2.descriptor().instance(form2.descriptor().defaults());

    let r1 = live.answer(&[Ask { instance: i1.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(1));
    assert!(r1[0].is_ok());
    let b_f1 = live.memory().followed_bytes;
    live.release_inactive_caches();

    let r2 = live.answer(&[Ask { instance: i2.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(2));
    assert!(r2[0].is_ok());
    let b_f2 = live.memory().followed_bytes;
    live.release_inactive_caches();

    let rf1 = live.answer(&[Ask { instance: fi1.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(3));
    assert!(rf1[0].is_ok());
    let b_form1 = live.memory().formed_bytes;
    live.release_inactive_caches();

    let rf2 = live.answer(&[Ask { instance: fi2.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(4));
    assert!(rf2[0].is_ok());
    let b_form2 = live.memory().formed_bytes;
    live.release_inactive_caches();

    let followed_cap = b_f1.max(b_f2) + 64;
    let formed_cap = b_form1.max(b_form2) + 64;
    assert!(b_f1 + b_f2 > followed_cap, "pair of followed entries must exceed aggregate cap");
    assert!(b_form1 + b_form2 > formed_cap, "pair of formed entries must exceed aggregate cap");
    on.set_caps_for_test(followed_cap, formed_cap, formed_cap);

    let batch = live.answer(
        &[
            Ask { instance: i1, at: live.at(hour), sort: None, rows: None },
            Ask { instance: i2, at: live.at(hour), sort: None, rows: None },
            Ask { instance: fi1, at: live.at(hour), sort: None, rows: None },
            Ask { instance: fi2, at: live.at(hour), sort: None, rows: None },
        ],
        &Generation::new(5),
    );
    assert!(batch.iter().all(Result::is_ok), "all in-flight answers succeed even when aggregate eviction fires");
    let mem = live.memory();
    assert!(mem.followed_bytes <= followed_cap, "followed aggregate bytes {} exceeded cap {}", mem.followed_bytes, followed_cap);
    assert!(mem.formed_bytes <= formed_cap + formed_cap, "formed aggregate bytes {} exceeded cap", mem.formed_bytes);
    assert_eq!(mem.formed_count, 1, "one formed entry evicted so aggregate stays within formed_cap");
}

#[test]
fn unchanged_varying_form_re_evaluates_scripted_text_across_hours_with_and_without_cache() {
    use dataset::definitions::{self, DefinitionSource, Definitions, Hasher, TokenOf};
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{ActiveIdeaRow, CharacterRow, CountryAppearanceRow, HiredAdvisorRow, LexicalTokenRow, TableId as Raw, TagNameRow};

    struct IdeaDefs;
    impl DefinitionSource for IdeaDefs {
        fn idea(&self, token: &str) -> Result<Option<definitions::Idea>, String> {
            (token == "idea_dyn").then(|| definitions::Idea { name_key: Some("IDEA_DYN_NAME".to_owned()), law: false, slot: "laws".to_owned() }).map(Ok).transpose()
        }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<definitions::Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> { Ok(None) }
        fn event(&self, _: &str) -> Result<Option<definitions::Event>, String> { Ok(None) }
        fn digest(&self, hash: &mut Hasher) { hash.update(b"n1-idea-dyn"); }
    }
    struct DynNames;
    impl dataset::NameSource for DynNames {
        fn lookup(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
            (key == "IDEA_DYN_NAME").then(|| "[GetDyn]".to_owned())
        }
        fn digest(&self, hash: &mut Hasher) { hash.update(b"n1-dyn-names"); }
    }
    struct HourScripted;
    impl dataset::ScriptedSource for HourScripted {
        fn expand(&self, _: dataset::Scope<'_>, hour: i32, _: &str, text: &str) -> Result<String, String> {
            Ok(text.replace("[GetDyn]", if hour == 0 { "Early Idea" } else { "Late Idea" }))
        }
    }

    let source = recording_runs(&[(0, 2)], |synthetic, _, _| {
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, Raw::ActiveIdeas, &[ActiveIdeaRow { country: 100, ordinal: 0, token: b"idea_dyn".to_vec() }]);
        snapshot::<HiredAdvisorRow>(synthetic, Raw::HiredAdvisors, &[]);
        snapshot(synthetic, Raw::CountryAppearance, &[CountryAppearanceRow { country: 100, ..Default::default() }]);
        snapshot::<CharacterRow>(synthetic, Raw::Characters, &[]);
        snapshot::<LexicalTokenRow>(synthetic, Raw::LexicalTokens, &[]);
    });

    let mut facts = Facts::default();
    facts.names = Arc::new(dataset::Names::with_source(Arc::new(DynNames)));
    facts.definitions = Arc::new(Definitions::with_source(Arc::new(IdeaDefs)));
    facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(HourScripted)));
    let bytes = write_synthetic_recording(&source, &facts, 2);
    let reg = catalogue::dataset("politics.active-ideas").expect("active-ideas");
    let inst = reg.descriptor().instance(reg.descriptor().defaults());

    for cache_cap in [super::FORMED_CACHE_BYTES, 0] {
        let reader = Reader::open_with(Arc::clone(&bytes), Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
        let line = reader.line(0, &Choices::default()).expect("line");
        let on = Arc::new(OnReader::new(reader, line, facts.clone()));
        on.set_caps_for_test(super::FOLLOWED_BYTES, super::FORMED_BYTES, cache_cap);
        let live = Live::on_reader(on, catalogue::dataset, catalogue::recorded_series);

        let a0 = live.answer(&[Ask { instance: inst.clone(), at: live.at(0), sort: None, rows: None }], &Generation::new(1)).remove(0).expect("h0");
        let name_col = a0.state.table.column("name").expect("name col");
        assert_eq!(a0.state.table.rows()[0].cells[name_col], Cell::Text(TextValue::Known(widget_core::Text::new("Early Idea").unwrap())));

        let a1 = live.answer(&[Ask { instance: inst.clone(), at: live.at(1), sort: None, rows: None }], &Generation::new(2)).remove(0).expect("h1");
        assert_eq!(
            a1.state.table.rows()[0].cells[name_col],
            Cell::Text(TextValue::Known(widget_core::Text::new("Late Idea").unwrap())),
            "unchanged stored form with varying rows must re-evaluate across hours (cache_cap={cache_cap})"
        );
    }
}

#[test]
fn production_lines_updates_scripted_organisation_name_across_year_like_designs() {
    use dataset::definitions::{self, DefinitionSource, Definitions, Hasher, TokenOf};
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{
        CountryAppearanceRow, CountryLinkRow, IndustrialOrganisationRow, LexicalTokenRow, ProductionLineOutputRow,
        ProductionLineRow, TableId as Raw, TagNameRow, VariantDefinitionRow, VariantStatsRow,
    };

    struct LineDefs;
    impl DefinitionSource for LineDefs {
        fn idea(&self, _: &str) -> Result<Option<definitions::Idea>, String> { Ok(None) }
        fn idea_category(&self, _: &str) -> Result<Option<String>, String> { Ok(None) }
        fn decision(&self, _: &str) -> Result<Option<definitions::Decision>, String> { Ok(None) }
        fn focus(&self, _: &str) -> Result<Option<definitions::Focus>, String> { Ok(None) }
        fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> { Ok(None) }
        fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<definitions::Goal>, String> { Ok(None) }
        fn leader_trait(&self, _: u32) -> Result<Option<definitions::LeaderTrait>, String> { Ok(None) }
        fn operation(&self, _: &str) -> Result<Option<definitions::Operation>, String> { Ok(None) }
        fn event(&self, _: &str) -> Result<Option<definitions::Event>, String> { Ok(None) }
        fn digest(&self, hash: &mut Hasher) { hash.update(b"n2-lines"); }
    }
    struct OrgNames;
    impl dataset::NameSource for OrgNames {
        fn lookup(&self, key: &str) -> Result<Option<String>, String> {
            Ok((key == "rifle_1").then(|| "Rifle".to_owned()))
        }
        fn scripted(&self, key: &str, _: &[(&str, dataset::Arg<'_>)]) -> Option<String> {
            (key == "MIO_FOUNDRY").then(|| "Foundry [GetYear]".to_owned())
        }
        fn digest(&self, hash: &mut Hasher) { hash.update(b"n2-org-names"); }
    }
    struct YearScripted;
    impl dataset::ScriptedSource for YearScripted {
        fn expand(&self, _: dataset::Scope<'_>, hour: i32, _: &str, text: &str) -> Result<String, String> {
            let year = if hour == 0 { "1936" } else { "1937" };
            Ok(text.replace("[GetYear]", year))
        }
    }

    let source = recording_runs(&[(0, 2)], |synthetic, _, hour| {
        snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
        snapshot(synthetic, Raw::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
        snapshot(synthetic, Raw::CountryAppearance, &[CountryAppearanceRow { country: 100, ..Default::default() }]);
        snapshot(
            synthetic,
            Raw::LexicalTokens,
            &[
                LexicalTokenRow { token: 1, literal: b"rifle_1".to_vec() },
                LexicalTokenRow { token: 2, literal: b"mio_foundry_tok".to_vec() },
            ],
        );
        snapshot(
            synthetic,
            Raw::IndustrialOrganisations,
            &[IndustrialOrganisationRow {
                organisation: 77,
                country: 100,
                owner: 100,
                token: 2,
                name: b"MIO_FOUNDRY".to_vec(),
                ..Default::default()
            }],
        );
        snapshot(
            synthetic,
            Raw::VariantDefinitions,
            &[VariantDefinitionRow {
                id: 500,
                equipment_token: 1,
                archetype_token: 1,
                creator_link: 100,
                display_name: b"Rifle Mk1".to_vec(),
                ..Default::default()
            }],
        );
        snapshot(synthetic, Raw::VariantStats, &[VariantStatsRow { variant: 500, organisation: 77, ..Default::default() }]);
        snapshot(
            synthetic,
            Raw::ProductionLines,
            &[ProductionLineRow {
                handle: 9,
                country: 100,
                variant: 500,
                mio: 77,
                active_factories: 3 + hour as i32,
                requested_factories: 5,
                max_factories: 15,
                cost_raw: 100_000,
                speed_raw: 100_000,
                efficiency_raw: 32768,
                priority: 0,
                ..Default::default()
            }],
        );
        snapshot(
            synthetic,
            Raw::ProductionLineOutput,
            &[ProductionLineOutputRow {
                line: 9,
                country: 100,
                variant: 500,
                mio: 77,
                units: 10 + i64::from(hour),
                since_hour: 0,
                observed_since_creation: true,
                ended: false,
                exact: true,
                ..Default::default()
            }],
        );
    });

    let mut facts = Facts::default();
    facts.names = Arc::new(dataset::Names::with_source(Arc::new(OrgNames)));
    facts.definitions = Arc::new(Definitions::with_source(Arc::new(LineDefs)));
    facts.scripted = Arc::new(dataset::Scripted::with_source(Arc::new(YearScripted)));
    let bytes = write_synthetic_recording(&source, &facts, 2);

    let lines_reg = catalogue::dataset("production.lines").expect("production.lines");
    let lines_inst = lines_reg.descriptor().instance(lines_reg.descriptor().defaults());
    let designs_reg = catalogue::dataset("production.designs").expect("production.designs");
    let designs_inst = designs_reg.descriptor().instance(designs_reg.descriptor().defaults());

    let reader = Reader::open_with(Arc::clone(&bytes), Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let line = reader.line(0, &Choices::default()).expect("line");
    let live = Live::on_reader(Arc::new(OnReader::new(reader, line, facts.clone())), catalogue::dataset, catalogue::recorded_series);

    let a0 = live.answer(
        &[
            Ask { instance: lines_inst.clone(), at: live.at(0), sort: None, rows: None },
            Ask { instance: designs_inst.clone(), at: live.at(0), sort: None, rows: None },
        ],
        &Generation::new(1),
    );
    let l0 = a0[0].as_ref().expect("lines0").state.clone();
    let d0 = a0[1].as_ref().expect("designs0").state.clone();
    let l_mio = l0.table.column("mio").expect("lines mio col");
    let d_mio = d0.table.column("mio").expect("designs mio col");
    assert_eq!(l0.table.rows()[0].cells[l_mio], Cell::Text(TextValue::Known(widget_core::Text::new("Foundry 1936").unwrap())));
    assert_eq!(d0.table.rows()[0].cells[d_mio], Cell::Text(TextValue::Known(widget_core::Text::new("Foundry 1936").unwrap())));

    let a1 = live.answer(
        &[
            Ask { instance: lines_inst.clone(), at: live.at(1), sort: None, rows: None },
            Ask { instance: designs_inst.clone(), at: live.at(1), sort: None, rows: None },
        ],
        &Generation::new(2),
    );
    let l1 = a1[0].as_ref().expect("lines1").state.clone();
    let d1 = a1[1].as_ref().expect("designs1").state.clone();
    assert_eq!(l1.table.rows()[0].cells[l_mio], Cell::Text(TextValue::Known(widget_core::Text::new("Foundry 1937").unwrap())));
    assert_eq!(d1.table.rows()[0].cells[d_mio], Cell::Text(TextValue::Known(widget_core::Text::new("Foundry 1937").unwrap())));

    let cold_reader = Reader::open_with(Arc::clone(&bytes), Limits::ASSIGNED, recording::Threads::Inline).expect("cold reader");
    let cold_line = cold_reader.line(0, &Choices::default()).expect("cold line");
    let cold_live = Live::on_reader(Arc::new(OnReader::new(cold_reader, cold_line, facts)), catalogue::dataset, catalogue::recorded_series);
    let cold1 = cold_live.answer(
        &[
            Ask { instance: lines_inst, at: cold_live.at(1), sort: None, rows: None },
            Ask { instance: designs_inst, at: cold_live.at(1), sort: None, rows: None },
        ],
        &Generation::new(1),
    );
    assert_eq!(*l1, *cold1[0].as_ref().expect("cold lines1").state);
    assert_eq!(*d1, *cold1[1].as_ref().expect("cold designs1").state);
}

#[test]
fn playback_hour_and_scrub_table_reads_and_quiet_hour_rebuilds_stay_within_work_budget() {
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{
        CountryAppearanceRow, CountryFactoriesRow, CountryLinkRow, TableId as Raw, TagHolderRow, TagNameRow,
    };
    let source = recording_runs(&[(0, 30)], |synthetic, _, hour| {
        let count = 64u32;
        let tag_names: Vec<TagNameRow> = (0..count).map(|c| TagNameRow { number: c, tag: format!("C{c:02}").into_bytes() }).collect();
        let holders: Vec<TagHolderRow> = (0..count).map(|c| holder(&format!("C{c:02}"), c, c, 100 + c)).collect();
        let links: Vec<CountryLinkRow> = (0..count).map(|c| CountryLinkRow { id: 100 + c, canonical_slot: c }).collect();
        let appearances: Vec<CountryAppearanceRow> = (0..count).map(|c| CountryAppearanceRow { country: 100 + c, ..Default::default() }).collect();
        let factories: Vec<CountryFactoriesRow> = (0..count)
            .map(|c| {
                let extra = if hour >= 10 && c == 0 { 3 } else { 0 };
                CountryFactoriesRow {
                    country: 100 + c,
                    civilian_total_raw: (10 + i64::from(c) + extra) * 100_000,
                    military_total_raw: (5 + i64::from(c)) * 100_000,
                    ..Default::default()
                }
            })
            .collect();
        snapshot(synthetic, Raw::TagNames, &tag_names);
        snapshot(synthetic, Raw::TagHolders, &holders);
        snapshot(synthetic, Raw::CountryLinks, &links);
        snapshot(synthetic, Raw::CountryAppearance, &appearances);
        snapshot(synthetic, Raw::CountryFactories, &factories);
    });
    let facts = Facts::default();
    let bytes = write_synthetic_recording(&source, &facts, 30);
    let reader = Reader::open_with(bytes, Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
    let line = reader.line(0, &Choices::default()).expect("line");
    let on = Arc::new(OnReader::new(reader, line, facts));
    let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);

    let fac_reg = catalogue::dataset(dataset::factories::DATASET.descriptor.name).unwrap();
    let countries_reg = catalogue::dataset(dataset::countries::DATASET.descriptor.name).unwrap();
    let fac_inst = fac_reg.descriptor().instance(fac_reg.descriptor().defaults());
    let countries_inst = countries_reg.descriptor().instance(countries_reg.descriptor().defaults());
    let asks = |hour: i32| {
        [
            Ask { instance: fac_inst.clone(), at: live.at(hour), sort: None, rows: None },
            Ask { instance: countries_inst.clone(), at: live.at(hour), sort: None, rows: None },
        ]
    };

    let mut distinct_inputs: Vec<usize> = fac_reg.inputs().iter().chain(countries_reg.inputs()).map(|i| i.table.index()).collect();
    distinct_inputs.sort_unstable();
    distinct_inputs.dedup();
    let max_tables_per_hour = distinct_inputs.len() as u64;

    let first = live.answer(&asks(0), &Generation::new(1));
    assert!(first.iter().all(Result::is_ok), "initial hour answers cleanly");
    let first_fac = Arc::clone(&first[0].as_ref().unwrap().state);
    let first_countries = Arc::clone(&first[1].as_ref().unwrap().state);

    for hour in 1..=5 {
        let before = on.counts();
        let lane_before = on.reader().lane_work();
        let reply = live.answer(&asks(hour), &Generation::new(1));
        let after = on.counts();
        let lane = lane_spent(on.reader().lane_work(), lane_before);
        let work = spent(after.work, before.work);
        let tables_read = after.tables_read - before.tables_read;
        let batches = after.batches - before.batches;
        assert!(reply.iter().all(Result::is_ok));
        assert_eq!(batches, 1, "quiet playback hour {hour} runs a single batch");
        assert!(tables_read <= max_tables_per_hour, "quiet playback hour {hour} read {tables_read} tables, ceiling {max_tables_per_hour}");
        assert_eq!(work.built, 0, "quiet playback hour {hour} rebuilds zero datasets");
        assert_eq!(work.cells_written, 0, "quiet playback hour {hour} writes zero cells");
        assert_eq!(work.keys_placed, 0, "quiet playback hour {hour} places zero keys");
        assert_eq!(lane.rebuilt, 0, "quiet playback hour {hour} rebuilds zero reader planes");
        assert!(Arc::ptr_eq(&reply[0].as_ref().unwrap().state, &first_fac), "quiet hour {hour} reuses factories Arc<State>");
        assert!(Arc::ptr_eq(&reply[1].as_ref().unwrap().state, &first_countries), "quiet hour {hour} reuses countries Arc<State>");
    }

    for (gen_id, hour) in [(2u64, 20), (3, 4), (4, 28), (5, 12)] {
        let before = on.counts();
        let reply = live.answer(&asks(hour), &Generation::new(gen_id));
        let after = on.counts();
        assert!(reply.iter().all(Result::is_ok));
        let batches = after.batches - before.batches;
        let tables_read = after.tables_read - before.tables_read;
        assert_eq!(batches, 1, "scrub to hour {hour} runs a single batch");
        assert!(tables_read <= max_tables_per_hour, "scrub to hour {hour} read {tables_read} tables, ceiling {max_tables_per_hour}");
    }
}

#[test]
fn seeking_stored_forms_reassembles_zero_on_quiet_hours_and_only_changed_rows_on_sparse_seeks() {
    use dataset::testing::{holder, recording_runs, snapshot};
    use replay_data::rows::{
        CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, ProductionLineOutputRow, ProductionLineRow,
        TableId as Raw, TagNameRow, VariantDefinitionRow,
    };
    let mut sparse_resolved = Vec::new();
    for line_count in [32u32, 256u32] {
        let source = recording_runs(&[(0, 20)], |synthetic, _, hour| {
            snapshot(synthetic, Raw::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
            snapshot(synthetic, Raw::TagHolders, &[holder("KRR", 0, 0, 100)]);
            snapshot(synthetic, Raw::CountryLinks, &[CountryLinkRow { id: 100, canonical_slot: 0 }]);
            snapshot(synthetic, Raw::CountryAppearance, &[CountryAppearanceRow { country: 100, ..Default::default() }]);
            snapshot(synthetic, Raw::LexicalTokens, &[LexicalTokenRow { token: 1, literal: b"rifle_1".to_vec() }]);
            let variants: Vec<VariantDefinitionRow> = (0..line_count)
                .map(|i| VariantDefinitionRow {
                    id: 500 + u64::from(i),
                    equipment_token: 1,
                    archetype_token: 1,
                    creator_link: 100,
                    display_name: format!("Rifle {i}").into_bytes(),
                    ..Default::default()
                })
                .collect();
            let lines: Vec<ProductionLineRow> = (0..line_count)
                .map(|i| ProductionLineRow {
                    handle: u64::from(i) + 1,
                    country: 100,
                    variant: 500 + u64::from(i),
                    active_factories: if hour >= 10 && i < 2 { 10 + hour as i32 } else { 3 + (i % 5) as i32 },
                    requested_factories: 5,
                    max_factories: 15,
                    cost_raw: 100_000,
                    speed_raw: 100_000,
                    efficiency_raw: 32768,
                    priority: 0,
                    ..Default::default()
                })
                .collect();
            let outputs: Vec<ProductionLineOutputRow> = (0..line_count)
                .map(|i| ProductionLineOutputRow {
                    line: u64::from(i) + 1,
                    country: 100,
                    variant: 500 + u64::from(i),
                    units: if hour >= 10 && i < 2 { 50 + i64::from(hour) } else { 10 + i64::from(i) },
                    since_hour: 0,
                    observed_since_creation: true,
                    ended: false,
                    exact: true,
                    ..Default::default()
                })
                .collect();
            snapshot(synthetic, Raw::VariantDefinitions, &variants);
            snapshot(synthetic, Raw::ProductionLines, &lines);
            snapshot(synthetic, Raw::ProductionLineOutput, &outputs);
        });
        let facts = Facts::default();
        let bytes = write_synthetic_recording(&source, &facts, 20);
        let reader = Reader::open_with(bytes, Limits::ASSIGNED, recording::Threads::Inline).expect("reader");
        let line = reader.line(0, &Choices::default()).expect("line");
        let on = Arc::new(OnReader::new(reader, line, facts));
        let live = Live::on_reader(Arc::clone(&on), catalogue::dataset, catalogue::recorded_series);

        let lines_reg = catalogue::dataset("production.lines").expect("production.lines");
        let lines_inst = lines_reg.descriptor().instance(lines_reg.descriptor().defaults());
        let ask_at = |hour: i32, generation: u64| {
            let before = on.counts();
            let reply = live.answer(&[Ask { instance: lines_inst.clone(), at: live.at(hour), sort: None, rows: None }], &Generation::new(generation));
            let after = on.counts();
            let state = Arc::clone(&reply[0].as_ref().expect("form answer").state);
            (state, before, after)
        };

        let (s0, b0, a0) = ask_at(0, 1);
        assert_eq!(a0.forms_full - b0.forms_full, 1, "{line_count} rows: initial seek does 1 full assembly");
        assert_eq!(a0.forms_incremental - b0.forms_incremental, 0);

        let (s5, b5, a5) = ask_at(5, 2);
        assert_eq!(a5.forms_full - b5.forms_full, 0, "{line_count} rows: quiet seek does 0 full assemblies");
        assert_eq!(a5.forms_incremental - b5.forms_incremental, 0, "{line_count} rows: quiet seek does 0 incremental assemblies");
        assert_eq!(a5.forms_cached - b5.forms_cached, 1, "{line_count} rows: quiet seek hits form cache");
        assert_eq!(a5.form_rows_resolved - b5.form_rows_resolved, 0, "{line_count} rows: quiet seek resolves 0 rows");
        assert!(Arc::ptr_eq(&s5, &s0), "{line_count} rows: quiet seek reuses exact Arc<State>");

        let (s5_again, b5b, a5b) = ask_at(5, 3);
        assert_eq!(a5b.forms_full - b5b.forms_full, 0, "{line_count} rows: repeat seek does 0 full assemblies");
        assert_eq!(a5b.forms_incremental - b5b.forms_incremental, 0);
        assert_eq!(a5b.forms_cached - b5b.forms_cached, 1);
        assert!(Arc::ptr_eq(&s5_again, &s0));

        let (_s10, b10, a10) = ask_at(10, 4);
        assert_eq!(a10.forms_full - b10.forms_full, 0, "{line_count} rows: sparse seek must not fall back to full assembly");
        assert_eq!(a10.forms_incremental - b10.forms_incremental, 1, "{line_count} rows: sparse seek uses incremental FormCache");
        let resolved = a10.form_rows_resolved - b10.form_rows_resolved;
        assert!(resolved <= 2, "{line_count} rows: sparse seek resolved {resolved} rows, expected <= 2");
        sparse_resolved.push(resolved);
    }
    assert_eq!(
        sparse_resolved[0], sparse_resolved[1],
        "sparse seek form row work must stay invariant to total row count (32 vs 256 rows): {sparse_resolved:?}"
    );
}

#[test]
fn a_change_probe_moves_on_only_the_weak_entry_it_probed_when_readers_swap_it_between_locks() {
    let instance = dataset::factories::DATASET.descriptor.instance(dataset::factories::DATASET.descriptor.defaults());
    let revision = dataset::live::Revision { number: 1, length: 1, root: [0; 16] };
    let state = |n: usize| Arc::new(State::new(widget_core::model::Table::new((0..n).map(|at| widget_core::model::Column::new(format!("c{at}"), "C")).collect())));
    let (probed, swapped) = (state(1), state(2));
    let entry = |state: &Arc<State>, hour: i32| super::WeakFollowed { instance: instance.clone(), revision, run: RunId(0), hour, state: Arc::downgrade(state), standing: dataset::live::Standing::Complete, watched: Vec::new(), uses_identities: false, tick: 0 };
    let mut kept = super::Kept::default();
    kept.push_weak_followed(entry(&probed, 10));
    kept.push_weak_followed(entry(&swapped, 20));
    let held = super::WeakHeld { instance: &instance, state: &probed, revision, run: RunId(0), hour: 10 };
    assert!(!kept.advance_weak_followed(&held, 15, 1), "a probe of the entry it took leaves alone the entry another reader put in its place");
    assert_eq!((kept.weak_followed.len(), kept.weak_followed[0].hour), (1, 20), "the replacement keeps the hour its state was read at");
    let replacement = super::WeakHeld { state: &swapped, hour: 20, ..held };
    assert!(kept.advance_weak_followed(&replacement, 25, 2), "a probe of the entry still held moves it on");
    assert_eq!(kept.weak_followed[0].hour, 25);
    assert!(!kept.advance_weak_followed(&replacement, 30, 3), "an entry another reader already moved on is not moved again from the hour the probe began at");
    assert!(!kept.advance_weak_followed(&super::WeakHeld { run: RunId(1), hour: 25, ..replacement }, 30, 4), "nor from another run");
    assert!(!kept.advance_weak_followed(&super::WeakHeld { revision: dataset::live::Revision { number: 2, ..revision }, hour: 25, ..replacement }, 30, 5), "nor from another revision");
    assert_eq!(kept.weak_followed[0].hour, 25);
}

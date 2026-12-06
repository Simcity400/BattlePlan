use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use dataset::chart_read::{self, Source};
use dataset::level::{self, LEVELS, level_span};
use dataset::stream::{Dark, Reading};
use dataset::stream_out::{HistoryOut, SeriesOut};
use dataset::{Cadence, Descriptor, Instance, Kind, Recording, Registration, Seed, Shape, StreamDataset};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::{Cache, Quality, Span};
use views::{Family, Options, Program, Read as Reads, Scope, Stepping, View};
use widget_core::model::Valid;
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Format};
use widget_time_chart::{TimeChart, TimeChartModel};
use widget_timeline::{Timeline, TimelineModel};

use crate::cadence::Clock;
use crate::core::{Content, Found, Request};
use crate::page::{Page, Placement};
use crate::store::{Read, Store, window_at};
use dataset::{Level, stream_key};

pub(crate) static SCORES: Descriptor = Descriptor {
    name: "test.scores",
    version: 1,
    title: "Synthetic scores",
    shape: Shape::Series,
    key: "country",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The synthetic recording holds no score for this country at this hour.",
};

pub(crate) static PAIRS: Descriptor = Descriptor {
    name: "test.pairs",
    version: 1,
    title: "Synthetic pairs",
    shape: Shape::History,
    key: "pair",
    columns: &[],
    cadence: Cadence::Hourly,
    content: false,
    params: &[],
    missing: "The synthetic recording holds no pair at this hour.",
};

static SCORES_SET: StreamDataset = StreamDataset { descriptor: &SCORES, inputs: &[], kind: Kind::Series, seed: Seed::HourBefore, open: |_, _| panic!("the synthetic scores are written by the tests, never folded") };
static PAIRS_SET: StreamDataset = StreamDataset { descriptor: &PAIRS, inputs: &[], kind: Kind::History, seed: Seed::HourBefore, open: |_, _| panic!("the synthetic pairs are written by the tests, never folded") };

pub(crate) fn registered(name: &str) -> Option<Registration> {
    match name {
        "test.scores" => Some(Registration::Stream(&SCORES_SET)),
        "test.pairs" => Some(Registration::Stream(&PAIRS_SET)),
        "test.diary" => Some(Registration::Stream(&crate::log_tests::DIARY_SET)),
        _ => ::catalogue::dataset(name),
    }
}

pub(crate) const ABSENT: &str = "The synthetic recording holds no row for this country at this hour.";
pub(crate) const GAP: &str = "No session was recorded at these hours.";

pub(crate) fn scores() -> Instance {
    SCORES.instance(SCORES.defaults())
}

pub(crate) fn pairs() -> Instance {
    PAIRS.instance(PAIRS.defaults())
}

pub(crate) fn score(key: u64, hour: i32) -> i64 {
    let day = i64::from(hour.div_euclid(24));
    1_000 + (day * (key as i64 + 3)).rem_euclid(97) * 10 + key as i64
}

pub(crate) fn series(branch: Span, keys: u64, dark: &[(i32, i32)]) -> Vec<(i32, Vec<u8>)> {
    let mut out = SeriesOut::new(ABSENT);
    let mut hours = Vec::new();
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();
    for hour in branch.first()..=branch.last() {
        out.begin(hour);
        if dark.iter().any(|(a, z)| (*a..=*z).contains(&hour)) {
            out.dark(Dark::Gap(Arc::from(GAP)));
        } else {
            out.lit();
            for key in 0..keys {
                if key == 2 && hour.rem_euclid(500) < 40 {
                    out.set(key, Reading::Missing(Arc::from("The score was not read for this country.")));
                } else if key == 3 && hour.rem_euclid(900) > 800 {
                    out.gone(key);
                } else {
                    out.set(key, Reading::Value(score(key, hour)));
                }
            }
        }
        let mut bytes = Vec::new();
        if starts.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    hours
}

pub(crate) fn history(branch: Span, pairs: u64, dark: &[(i32, i32)]) -> Vec<(i32, Vec<u8>)> {
    let mut out = HistoryOut::new();
    let mut hours = Vec::new();
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();
    for hour in branch.first()..=branch.last() {
        out.begin(hour);
        if dark.iter().any(|(a, z)| (*a..=*z).contains(&hour)) {
            out.dark(Dark::Gap(Arc::from(GAP)));
        } else {
            let listing = out.lit() || hour == branch.first();
            for pair in 0..pairs {
                let period = 200 + 37 * i32::try_from(pair).unwrap_or(0);
                if hour.rem_euclid(period) < period / 2 {
                    out.present(pair, pair % 3, 0, !listing && hour.rem_euclid(period) == 0);
                } else {
                    out.absent(pair);
                }
            }
        }
        let mut bytes = Vec::new();
        if starts.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    hours
}

pub(crate) struct Root {
    pub path: std::path::PathBuf,
    pub cache: Cache,
    pub recording: Recording,
    pub branch: Span,
}

impl Root {
    pub(crate) fn new(name: &str, branch: Span) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("engine-streams-{name}-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&path);
        let cache = Cache::new(&path, u64::MAX).unwrap();
        let recording = Recording { identity: format!("synthetic {name}").into_bytes(), branch: 0, segments: vec![(0, branch.first(), branch.last())], content: None };
        Root { path, cache, recording, branch }
    }

    pub(crate) fn write(&self, instance: &Instance, hours: &[(i32, Vec<u8>)], through: i32, levels: bool) {
        for chunk in dataset::chunks(self.branch) {
            let kept: Vec<(i32, Vec<u8>)> = hours.iter().filter(|(h, _)| chunk.contains(*h)).cloned().collect();
            let stored: Vec<&(i32, Vec<u8>)> = kept.iter().filter(|(h, _)| *h <= through).collect();
            let Some((first, rest)) = stored.split_first() else { continue };
            let mut writer = self.cache.stream_writer(&stream_key(&self.recording, instance, chunk, Level::Hour), chunk, &first.1).unwrap();
            for (hour, bytes) in rest {
                writer.append_hour(*hour, bytes).unwrap();
            }
            writer.close().unwrap();
            if !levels {
                continue;
            }
            let stored: Vec<(i32, Vec<u8>)> = stored.into_iter().cloned().collect();
            let built = level::build(chunk, &stored).unwrap();
            for (l, &shift) in LEVELS.iter().enumerate() {
                let Some((first, rest)) = built[l].split_first() else { continue };
                let mut writer = self.cache.stream_writer(&stream_key(&self.recording, instance, chunk, Level::Shift(shift)), level_span(chunk, shift), &first.1).unwrap();
                for (bucket, bytes) in rest {
                    writer.append_hour(*bucket, bytes).unwrap();
                }
                writer.close().unwrap();
            }
        }
    }

    pub(crate) fn write_chain(&self, instance: &Instance) {
        self.write_chain_state(instance, Arc::new(dataset::State::default()));
    }

    pub(crate) fn write_chain_state(&self, instance: &Instance, state: Arc<dataset::State>) {
        for chunk in dataset::chunks(self.branch) {
            let key = dataset::cache_key(&self.recording, instance, chunk);
            let mut writer = self.cache.writer(&key, chunk, || dataset::StateCodec::of(instance.descriptor), || Arc::clone(&state)).unwrap();
            for day in 0..chunk.day_count() {
                writer.append_day(day, None).unwrap();
            }
            for hour in chunk.first() + 1..=chunk.last() {
                writer.append_hour(hour, None).unwrap();
            }
            writer.close().unwrap();
        }
    }

    pub(crate) fn levels(&self, instance: &Instance, hours: &[(i32, Vec<u8>)], through: i32) {
        for chunk in dataset::chunks(self.branch) {
            let stored: Vec<(i32, Vec<u8>)> = hours.iter().filter(|(h, _)| chunk.contains(*h) && *h <= through).cloned().collect();
            if stored.is_empty() {
                continue;
            }
            let built = level::build(chunk, &stored).unwrap();
            for (l, &shift) in LEVELS.iter().enumerate() {
                let key = stream_key(&self.recording, instance, chunk, Level::Shift(shift));
                assert!(self.cache.discard_stream(&key).unwrap(), "no reader holds the level being rewritten");
                let Some((first, rest)) = built[l].split_first() else { continue };
                let mut writer = self.cache.stream_writer(&key, level_span(chunk, shift), &first.1).unwrap();
                for (bucket, bytes) in rest {
                    writer.append_hour(*bucket, bytes).unwrap();
                }
                writer.close().unwrap();
            }
        }
    }

    pub(crate) fn discard(&self, instance: &Instance) {
        for chunk in dataset::chunks(self.branch) {
            for level in Level::all() {
                self.cache.discard_stream(&stream_key(&self.recording, instance, chunk, level)).unwrap();
            }
        }
    }

    pub(crate) fn store(&self) -> Store {
        Store::new(self.cache.clone(), self.recording.clone(), self.branch, registered)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

pub(crate) struct Memory {
    pub chunks: Vec<Span>,
    pub hours: Vec<Vec<(i32, Vec<u8>)>>,
    pub levels: Vec<[Vec<(i32, Vec<u8>)>; LEVELS.len()]>,
}

impl Memory {
    pub(crate) fn of(branch: Span, hours: &[(i32, Vec<u8>)]) -> Self {
        let chunks = dataset::chunks(branch);
        let per: Vec<Vec<(i32, Vec<u8>)>> = chunks.iter().map(|c| hours.iter().filter(|(h, _)| c.contains(*h)).cloned().collect()).collect();
        let levels = chunks.iter().zip(&per).map(|(c, h)| level::build(*c, h).unwrap()).collect();
        Memory { chunks, hours: per, levels }
    }
}

fn serve(entries: &[(i32, Vec<u8>)], from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> i32 {
    let mut shows = from - 1;
    for (at, bytes) in entries.iter().filter(|(at, _)| (from..=through).contains(at)) {
        each(*at, bytes);
        shows = *at;
    }
    shows
}

impl Source for Memory {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        Ok(serve(&self.hours[chunk], from, through, each))
    }

    fn level(&mut self, level: usize, chunk: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        Ok(serve(&self.levels[chunk][level], from, through, each))
    }
}

pub(crate) const LOOK: views::series::Look = views::series::Look { measure: "Score", format: Format::Integer, decimals: 0, step: true, absent: ABSENT };
pub(crate) const RUNS: views::history::Look = views::history::Look::of(&dataset::countries::COUNTRIES, &dataset::countries::COUNTRIES, |run| run.key);

pub(crate) fn chart(_: &Options, slice: &views::Slice, _: &views::Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    views::series::chart(&LOOK, &views::series::Lines::default(), slice, hour)
}

pub(crate) fn chart_step(_: &Options, slice: &views::Slice, _: &views::Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, views::Gain)], hour: i32) -> Result<(), String> {
    views::series::step(&LOOK, &views::series::Lines::default(), slice, model, gains, hour)
}

pub(crate) fn runs(_: &Options, slice: &views::Slice, beside: &views::Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    views::history::timeline(&RUNS, beside, slice, hour)
}

pub(crate) fn runs_step(_: &Options, _: &views::Slice, beside: &views::Beside<'_>, model: &mut Valid<TimelineModel>, gains: &[(i32, views::Gain)], hour: i32) -> Result<(), String> {
    views::history::step(&RUNS, beside, model, gains, hour)
}

pub(crate) static CHART: View = View {
    kind: "test",
    view: "scores",
    title: "Synthetic scores",
    group: "Test",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Reads { dataset: &SCORES, params: &[] }],
    options: &[],
    program: Program::TimeChart(Stepping { project: chart, step: chart_step, trailing: |_| None }),
    choose: None,
};

pub(crate) static TIMELINE: View = View {
    kind: "test",
    view: "pairs",
    title: "Synthetic pairs",
    group: "Test",
    label: "Timeline",
    family: Family::Timeline,
    reads: &[Reads { dataset: &PAIRS, params: &[] }],
    options: &[],
    program: Program::Timeline(Stepping { project: runs, step: runs_step, trailing: |_| None }),
    choose: None,
};

pub(crate) struct Kit {
    pub tokens: Tokens,
    pub styles: FamilyStyles,
    pub text: MonoMeasure,
}

impl Kit {
    pub(crate) fn new() -> Self {
        Self { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    pub(crate) fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

const YEAR: i32 = 8_760;

fn ask(store: &mut Store, instance: &Instance, hour: i32, scope: Scope) -> Found {
    store.read(instance, &Request { source: 0, hour, generation: 0, serial: 0, window: Some(scope) }).found
}

fn window(found: &Found) -> (&views::Slice, i32, Quality) {
    match found {
        Found::Reading { shows, quality, content: Content::Window(slice) } => (slice, *shows, *quality),
        other => panic!("a window is answered, not {other:?}"),
    }
}

#[test]
fn a_series_is_answered_as_a_window_read_from_its_levels_and_an_hour_ahead_is_only_that_hours_gains() {
    let branch = Span::new(9_000, 9_000 + 3 * YEAR - 1).unwrap();
    let dark = [(9_000 + YEAR, 9_000 + YEAR + 300)];
    let hours = series(branch, 12, &dark);
    let root = Root::new("window", branch);
    root.write(&scores(), &hours, branch.last(), true);
    let mut store = root.store();
    let scope = Scope { trailing: None, px: 512, zoom: None, log: None };
    let at = branch.last() - 100;
    let found = ask(&mut store, &scores(), at, scope.clone());
    let (slice, shows, quality) = window(&found);
    assert_eq!((shows, quality, slice.through), (at, Quality::Exact, at));
    let (first, shift) = window_at(branch, &scope, at);
    assert_eq!((first, slice.window.shift(), shift), (branch.first(), shift, crate::store::shift_for(i64::from(at - first + 1), 512)));
    assert!(shift >= LEVELS[0], "three years at 512 px read a stored level, not hours: shift {shift}");
    let read = store.cost();
    assert!(read.level_entries > 0 && read.hour_entries < 4_320, "the window came from the levels: {read:?}");
    let direct = chart_read::read(&mut Memory::of(branch, &hours), None, first, at, shift).unwrap();
    let views::Base::Series(held) = &slice.window.base else { panic!("a series base") };
    assert_eq!(held.closed, direct.closed, "the stored levels answer what the hour stream bucketed answers");
    assert_eq!(held.entered, direct.entered);
    let ahead = ask(&mut store, &scores(), at + 6, scope.clone());
    let (next, shows, _) = window(&ahead);
    assert_eq!(shows, at + 6);
    assert!(Arc::ptr_eq(&next.window, &slice.window), "an hour ahead is the same window, extended");
    assert!(next.follows(slice));
    let spent = store.cost();
    assert_eq!((spent.level_entries, spent.window_records), (read.level_entries, read.window_records), "and costs only its hours: {spent:?}");
    assert_eq!(spent.hour_entries - read.hour_entries, 6);
    let gained = next.gains(at, |g| g.len());
    assert!(gained >= 6, "six hours gained: {gained}");
    let behind = ask(&mut store, &scores(), at - 2_000, scope);
    assert!(!Arc::ptr_eq(&window(&behind).0.window, &slice.window), "a seek behind the read is a new read");
}

#[test]
fn a_window_over_a_partly_baked_chunk_shows_what_is_stored_and_a_damaged_level_names_its_unit() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let hours = series(branch, 6, &[]);
    let root = Root::new("partial", branch);
    let frontier = 4_320 + 700;
    root.write(&scores(), &hours, frontier, true);
    let mut store = root.store();
    let scope = Scope { trailing: None, px: 256, zoom: None, log: None };
    let found = ask(&mut store, &scores(), 4_320 + 900, scope);
    let (slice, shows, quality) = window(&found);
    let partial = dataset::chunks(branch)[1];
    let unit = dataset::frontier(&root.cache, &root.recording, registered("test.scores").unwrap(), &scores(), partial).unwrap().unwrap().fine_through;
    assert!(unit > partial.first() && unit <= frontier, "the unit is partly baked: {unit}");
    assert_eq!((shows, quality), (unit, Quality::Beyond), "the window shows what all the unit's files hold and says it is short of the hour asked");
    assert_eq!(slice.through, unit);
    let chunk = dataset::chunks(branch)[0];
    let key = stream_key(&root.recording, &scores(), chunk, Level::Shift(LEVELS[1]));
    let path = root.cache.stream_path(&key);
    let mut bytes = std::fs::read(&path).unwrap();
    let at = bytes.len() / 2;
    bytes[at] ^= 0x5a;
    std::fs::write(&path, &bytes).unwrap();
    let mut fresh = root.store();
    let damaged = ask(&mut fresh, &scores(), 4_000, Scope { trailing: None, px: 16, zoom: None, log: None });
    assert!(matches!(damaged, Found::Damaged { chunk: c, .. } if c == chunk), "a damaged level file names its unit: {damaged:?}");
    let again = ask(&mut fresh, &scores(), 4_100, Scope { trailing: None, px: 16, zoom: None, log: None });
    assert!(matches!(again, Found::Damaged { chunk: c, .. } if c == chunk), "and is not opened again until it is repaired: {again:?}");
    let progress = root.store().progress(&scores());
    assert_eq!(progress.hours_baked, u64::try_from(unit + 1).unwrap(), "progress is the same answer as the window's");
}

fn page(views: &[(&'static View, Rect)], branch: Span) -> Page {
    Page::new(views.iter().enumerate().map(|(i, (view, rect))| Placement { key: u64::try_from(i).unwrap(), view, options: view.options(Vec::new()).unwrap(), rect: *rect }).collect(), branch).unwrap()
}

pub(crate) fn drive(page: &mut Page, store: &mut Store, kit: &Kit, clock: &Clock) {
    page.read(store, clock);
    page.update(&kit.cx(), clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
}

#[test]
fn a_chart_and_a_timeline_are_hosted_from_stream_windows_and_each_model_is_its_window_projected() {
    let branch = Span::new(20_000, 20_000 + YEAR + 400).unwrap();
    let dark = [(20_300, 20_420)];
    let root = Root::new("hosted", branch);
    root.write(&scores(), &series(branch, 8, &dark), branch.last(), true);
    root.write(&pairs(), &history(branch, 9, &dark), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 600.0, 320.0);
    let mut page = page(&[(&CHART, rect), (&TIMELINE, rect)], branch);
    let mut clock = Clock { position: f64::from(branch.first() + 5_000), speed: 24.0, frame_rate: 60.0, playing: true, generation: 0 };
    for _ in 0..90 {
        clock.position += 24.0 / 60.0;
        drive(&mut page, &mut store, &kit, &clock);
    }
    let hour = clock.position.floor() as i32;
    for widget in 0..2 {
        assert_eq!(page.hosted(widget).body(), &Body::Picture, "widget {widget}");
    }
    let chart_model = page.panel_of::<TimeChart>(0).unwrap().model().unwrap();
    let runs_model = page.panel_of::<Timeline>(1).unwrap().model().unwrap();
    assert_eq!((chart_model.hour(), runs_model.hour), (hour, hour));
    let scope = |view: &'static View| crate::page::scope(view, &view.options(Vec::new()).unwrap(), &view.sources(&view.options(Vec::new()).unwrap()).unwrap()[0], rect).unwrap();
    let mut other = root.store();
    let fresh_chart = chart(&Options::defaults(&[]), window(&ask(&mut other, &scores(), hour, scope(&CHART))).0, &views::Beside::NONE, hour).unwrap();
    let fresh_runs = runs(&Options::defaults(&[]), window(&ask(&mut other, &pairs(), hour, scope(&TIMELINE))).0, &views::Beside::NONE, hour).unwrap();
    assert_eq!(chart_model.gap_spans(), fresh_chart.gap_spans(), "the chart's gaps are the window's recorded darkness");
    assert_eq!(chart_model.keys().len(), fresh_chart.keys().len());
    assert_eq!(**runs_model, *fresh_runs, "the timeline is its window projected at the hour");
    assert!(!runs_model.spec.0.gaps.is_empty() && !chart_model.gap_spans().is_empty());
}

#[test]
fn a_stepped_chart_steps_in_place_with_at_most_one_clone_per_projection_and_reads_only_its_hours() {
    let branch = Span::new(40_000, 40_000 + 2 * YEAR).unwrap();
    let root = Root::new("stepped", branch);
    let gaps = [(48_950, 48_955), (49_000, 49_050), (49_080, 49_084), (49_110, 49_112)];
    root.write(&scores(), &series(branch, 10, &gaps), branch.last(), true);
    root.write(&pairs(), &history(branch, 9, &gaps), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0)), (&TIMELINE, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let mut clock = Clock { position: f64::from(48_900), speed: 60.0, frame_rate: 60.0, playing: true, generation: 0 };
    drive(&mut page, &mut store, &kit, &clock);
    let first = store.cost();
    for _ in 0..240 {
        clock.position += 1.0;
        drive(&mut page, &mut store, &kit, &clock);
        for widget in 0..2 {
            assert_eq!(page.hosted(widget).body(), &Body::Picture);
            assert_eq!(page.lookahead(widget), None, "a stepped widget holds no second model");
        }
    }
    for widget in 0..2 {
        let work = page.hosted(widget).work();
        assert_eq!(work.projected, 1, "widget {widget}: one projection, then steps across four gaps: {work:?}");
        assert!(work.stepped >= 239 && work.cloned <= work.projected, "widget {widget}: each hour is a step of a held model, never a clone of it: {work:?}");
    }
    let spent = store.cost();
    assert_eq!((spent.level_entries, spent.window_records), (first.level_entries, first.window_records), "playing reads no level again");
    assert!(spent.hour_entries - first.hour_entries <= 2 * (241 + 16), "only the hours played, for the chart and the timeline: {spent:?}");
    let (content, hour) = page.hosted(0).shows().unwrap();
    let model = page.panel_of::<TimeChart>(0).unwrap().model().unwrap();
    assert_eq!(hour, 49_140);
    assert_eq!(**model, *chart(&Options::defaults(&[]), content.slice().unwrap(), &views::Beside::NONE, hour).unwrap(), "the stepped model is its window projected at the hour, across the gaps");
    let (content, hour) = page.hosted(1).shows().unwrap();
    let runs_model = page.panel_of::<Timeline>(1).unwrap().model().unwrap();
    assert_eq!(**runs_model, *runs(&Options::defaults(&[]), content.slice().unwrap(), &views::Beside::NONE, hour).unwrap(), "and so is the stepped timeline");
    clock = Clock { position: f64::from(40_000 + YEAR / 2), generation: 1, ..clock };
    drive(&mut page, &mut store, &kit, &clock);
    drive(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).work().projected, 2, "a seek is a new read and one projection");
}

fn army_state(hour: i32) -> Arc<dataset::State> {
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Fixed, Reason, TextValue, Value};
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("manpower", "Fielded manpower")]);
    for (i, tag) in ["AAA", "BBB"].into_iter().enumerate() {
        let name = TextValue::from_option(Some(tag), Reason::new("no name").unwrap());
        table.push(RowKey::from(tag), vec![Cell::Text(name), Cell::Paint(Paint::Series(u8::try_from(i).unwrap())), Cell::Empty, Cell::Value(Value::known(Fixed::from(i64::from(hour % 50) + 10 * i64::try_from(i).unwrap()))), Cell::Value(Value::known(Fixed::from(i64::from(hour % 50) + 10 * i64::try_from(i).unwrap())))]).unwrap();
    }
    Arc::new(dataset::State::new(table))
}

fn battalions(state: &dataset::State) -> Vec<(String, widget_core::Value)> {
    let t = &state.table;
    let Some(column) = t.column("battalions") else { return Vec::new() };
    (0..t.len()).map(|i| (t.rows()[i].key.as_str().to_owned(), t.cell(i, column).value().cloned().unwrap())).collect()
}

fn meter(_: &Options, state: &dataset::State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_meter::MeterModel>, String> {
    let mut b = widget_meter::MeterBuilder::new(hour, "Battalions", Format::Integer);
    for (key, value) in battalions(state) {
        b.meter(&key, widget_meter::Who::named(&key), value, widget_core::Value::known(widget_core::Fixed::from(100)));
    }
    b.build().map_err(|e| e.to_string())
}

fn breakdown(_: &Options, state: &dataset::State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_breakdown::BreakdownModel>, String> {
    let mut b = widget_breakdown::BreakdownBuilder::ring(hour, "Battalions", Format::Integer);
    for (i, (key, value)) in battalions(state).into_iter().enumerate() {
        b.part(&key, widget_breakdown::Who::named(&key, widget_core::model::Paint::Series(u8::try_from(i).unwrap())), value);
    }
    b.build().map_err(|e| e.to_string())
}

fn card(_: &Options, state: &dataset::State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_card::CardModel>, String> {
    let mut b = widget_card::CardBuilder::new(hour, "Level", Format::Integer);
    for (key, value) in battalions(state) {
        b.hero(&key, &key, Format::Integer, value);
    }
    b.build().map_err(|e| e.to_string())
}

fn flow(_: &Options, state: &dataset::State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_flow::FlowModel>, String> {
    let mut b = widget_flow::FlowBuilder::bipartite(hour, "Battalions", Format::Integer);
    let rows = battalions(state);
    for (key, _) in &rows {
        b.node(&format!("l:{key}"), widget_flow::Side::Left, widget_flow::Who::named(key));
        b.node(&format!("r:{key}"), widget_flow::Side::Right, widget_flow::Who::named(key));
    }
    for (key, value) in rows {
        b.edge(&format!("l:{key}"), &format!("r:{key}"), value);
    }
    b.build().map_err(|e| e.to_string())
}

fn matrix(_: &Options, state: &dataset::State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_heat::MatrixModel>, String> {
    let mut b = widget_heat::MatrixBuilder::new(hour, widget_heat::Scale::sequential(Format::Integer));
    let rows = battalions(state);
    for (key, _) in &rows {
        b.column(key, widget_heat::Head::named(key));
    }
    for (key, value) in &rows {
        let mut row = b.row(key, widget_heat::Head::named(key));
        for (other, _) in &rows {
            row = row.cell(other, widget_heat::Entry::value(value.clone()));
        }
    }
    b.build().map_err(|e| e.to_string())
}

fn lanes(_: &Options, slice: &views::Slice, beside: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_heat::LanesModel>, String> {
    let timeline = views::history::timeline(&RUNS, beside, slice, hour)?;
    let first = timeline.spec.0.first;
    let mut b = widget_heat::LanesBuilder::new(timeline.hour, (first, timeline.hour.max(first)), widget_heat::Scale::sequential(Format::Integer));
    let mut runs: Vec<(String, i32, Option<i32>)> = Vec::new();
    for row in timeline.runs.rows() {
        let lane = widget_timeline::lane_of(row).ok_or("a run with no lane")?;
        let id = widget_timeline::run_id(&row.key, lane).ok_or("a run with no id")?;
        let pair = id.split_once('@').map_or(id, |(pair, _)| pair).to_owned();
        let start = i32::try_from(widget_timeline::start_of(row).ok_or("a run with no start")?).map_err(|e| e.to_string())?;
        let end = widget_timeline::end_of(row).map(|e| i32::try_from(e).unwrap_or(i32::MAX));
        runs.push((pair, start, end));
    }
    let mut pairs: Vec<&String> = runs.iter().map(|(pair, _, _)| pair).collect();
    pairs.sort();
    pairs.dedup();
    for pair in pairs {
        b.lane(pair, widget_heat::LaneHead::named(pair));
    }
    for (pair, start, end) in &runs {
        b.run(pair, *start, *end, widget_heat::Tile::Level(widget_core::Value::known(widget_core::Fixed::from(1))));
    }
    b.build().map_err(|e| e.to_string())
}

fn lanes_step(_: &Options, _: &views::Slice, _: &views::Beside<'_>, _: &mut Valid<widget_heat::LanesModel>, _: &[(i32, views::Gain)], _: i32) -> Result<(), String> {
    Err("these lanes are projected for each hour".to_owned())
}

const ARMY_READS: &[Reads] = &[Reads { dataset: &dataset::catalogue::ARMY, params: &[] }];

fn per_hour(view: &'static str, family: Family, program: Program) -> View {
    View { kind: "test", view, title: "Synthetic army", group: "Test", label: view, family, reads: ARMY_READS, options: &[], program, choose: None }
}

static METER: std::sync::LazyLock<View> = std::sync::LazyLock::new(|| per_hour("meter", Family::Meter, Program::Meter(meter)));
static BREAKDOWN: std::sync::LazyLock<View> = std::sync::LazyLock::new(|| per_hour("breakdown", Family::Breakdown, Program::Breakdown(breakdown)));
static CARD: std::sync::LazyLock<View> = std::sync::LazyLock::new(|| per_hour("card", Family::Card, Program::Card(card)));
static FLOW: std::sync::LazyLock<View> = std::sync::LazyLock::new(|| per_hour("flow", Family::Flow, Program::Flow(flow)));
static MATRIX: std::sync::LazyLock<View> = std::sync::LazyLock::new(|| per_hour("matrix", Family::HeatMatrix, Program::HeatMatrix(matrix)));

fn needs_holders(options: &Options, state: &dataset::State, population: &dataset::rows::Population, beside: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_meter::MeterModel>, String> {
    match beside.of(&dataset::holders::HOLDERS) {
        Some(views::Side::Without(why)) => Err(why.to_string()),
        _ => meter(options, state, population, beside, hour),
    }
}

const SIDED_READS: &[Reads] = &[Reads { dataset: &dataset::catalogue::ARMY, params: &[] }, views::series::HOLDERS];

static SIDED: std::sync::LazyLock<View> = std::sync::LazyLock::new(|| View { reads: SIDED_READS, ..per_hour("sided", Family::Meter, Program::Meter(needs_holders)) });

#[test]
fn a_read_beside_the_first_that_the_recording_cannot_give_shows_its_plain_refusal_never_data_missing() {
    let kit = Kit::new();
    let mut page = page(&[(&*SIDED, Rect::new(0.0, 0.0, 520.0, 300.0))], Span::new(0, 5_000).unwrap());
    let clock = Clock { position: 700.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let refused = "world.holders is not in this recording format: the recording holds no form named world.holders";
    for _ in 0..4 {
        for request in page.requests(&clock) {
            let found = if page.engine().instance(request.source).name() == dataset::holders::HOLDERS.name {
                Found::NotShown(refused.to_owned())
            } else {
                Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(army_state(request.hour)) }
            };
            page.deliver(crate::core::Delivery { request, found });
        }
        page.update(&kit.cx(), &clock, 0.0, Fades::NONE, |_, _| {});
    }
    assert_eq!(page.hosted(0).body(), &Body::NotShown { detail: refused.to_owned() }, "the side's refusal by name is the widget's own, said plainly with its key kept for Details");
}

static LANES: View = View {
    kind: "test",
    view: "lanes",
    title: "Synthetic pairs",
    group: "Test",
    label: "Lanes",
    family: Family::HeatLanes,
    reads: &[Reads { dataset: &PAIRS, params: &[] }],
    options: &[],
    program: Program::HeatLanes(Stepping { project: lanes, step: lanes_step, trailing: |_| None }),
    choose: None,
};

struct Both {
    store: Store,
}

impl Read for Both {
    fn read(&mut self, instance: &Instance, request: &Request) -> crate::core::Delivery {
        if instance.descriptor.shape == Shape::Table {
            let state = match instance.name() {
                name if name == dataset::countries::COUNTRIES.name => countries_state(),
                name if name == dataset::holders::HOLDERS.name => Arc::new(dataset::testing::holders_of(&countries_state(), 0)),
                _ => army_state(request.hour),
            };
            return crate::core::Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(state) } };
        }
        self.store.read(instance, request)
    }

    fn progress(&mut self, instance: &Instance) -> crate::core::Progress {
        self.store.progress(instance)
    }
}

fn countries_state() -> Arc<dataset::State> {
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Reason, TextValue};
    let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (slot, tag, name) in [(0, "AAA", "Alpha"), (1, "BBB", "Beta")] {
        let text = |t: &str| Cell::Text(TextValue::from_option(Some(t), Reason::new("no name").unwrap()));
        table.push(RowKey::new(format!("{tag}#{slot}")), vec![text(name), Cell::Paint(Paint::Series(7)), Cell::Empty, text(tag)]).unwrap();
    }
    Arc::new(dataset::State::new(table))
}

fn labelled(options: &Options, slice: &views::Slice, beside: &views::Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    views::series::chart(&LOOK, &views::series::Lines::of(options, beside), slice, hour)
}

fn labelled_step(options: &Options, slice: &views::Slice, beside: &views::Beside<'_>, model: &mut Valid<TimeChartModel>, gains: &[(i32, views::Gain)], hour: i32) -> Result<(), String> {
    views::series::step(&LOOK, &views::series::Lines::of(options, beside), slice, model, gains, hour)
}

static LABELLED: View = View {
    view: "labelled",
    reads: &[Reads { dataset: &SCORES, params: &[] }, views::series::HOLDERS],
    options: views::series::OPTIONS,
    program: Program::TimeChart(Stepping { project: labelled, step: labelled_step, trailing: |_| None }),
    ..CHART
};

#[test]
fn every_family_is_hosted_through_its_program_beside_the_others_on_one_page() {
    let branch = Span::new(60_000, 60_000 + YEAR).unwrap();
    let root = Root::new("families", branch);
    root.write(&scores(), &series(branch, 6, &[]), branch.last(), true);
    root.write(&pairs(), &history(branch, 7, &[]), branch.last(), true);
    let mut both = Both { store: root.store() };
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 520.0, 300.0);
    let race = ::catalogue::view("army-size", "race").unwrap();
    let table = ::catalogue::view("army-size", "table").unwrap();
    let all: Vec<&'static View> = vec![race, table, &METER, &BREAKDOWN, &CARD, &FLOW, &MATRIX, &CHART, &TIMELINE, &LANES, &LABELLED];
    let mut page = page(&all.iter().map(|v| (*v, rect)).collect::<Vec<_>>(), branch);
    let mut clock = Clock { position: f64::from(branch.first() + 3_000), speed: 6.0, frame_rate: 60.0, playing: true, generation: 0 };
    for _ in 0..30 {
        clock.position += 6.0 / 60.0;
        page.read(&mut both, &clock);
        page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    }
    for (index, view) in all.iter().enumerate() {
        assert_eq!(page.hosted(index).body(), &Body::Picture, "{} presents its picture", view.id());
    }
    assert!(page.panel_of::<widget_meter::Meters>(2).and_then(|p| p.model()).is_some());
    assert!(page.panel_of::<widget_breakdown::Breakdown>(3).and_then(|p| p.model()).is_some());
    assert!(page.panel_of::<widget_card::Card>(4).and_then(|p| p.model()).is_some());
    assert!(page.panel_of::<widget_flow::Flow>(5).and_then(|p| p.model()).is_some());
    assert!(page.panel_of::<widget_heat::HeatMatrix>(6).and_then(|p| p.model()).is_some());
    assert!(page.panel_of::<widget_heat::HeatLanes>(9).and_then(|p| p.model()).is_some());
    let labelled = page.panel_of::<TimeChart>(10).and_then(|p| p.model()).expect("the labelled chart has a model");
    let named = |key: &str| labelled.name(&widget_core::model::RowKey::from(key)).and_then(widget_core::TextValue::text).map(|t| t.as_str().to_owned());
    assert_eq!((named("AAA"), named("BBB"), named("4")), (Some("Alpha".to_owned()), Some("Beta".to_owned()), None), "the holders read is hosted beside the series and names each country's line; a slot no country held has no name");
    assert_eq!(page.engine().sources(), 4, "the per-hour views share one table source, the timeline and the lanes share one history window, and the labels are one more table source");
}

#[test]
fn a_chart_drawn_before_its_names_answer_tells_the_recording_only_what_the_named_chart_tells_it() {
    let branch = Span::new(60_000, 60_000 + YEAR).unwrap();
    let root = Root::new("names-later", branch);
    let dark = (branch.first() + 2_000, branch.first() + 2_100);
    root.write(&scores(), &series(branch, 6, &[dark]), branch.last(), true);
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 520.0, 300.0);
    let clock = Clock { position: f64::from(branch.first() + 3_000), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let heard = |names_after: u32| {
        let mut both = Both { store: root.store() };
        let mut page = page(&[(&LABELLED, rect)], branch);
        let recording = Arc::new(unheld::Unheld::default());
        let _entered = recording.enter();
        let mut held = Vec::new();
        let mut drawn_unnamed = false;
        for frame in 0..30 {
            for request in page.requests(&clock) {
                let instance = page.engine().instance(request.source).clone();
                if instance.name() == dataset::holders::HOLDERS.name && frame < names_after {
                    held.push((instance, request));
                } else {
                    page.deliver(both.read(&instance, &request));
                }
            }
            if frame == names_after {
                for (instance, request) in held.drain(..) {
                    page.deliver(both.read(&instance, &request));
                }
            }
            page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
            let named = page.panel_of::<TimeChart>(0).and_then(|p| p.model()).map(|m| m.name(&widget_core::model::RowKey::from("AAA")).and_then(widget_core::TextValue::text).is_some());
            drawn_unnamed |= named == Some(false);
        }
        assert_eq!(page.hosted(0).body(), &Body::Picture, "the chart settles on its picture");
        (recording.groups(), drawn_unnamed)
    };
    let (named_first, unnamed) = heard(0);
    assert!(!unnamed, "with its names answered at once, the chart is never drawn without them");
    assert_eq!(named_first.iter().map(|g| (g.reason.as_str(), g.data.len())).collect::<Vec<_>>(), [(GAP, 1)], "the named chart tells the recording of its recorded gap");
    let (names_later, unnamed) = heard(5);
    assert!(unnamed, "with its names held back, the chart is drawn before they answer");
    assert_eq!(names_later, named_first, "what the recording is told is missing does not depend on when the names answered");
}

static PICK_ROWS: views::Choices = views::Choices {
    dataset: &dataset::countries::COUNTRIES,
    key: "",
    label: "name",
    art: None,
    group: None,
    choose: "Choose a row",
    find: "Find a row",
    every: None,
    unset: views::Unset::Choose,
};

const PICK: views::OptionSpec = views::OptionSpec { name: "pick", label: "Row", kind: views::OptionKind::Row(&PICK_ROWS) };

fn picked(options: &Options, state: &dataset::State, population: &dataset::rows::Population, beside: &views::Beside<'_>, hour: i32) -> Result<Valid<widget_meter::MeterModel>, String> {
    views::choices::one(options, beside, &PICK)?;
    meter(options, state, population, beside, hour)
}

static PICKED: View = View {
    kind: "test",
    view: "picked",
    title: "Synthetic pick",
    group: "Test",
    label: "Meter",
    family: Family::Meter,
    reads: &[Reads { dataset: &dataset::catalogue::ARMY, params: &[] }, Reads { dataset: &dataset::countries::COUNTRIES, params: &[] }],
    options: &[PICK],
    program: Program::Meter(picked),
    choose: Some(views::Choose { option: PICK.name, prompt: "Choose a row to see its meter" }),
};

#[test]
fn a_choice_from_the_recording_reads_its_rows_beside_the_widget_at_the_playhead_chosen_or_not() {
    let branch = Span::new(60_000, 60_000 + YEAR).unwrap();
    let root = Root::new("choices", branch);
    let mut both = Both { store: root.store() };
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 520.0, 300.0);
    let placed = |key: u64, chosen: Option<&str>| {
        let given = chosen.map(|key| ("pick".to_owned(), views::OptionValue::Row(Some(Arc::from(key)))));
        Placement { key, view: &PICKED, options: PICKED.options(given).unwrap(), rect }
    };
    assert_eq!(PICKED.hosted(), Ok(()));
    let mut page = Page::new(vec![placed(0, None), placed(1, Some("BBB#1")), placed(2, Some("ZZZ#9"))], branch).unwrap();
    let clock = Clock { position: f64::from(branch.first() + 3_000), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    for _ in 0..4 {
        page.read(&mut both, &clock);
        page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    }
    assert_eq!(page.hosted(0).body(), &Body::Choose { choice: widget_core::body::Choice::Row { prompt: "Choose a row to see its meter".into(), action: "Choose a row" } }, "unset, a must-choose option asks for its row by name");
    for widget in 0..3 {
        let (side, hour) = page.beside_of(widget, &dataset::countries::COUNTRIES).expect("the choices are read beside every widget that offers them");
        let views::Side::Read(rows) = side else { panic!("widget {widget}: the choices were read: {side:?}") };
        assert_eq!(hour, Some(branch.first() + 3_000), "widget {widget}: the rows are the playhead hour's");
        assert_eq!(views::choices::listed(&PICK_ROWS, rows).iter().map(|row| (row.key.as_str(), row.label.as_str())).collect::<Vec<_>>(), [("AAA#0", "Alpha"), ("BBB#1", "Beta")], "the chooser lists every row by its label");
    }
    assert_eq!(page.hosted(1).body(), &Body::Picture, "a chosen row present at the hour draws");
    assert_eq!(page.hosted(2).body(), &Body::NotRecorded { reason: Some("Row ZZZ#9 is not in this recording at this hour, so this view draws nothing".into()), span: None }, "a chosen row absent at the hour is named with its key, never another row");
    assert!(page.beside_of(0, &dataset::catalogue::ARMY).is_none(), "the primary read is not a choices side");
    assert_eq!(page.engine().sources(), 2, "the three widgets share one primary source and one choices source");
}

fn scores_with_darkness(branch: Span, keys: u64, gaps: &[(i32, i32)], blind: &[(i32, i32)]) -> Vec<(i32, Vec<u8>)> {
    let mut out = SeriesOut::new(native_world::score::ABSENT);
    let mut hours = Vec::new();
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();
    for hour in branch.first()..=branch.last() {
        out.begin(hour);
        if gaps.iter().any(|(a, z)| (*a..=*z).contains(&hour)) {
            out.dark(Dark::Gap(Arc::from(GAP)));
        } else if blind.iter().any(|(a, z)| (*a..=*z).contains(&hour)) {
            out.dark(Dark::Blind(Arc::from("CountryGameScores was read only in part at this hour.")));
        } else {
            out.lit();
            for key in 0..keys {
                out.set(views::series::part_key(100 + key, native_world::score::PART_TOTAL), Reading::Value(score(key, hour)));
            }
        }
        let mut bytes = Vec::new();
        if starts.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    hours
}

fn subjects_with_darkness(branch: Span, gaps: &[(i32, i32)]) -> Vec<(i32, Vec<u8>)> {
    let mut out = HistoryOut::new();
    let mut hours = Vec::new();
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();
    let pair = |overlord: u64, subject: u64| (overlord << 32) | subject;
    for hour in branch.first()..=branch.last() {
        out.begin(hour);
        if gaps.iter().any(|(a, z)| (*a..=*z).contains(&hour)) {
            out.dark(Dark::Gap(Arc::from(GAP)));
        } else {
            let listing = out.lit() || hour == branch.first();
            for (overlord, subject, from, to) in [(7u64, 21u64, 0, 9_000), (7, 22, 1_500, 4_000), (9, 23, 3_000, 9_000)] {
                if (branch.first() + from..branch.first() + to).contains(&hour) {
                    out.present(pair(overlord, subject), overlord, 0, !listing && hour == branch.first() + from);
                } else {
                    out.absent(pair(overlord, subject));
                }
            }
        }
        let mut bytes = Vec::new();
        if starts.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    hours
}

#[test]
fn the_game_score_chart_and_the_subjects_timeline_play_from_stored_streams_with_gaps_from_the_recorded_coverage() {
    let branch = Span::new(80_000, 80_000 + YEAR).unwrap();
    let held = (82_000, 82_300);
    let crossed = (86_100, 86_140);
    let blind = (85_000, 85_020);
    let game = ::catalogue::view("game-score", "lines").expect("the game score chart is listed");
    let subjects = ::catalogue::view("subjects", "default").expect("the subjects timeline is listed");
    let instance = |view: &'static View| view.sources(&view.options(Vec::new()).unwrap()).unwrap().remove(0);
    let root = Root::new("real-views", branch);
    root.write(&instance(game), &scores_with_darkness(branch, 6, &[held, crossed], &[blind]), branch.last(), true);
    root.write(&instance(subjects), &subjects_with_darkness(branch, &[held, crossed]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 600.0, 320.0);
    let mut page = page(&[(game, rect), (subjects, rect)], branch);
    let mut clock = Clock { position: f64::from(86_000), speed: 60.0, frame_rate: 60.0, playing: true, generation: 0 };
    drive(&mut page, &mut store, &kit, &clock);
    for _ in 0..200 {
        clock.position += 1.0;
        drive(&mut page, &mut store, &kit, &clock);
    }
    let hour = 86_200;
    assert_eq!((page.hosted(0).body(), page.hosted(1).body()), (&Body::Picture, &Body::Picture));
    assert_eq!(page.hosted(0).work().projected, 1, "the chart stepped across the crossed gap");
    let chart_model = page.panel_of::<TimeChart>(0).unwrap().model().unwrap();
    let (shown, at) = page.hosted(0).shows().unwrap();
    assert_eq!(at, hour);
    let shift = shown.slice().unwrap().window.shift();
    assert_eq!(shift, 4, "six thousand hours at 1,024 px need eight-hour buckets, and the 16-hour level is read instead of the hours");
    let spans: Vec<(i32, Option<i32>)> = chart_model.gap_spans().into_iter().map(|g| (g.first, g.last)).collect();
    assert_eq!(spans, vec![(82_000, Some(82_287)), (86_100, Some(86_140))], "a gap held in buckets spans its wholly dark buckets, a blind span inside partly lit buckets is a break in the lines, and a gap crossed at play spans its exact hours");
    let view = shown.slice().unwrap();
    let views::Base::Series(read) = &view.window.base else { panic!("a series window") };
    let blind_bucket = usize::try_from(i64::from(85_008 >> 4) - read.first).unwrap();
    let recorded = read.closed[blind_bucket].get(&dataset::level::RECORDED).unwrap().sum.summary();
    assert!(recorded.flags & widget_core::model::series::flag::MISSING != 0 && recorded.flags & widget_core::model::series::flag::VALUE != 0, "the partly blind bucket says it is partly not recorded");
    assert!(chart_model.gap_spans().iter().all(|g| g.reason == GAP || g.reason.contains("read only in part")), "each gap says why");
    assert_eq!(**chart_model, *native_world_chart(&shown, hour), "the stepped chart is its window projected at the hour");
    let Some(widget_time_chart::Answer::At { value: said, .. }) = chart_model.answer(&widget_core::model::RowKey::new(views::series::line_key(views::series::part_key(100, native_world::score::PART_TOTAL))), hour) else { panic!("country 100 has a score at {hour}") };
    assert_eq!(said.measured(), Some(widget_core::Fixed::new(i128::from(score(0, hour)), native_world::score::TOTAL.decimals).unwrap()), "a stored score is the game's points times 100,000, and the chart says the points");
    let runs = page.panel_of::<Timeline>(1).unwrap().model().unwrap();
    let (window, _) = page.hosted(1).shows().unwrap();
    let pending = [views::Side::Without(Arc::from(crate::hosted::UNSIDED))];
    assert_eq!(**runs, *native_diplomacy::subjects_view::timeline(&subjects.options(Vec::new()).unwrap(), &views::Beside::new(subjects.beside(), &pending), window.slice().unwrap(), hour).unwrap());
    let gaps: Vec<(i32, Option<i32>)> = runs.spec.0.gaps.iter().map(|g| (g.first, g.last)).collect();
    assert_eq!(gaps, vec![(held.0, Some(held.1)), (crossed.0, Some(crossed.1))], "the timeline's gaps are the recorded darkness, to the hour");
    let unseen = runs.runs.rows().filter(|r| r.cells[widget_timeline::R::Until.at()] == widget_core::model::Cell::Int(widget_timeline::tag(widget_timeline::UNTILS, &widget_timeline::Until::Unseen))).count();
    let before = runs.runs.rows().filter(|r| r.cells[widget_timeline::R::Since.at()] == widget_core::model::Cell::Int(widget_timeline::tag(widget_timeline::SINCES, &widget_timeline::Since::HeldBefore))).count();
    assert!(unseen >= 3 && before >= 3, "a gap ends its runs unseen and the runs seen again after it are held before: {unseen} unseen, {before} held before");
}

fn native_world_chart(shown: &Content, hour: i32) -> Valid<TimeChartModel> {
    let game = ::catalogue::view("game-score", "lines").expect("the game score chart is listed");
    let Program::TimeChart(stepping) = game.program else { panic!("the game score chart steps") };
    let pending = [views::Side::Without(Arc::from(crate::hosted::UNSIDED))];
    (stepping.project)(&game.options(Vec::new()).unwrap(), shown.slice().unwrap(), &views::Beside::new(game.beside(), &pending), hour).unwrap()
}

#[test]
fn a_ten_year_chart_draws_at_once_from_the_coarsest_level_its_pixels_need_and_zooming_in_is_a_finer_read() {
    let branch = Span::new(100_000, 100_000 + 10 * YEAR).unwrap();
    let root = Root::new("coarse", branch);
    root.write(&scores(), &series(branch, 12, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 500.0, 300.0);
    let mut page = page(&[(&CHART, rect)], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    drive(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Picture, "the first answer is the picture");
    let (content, _) = page.hosted(0).shows().unwrap();
    let shift = content.slice().unwrap().window.shift();
    assert_eq!(shift, LEVELS[1], "ten years at 512 px are read at the 256-hour level, whole");
    let first = store.cost();
    assert!(first.level_entries > 0 && first.hour_entries <= 2 * 256, "the window came from one level and the open bucket's hours: {first:?}");
    for _ in 0..10 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    assert_eq!(page.hosted(0).work().projected, 1, "nothing refines it");
    assert_eq!(store.cost(), first, "and nothing more is read");
    let panel = page.panel_of::<TimeChart>(0).unwrap();
    let drawn = panel.layout().unwrap().shift;
    assert!(panel.model().unwrap().floor() <= drawn, "never coarser than what the chart draws");
    assert_eq!(chart_read::level_for(drawn), chart_read::level_for(shift), "the stored level read is the one the drawn resolution needs: drawn at {drawn}, read at {shift}");
    let centre = panel.layout().unwrap().plot.centre();
    let at = scene_marks::Point::new(centre.x + rect.x0, centre.y + rect.y0);
    for _ in 0..22 {
        page.input(0, &kit.cx(), crate::page::Input::Wheel { at, delta: scene_marks::Point::new(0.0, -1.0) });
    }
    let (a, z) = page.hosted(0).zoom().expect("the chart is zoomed in");
    assert!(z - a <= 24 * 40, "zoomed to about a month: {a}..{z}");
    drive(&mut page, &mut store, &kit, &clock);
    drive(&mut page, &mut store, &kit, &clock);
    let (content, _) = page.hosted(0).shows().unwrap();
    let fine = content.slice().unwrap().window.shift();
    assert!(fine <= 2, "a month at 512 px is a new read at a finer level: shift {fine}");
    assert_eq!(page.hosted(0).work().projected, 2, "zooming in is one new read and one projection");
    let zoomed = page.panel_of::<TimeChart>(0).unwrap().model().unwrap();
    assert!(zoomed.origin() <= a && zoomed.hour() <= z.max(a) && zoomed.hour() >= a, "the zoomed model covers the zoomed hours: {}..{} for {a}..{z}", zoomed.origin(), zoomed.hour());
    let spent = store.cost();
    assert!(spent.hour_entries - first.hour_entries <= u64::try_from(dataset::CHUNK_HOURS).unwrap() + 2 * 256, "and reads no more than the zoomed hours' chunk: {spent:?}");
    assert!(spent.level_entries - first.level_entries <= u64::try_from(dataset::CHUNK_HOURS).unwrap(), "and no level beyond it: {spent:?}");
}

#[test]
fn the_shift_a_window_is_read_at_is_the_pixels_need_or_the_stored_level_one_step_coarser() {
    use crate::store::shift_for;
    assert_eq!(shift_for(i64::from(10 * YEAR), 512), 8, "ten years at 512 px: the 256-hour level, one record a bucket");
    assert_eq!(shift_for(i64::from(10 * YEAR), 1_024), 8, "ten years at 1,024 px need 128-hour buckets: the 256-hour level is read instead of eight 16-hour records a bucket");
    assert_eq!(shift_for(i64::from(10 * YEAR), 2_048), 6, "at 2,048 px, 64-hour buckets fold four 16-hour records");
    assert_eq!(shift_for(i64::from(YEAR), 1_024), 4, "a year at 1,024 px needs 8-hour buckets: the 16-hour level is read instead of the hours");
    assert_eq!(shift_for(720, 1_024), 0);
    assert_eq!(shift_for(720, 0), 0, "a history has no shift");
}

#[test]
fn a_chart_resized_across_a_width_class_reads_a_new_window_and_holds_its_picture_until_it_comes() {
    let branch = Span::new(140_000, 140_000 + 3 * YEAR).unwrap();
    let root = Root::new("resize", branch);
    root.write(&scores(), &series(branch, 8, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let options = CHART.options(Vec::new()).unwrap();
    let px = |w: f32| crate::page::scope(&CHART, &options, &scores(), Rect::new(0.0, 0.0, w, 300.0)).unwrap().px;
    assert_eq!((px(500.0), px(640.0), px(720.0), px(760.0), px(1_200.0)), (512, 512, 512, 1_024, 1_024), "a width class is the nearest power of two");
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    drive(&mut page, &mut store, &kit, &clock);
    let before = page.hosted(0).source();
    let (wide, _) = page.hosted(0).shows().unwrap();
    page.place(0, Rect::new(0.0, 0.0, 700.0, 300.0));
    assert_eq!(page.hosted(0).source(), before, "a resize inside the class keeps the source and its window");
    page.place(0, Rect::new(0.0, 0.0, 1_400.0, 300.0));
    let after = page.hosted(0).source();
    assert_eq!(page.engine().scope(after).map(|s| s.px), Some(1_024));
    let frame = page.frame(&clock);
    page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!(matches!(page.hosted(0).body(), Body::Held { .. }), "until the new window answers, the old picture is held: {:?}", page.hosted(0).body());
    for request in frame.requests {
        let delivery = store.read(page.engine().instance(request.source), &request);
        page.deliver(delivery);
    }
    page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::Picture);
    let (narrow, _) = page.hosted(0).shows().unwrap();
    assert!(narrow.slice().unwrap().window.shift() < wide.slice().unwrap().window.shift(), "the wider chart reads a finer window");
    assert_eq!(page.sources().count(), 1, "the old window's source is released");
    assert!(!page.engine().is_live(before));
}

static ARMY_LINES: View = View {
    kind: "test",
    view: "army-lines",
    title: "Synthetic army",
    group: "Test",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Reads { dataset: &dataset::catalogue::ARMY, params: &[] }],
    options: &[],
    program: Program::TimeChart(Stepping { project: chart, step: chart_step, trailing: |_| None }),
    choose: None,
};

#[test]
fn a_table_dataset_with_a_series_answers_its_chart_from_its_series_files_and_its_table_from_its_chain() {
    let branch = Span::new(160_000, 160_000 + 3_000).unwrap();
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let root = Root::new("table-series", branch);
    root.write(&army, &series(branch, 5, &[]), branch.last(), true);
    root.write_chain(&army);
    let mut store = root.store();
    let options = ARMY_LINES.options(Vec::new()).unwrap();
    let scope = crate::page::scope(&ARMY_LINES, &options, &army, Rect::new(0.0, 0.0, 640.0, 300.0)).expect("a chart has a window rule");
    assert_eq!(scope.px, 512, "a chart over a table dataset's series has a pixel class");
    let found = ask(&mut store, &army, branch.last(), scope);
    let (slice, shows, quality) = window(&found);
    assert_eq!((shows, quality), (branch.last(), Quality::Exact));
    assert!(matches!(slice.window.base, views::Base::Series(_)), "read as a series");
    let table = store.read(&army, &Request { source: 0, hour: branch.last(), generation: 0, serial: 0, window: None }).found;
    assert!(matches!(table, Found::Reading { content: Content::Table(_), .. }), "the table is asked of its chain file: {table:?}");
}

static RIVALS: Descriptor = Descriptor { name: "test.rivals", title: "Synthetic rival scores", ..SCORES };

static BOTH: View = View {
    kind: "test",
    view: "both",
    title: "Synthetic scores and pairs",
    group: "Test",
    label: "Lines",
    family: Family::TimeChart,
    reads: &[Reads { dataset: &SCORES, params: &[] }, Reads { dataset: &RIVALS, params: &[] }],
    options: &[],
    program: Program::TimeChart(Stepping { project: chart, step: chart_step, trailing: |_| None }),
    choose: None,
};

static MARKED_BY_PAIRS: View = View { view: "marked", reads: &[Reads { dataset: &SCORES, params: &[] }, Reads { dataset: &PAIRS, params: &[] }], ..BOTH };

#[test]
fn a_view_with_two_declared_reads_cannot_silently_run_on_only_the_first() {
    let branch = Span::new(0, 1_000).unwrap();
    let placed = Page::new(vec![Placement { key: 0, view: &BOTH, options: BOTH.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 300.0) }], branch);
    let refused = placed.err().expect("a view that reads two datasets is not hosted on the first");
    assert_eq!(refused, views::ViewError::Beside { view: "test/both".to_owned(), dataset: "test.rivals" });
    assert!(Page::new(vec![Placement { key: 0, view: &MARKED_BY_PAIRS, options: MARKED_BY_PAIRS.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 300.0) }], branch).is_ok(), "a history beside a chart is read as its markers, not dropped");
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let again = page.arrange(vec![Placement { key: 0, view: &BOTH, options: BOTH.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 300.0) }]);
    assert!(matches!(again, Err(views::ViewError::Beside { .. })), "nor arranged onto a page: {again:?}");
}

#[test]
fn paused_charts_of_different_widths_both_recover_when_the_bake_finishes() {
    let branch = Span::new(180_000, 180_000 + 2 * YEAR).unwrap();
    let hours = series(branch, 6, &[]);
    let root = Root::new("recover", branch);
    root.write(&scores(), &hours, branch.first() + 3_000, true);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0)), (&CHART, Rect::new(0.0, 0.0, 1_400.0, 300.0))], branch);
    assert_ne!(page.hosted(0).source(), page.hosted(1).source(), "two widths are two sources of one instance");
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    page.progress(&mut store);
    for _ in 0..3 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    for widget in 0..2 {
        assert!(matches!(page.hosted(widget).body(), Body::Held { .. }), "widget {widget} holds what is baked: {:?}", page.hosted(widget).body());
    }
    drop(store);
    root.discard(&scores());
    root.write(&scores(), &hours, branch.last(), true);
    let mut store = root.store();
    let progress = store.progress(&scores());
    page.set_progress(&scores(), progress);
    for _ in 0..2 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    for widget in 0..2 {
        assert_eq!(page.hosted(widget).body(), &Body::Picture, "widget {widget} wakes when its instance's bake finishes");
    }
}

#[test]
fn a_complete_army_table_with_a_missing_series_is_incomplete_until_the_series_arrives() {
    let branch = Span::new(200_000, 200_000 + 6_000).unwrap();
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let root = Root::new("army-unit", branch);
    root.write_chain(&army);
    let mut store = root.store();
    let table = store.progress(&army);
    assert!(table.hours_baked < table.hours && table.days_baked < table.days, "a complete table without its series files is not a baked unit: {table:?}");
    root.write(&army, &series(branch, 5, &[]), branch.last(), true);
    let whole = store.progress(&army);
    assert_eq!((whole.hours_baked, whole.days_baked), (whole.hours, whole.days), "the unit is baked once its series files arrive, and the store sees it: {whole:?}");
    root.write(&scores(), &series(branch, 5, &[]), branch.last(), false);
    let hours_only = store.progress(&scores());
    assert_eq!((hours_only.hours_baked, hours_only.days_baked), (0, 0), "an hour file without its levels is not a baked unit: {hours_only:?}");
    let scope = Scope { trailing: None, px: 512, zoom: None, log: None };
    assert!(matches!(ask(&mut store, &scores(), branch.last(), scope), Found::Nothing), "and a window shows nothing of it");
}

#[test]
fn a_window_blocked_by_an_earlier_chunk_waits_for_its_repair() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("blocked", branch);
    root.write(&scores(), &series(branch, 6, &[]), branch.last(), true);
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let hour = 5_000;
    let scope = crate::page::scope(&CHART, &CHART.options(Vec::new()).unwrap(), &scores(), rect).unwrap();
    let (_, shift) = window_at(branch, &scope, hour);
    let level = chart_read::level_for(shift).map_or(Level::Hour, |l| Level::Shift(LEVELS[l]));
    let early = dataset::chunks(branch)[0];
    let path = root.cache.stream_path(&stream_key(&root.recording, &scores(), early, level));
    let good = std::fs::read(&path).unwrap();
    let mut bad = good.clone();
    let at = bad.len() / 2;
    bad[at] ^= 0x5a;
    std::fs::write(&path, &bad).unwrap();
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, rect)], branch);
    let clock = Clock { position: f64::from(hour) + 0.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let named = dataset::Failure::Damaged { instance: scores(), chunk: early }.to_string();
    let mut reports = Vec::new();
    for frame in 0..4 {
        let asked = page.frame(&clock);
        reports.extend(asked.damaged);
        assert!(frame == 0 || asked.requests.is_empty(), "frame {frame}: a window whose earlier chunk is damaged is not asked again before its repair: {:?}", asked.requests);
        for request in asked.requests {
            let delivery = store.read(page.engine().instance(request.source), &request);
            page.deliver(delivery);
        }
        page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
        if frame > 0 {
            let Body::Failed { failure, .. } = page.hosted(0).body() else { panic!("frame {frame}: the widget shows {:?}", page.hosted(0).body()) };
            assert_eq!(failure.reason.as_deref(), Some(named.as_str()), "the failure names the earlier chunk");
        }
    }
    assert_eq!(reports, [crate::core::Damage { instance: scores(), chunk: early }], "the damaged chunk is reported once");
    std::fs::write(&path, &good).unwrap();
    store.repaired(&reports[0]);
    page.repaired(&reports[0]);
    for _ in 0..2 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    assert_eq!(page.hosted(0).body(), &Body::Picture, "after the repair the window is read again");
}

pub(crate) fn rewrite_hours(root: &Root, instance: &Instance, chunk: Span, hours: &[(i32, Vec<u8>)]) {
    let key = stream_key(&root.recording, instance, chunk, Level::Hour);
    assert!(root.cache.discard_stream(&key).unwrap());
    let kept: Vec<&(i32, Vec<u8>)> = hours.iter().filter(|(h, _)| chunk.contains(*h)).collect();
    let (first, rest) = kept.split_first().unwrap();
    let mut writer = root.cache.stream_writer(&key, chunk, &first.1).unwrap();
    for (hour, bytes) in rest {
        writer.append_hour(*hour, bytes).unwrap();
    }
    writer.close().unwrap();
}

#[test]
fn an_invalid_history_record_names_its_chunk_for_rebake() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("bad-record", branch);
    let good = history(branch, 5, &[]);
    root.write(&pairs(), &good, branch.last(), true);
    let early = dataset::chunks(branch)[0];
    let mut bad = good;
    bad[300].1.push(0xff);
    rewrite_hours(&root, &pairs(), early, &bad);
    let mut store = root.store();
    let found = ask(&mut store, &pairs(), 5_000, Scope { trailing: None, px: 0, zoom: None, log: None });
    assert!(matches!(found, Found::Damaged { chunk: c, .. } if c == early), "a stream that reads but holds a malformed record is damage of its unit: {found:?}");
    let lines = series(branch, 5, &[]);
    root.write(&scores(), &lines, branch.last(), true);
    let late = dataset::chunks(branch)[1];
    let scope = Scope { trailing: None, px: 512, zoom: None, log: None };
    let (_, shift) = window_at(branch, &scope, 5_000);
    let edge = i32::try_from(dataset::level::bucket_start(dataset::level::bucket_of(5_000, shift), shift)).unwrap();
    let mut bad = lines;
    let at = bad.iter().position(|(h, _)| *h == edge + 1).unwrap();
    bad[at].1.push(0xff);
    rewrite_hours(&root, &scores(), late, &bad);
    let found = ask(&mut store, &scores(), 5_000, scope);
    assert!(matches!(found, Found::Damaged { chunk: c, .. } if c == late), "and so is a series record the open bucket reads: {found:?}");
}

#[test]
fn discarding_zoom_scopes_releases_their_store_windows() {
    let branch = Span::new(220_000, 220_000 + 2 * YEAR).unwrap();
    let root = Root::new("zooms", branch);
    root.write(&scores(), &series(branch, 6, &[]), branch.last(), true);
    let mut store = root.store();
    let mut engine = crate::core::Engine::new();
    engine.set_extent(branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let mut shown: Option<usize> = None;
    for range in 0..100 {
        let a = branch.first() + range * 97;
        let source = engine.source(scores(), Some(Scope { trailing: None, px: 512, zoom: Some((a, a + 400)), log: None }));
        if let Some(old) = shown.replace(source).filter(|old| *old != source) {
            engine.release(old);
        }
        for request in engine.frame(&clock).requests {
            let delivery = store.read(engine.instance(request.source), &request);
            engine.deliver(delivery);
        }
        engine.presented();
        assert!(engine.decide(source, false).now.is_some(), "range {range} is read and shown");
    }
    assert_eq!(store.windows(), 1, "after a hundred ranges the store holds the one window still shown");
}

#[test]
fn a_resized_chart_holds_its_last_displayed_resolution_while_the_next_hour_loads() {
    let branch = Span::new(240_000, 240_000 + 3 * YEAR).unwrap();
    let root = Root::new("resize-hold", branch);
    root.write(&scores(), &series(branch, 8, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let hour = branch.last() - 10;
    let mut clock = Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    drive(&mut page, &mut store, &kit, &clock);
    let (coarse, _) = page.hosted(0).shows().unwrap();
    page.place(0, Rect::new(0.0, 0.0, 1_400.0, 300.0));
    drive(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Picture);
    let (fine, _) = page.hosted(0).shows().unwrap();
    assert!(fine.slice().unwrap().window.shift() < coarse.slice().unwrap().window.shift(), "the wider chart displays a finer window");
    clock.position += 1.0;
    let _late = page.frame(&clock);
    page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!(matches!(page.hosted(0).body(), Body::Held { .. }), "the next hour is not answered yet: {:?}", page.hosted(0).body());
    let (held, at) = page.hosted(0).shows().unwrap();
    assert_eq!((held.slice().unwrap().window.shift(), at), (fine.slice().unwrap().window.shift(), hour), "the picture held is the finer one last displayed, not the superseded coarse window");
}

#[test]
fn hovering_after_a_fine_zoom_keeps_the_selected_window() {
    let branch = Span::new(260_000, 260_000 + 3 * YEAR).unwrap();
    let root = Root::new("zoom-hover", branch);
    root.write(&scores(), &series(branch, 8, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 500.0, 300.0);
    let mut page = page(&[(&CHART, rect)], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    drive(&mut page, &mut store, &kit, &clock);
    let centre = page.panel_of::<TimeChart>(0).unwrap().layout().unwrap().plot.centre();
    let at = scene_marks::Point::new(centre.x + rect.x0, centre.y + rect.y0);
    for _ in 0..60 {
        if page.hosted(0).zoom().is_some_and(|(a, z)| z - a <= 400) {
            break;
        }
        page.input(0, &kit.cx(), crate::page::Input::Wheel { at, delta: scene_marks::Point::new(0.0, -1.0) });
    }
    let zoom = page.hosted(0).zoom().expect("the chart is zoomed in");
    assert!(zoom.1 - zoom.0 <= 400, "zoomed to hourly resolution: {zoom:?}");
    drive(&mut page, &mut store, &kit, &clock);
    drive(&mut page, &mut store, &kit, &clock);
    let (content, _) = page.hosted(0).shows().unwrap();
    assert_eq!(content.slice().unwrap().window.shift(), 0, "the zoom is read hour by hour");
    let (source, projected) = (page.hosted(0).source(), page.hosted(0).work().projected);
    page.input(0, &kit.cx(), crate::page::Input::Move(at));
    drive(&mut page, &mut store, &kit, &clock);
    page.input(0, &kit.cx(), crate::page::Input::Move(scene_marks::Point::new(at.x + 20.0, at.y)));
    drive(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).zoom(), Some(zoom), "the zoom survives the hover");
    assert_eq!(page.engine().scope(page.hosted(0).source()).and_then(|s| s.zoom), Some(zoom), "and so does the source's window");
    assert_eq!((page.hosted(0).source(), page.hosted(0).work().projected), (source, projected), "nothing is read or projected again for a pointer move");
}

#[test]
fn seeking_repeatedly_with_a_stalled_reader_bounds_the_store_work_before_the_latest_seek() {
    let branch = Span::new(280_000, 280_000 + 3 * YEAR).unwrap();
    let root = Root::new("scrub", branch);
    root.write(&scores(), &series(branch, 8, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let mut queued: Vec<Vec<Request>> = Vec::new();
    let mut clock = Clock { position: 0.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    for seek in 0..20 {
        clock = Clock { position: f64::from(branch.first() + 500 + seek * 1_000), generation: u64::try_from(seek).unwrap(), ..clock };
        queued.push(page.frame(&clock).requests);
        page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    }
    let last = queued.last().unwrap().len();
    let wanted = page.wanted();
    let mut read = Vec::new();
    for job in queued {
        for request in job.into_iter().filter(|request| wanted.wants(request)) {
            read.push(request.generation);
            let delivery = store.read(page.engine().instance(request.source), &request);
            page.deliver(delivery);
        }
    }
    assert_eq!(read, vec![19; last], "twenty queued scrub positions read only what the latest seek asked");
    page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::Picture);
}

fn flagged_chart(_: &Options, slice: &views::Slice, _: &views::Beside<'_>, hour: i32) -> Result<Valid<TimeChartModel>, String> {
    let origin = slice.window.first.max(hour - 10);
    let mut b = widget_time_chart::TimeChartBuilder::lines(origin, hour, "Score", Format::Integer);
    for (slot, tag) in ["AAA", "BBB"].into_iter().enumerate() {
        let who = widget_time_chart::Who::named(tag, widget_core::model::Paint::Series(u8::try_from(slot).unwrap())).art(widget_core::Art::new(format!("flag:{tag}"), tag));
        b.line(tag, who).reading(hour, widget_core::Value::known(widget_core::Fixed::from(i64::try_from(slot).unwrap() + 1)));
    }
    b.build().map_err(|e| e.to_string())
}

fn flagged_runs(_: &Options, slice: &views::Slice, _: &views::Beside<'_>, hour: i32) -> Result<Valid<TimelineModel>, String> {
    let first = slice.window.first.max(hour - 10);
    let mut b = widget_timeline::TimelineBuilder::new(hour, first);
    let name = widget_core::TextValue::from_option(Some("CCC"), widget_core::Reason::new("no name").unwrap());
    b.lane("CCC", name).flag(widget_core::Art::new("flag:CCC", "CCC"));
    b.run("CCC", "r", first, None);
    b.build().map_err(|e| e.to_string())
}

fn chart_unstepped(_: &Options, _: &views::Slice, _: &views::Beside<'_>, _: &mut Valid<TimeChartModel>, _: &[(i32, views::Gain)], _: i32) -> Result<(), String> {
    Err("projected each hour".to_owned())
}

fn runs_unstepped(_: &Options, _: &views::Slice, _: &views::Beside<'_>, _: &mut Valid<TimelineModel>, _: &[(i32, views::Gain)], _: i32) -> Result<(), String> {
    Err("projected each hour".to_owned())
}

static FLAG_CHART: View = View { program: Program::TimeChart(Stepping { project: flagged_chart, step: chart_unstepped, trailing: |_| None }), view: "flag-chart", ..CHART };
static FLAG_RUNS: View = View { program: Program::Timeline(Stepping { project: flagged_runs, step: runs_unstepped, trailing: |_| None }), view: "flag-runs", ..TIMELINE };

#[test]
fn a_chart_and_a_timeline_whose_lines_are_countries_ask_for_those_countries_flags() {
    let branch = Span::new(300_000, 300_000 + YEAR).unwrap();
    let root = Root::new("flags", branch);
    root.write(&scores(), &series(branch, 4, &[]), branch.last(), true);
    root.write(&pairs(), &history(branch, 4, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let mut page = page(&[(&FLAG_CHART, rect), (&FLAG_RUNS, rect)], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    for _ in 0..2 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    let wants = |widget: usize| -> Vec<String> {
        page.hosted(widget).wants().iter().map(|(handle, _)| handle.to_string()).collect()
    };
    assert_eq!((page.hosted(0).body(), page.hosted(1).body()), (&Body::Picture, &Body::Picture));
    let chart_flags = wants(0);
    assert!(chart_flags.contains(&"flag:AAA".to_owned()) && chart_flags.contains(&"flag:BBB".to_owned()), "the chart asks for its countries' flags: {chart_flags:?}");
    assert!(wants(1).contains(&"flag:CCC".to_owned()), "the timeline asks for its lane's flag: {:?}", wants(1));
}

fn settle_paused(page: &mut Page, store: &mut Store, kit: &Kit, clock: &Clock) {
    page.progress(store);
    for _ in 0..3 {
        drive(page, store, kit, clock);
    }
}

#[test]
fn completion_retries_both_paused_scopes_of_one_score_instance() {
    let branch = Span::new(320_000, 320_000 + 2 * YEAR).unwrap();
    let hours = series(branch, 6, &[]);
    let root = Root::new("level-wakes", branch);
    root.write(&scores(), &hours, branch.last(), false);
    root.levels(&scores(), &hours, branch.last() - 3_000);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0)), (&CHART, Rect::new(0.0, 0.0, 1_400.0, 300.0))], branch);
    assert_ne!(page.hosted(0).source(), page.hosted(1).source(), "two scopes of one instance");
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    for widget in 0..2 {
        assert!(matches!(page.hosted(widget).body(), Body::Held { .. }), "widget {widget}: the hour file is whole but a level lags, so the chart holds what every file supports: {:?}", page.hosted(widget).body());
    }
    drop(store);
    root.levels(&scores(), &hours, branch.last());
    let mut store = root.store();
    settle_paused(&mut page, &mut store, &kit, &clock);
    for widget in 0..2 {
        assert_eq!(page.hosted(widget).body(), &Body::Picture, "widget {widget}: the level's commit moves the unit's frontier, and every scope of the instance asks again");
    }
}

#[test]
fn a_table_series_level_becoming_available_wakes_its_chart() {
    let branch = Span::new(340_000, 340_000 + 6_000).unwrap();
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let hours = series(branch, 5, &[]);
    let root = Root::new("army-level-wakes", branch);
    root.write_chain(&army);
    root.write(&army, &hours, branch.last(), false);
    root.levels(&army, &hours, branch.last() - 2_000);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&ARMY_LINES, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert!(matches!(page.hosted(0).body(), Body::Held { .. }), "a complete table and hour file with a lagging level: {:?}", page.hosted(0).body());
    drop(store);
    root.levels(&army, &hours, branch.last());
    let mut store = root.store();
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Picture, "the level's commit moves the unit's progress and wakes the chart");
}

#[test]
fn a_stream_opened_at_the_minimum_representable_hour_reads_that_hour_once() {
    let branch = Span::new(i32::MIN, i32::MIN + 2_000).unwrap();
    let root = Root::new("minimum", branch);
    root.write(&scores(), &series(branch, 3, &[]), branch.last(), true);
    let mut store = root.store();
    let found = ask(&mut store, &scores(), i32::MIN, Scope { trailing: None, px: 512, zoom: None, log: None });
    let (slice, shows, quality) = window(&found);
    assert_eq!((shows, quality, slice.through, slice.window.first), (i32::MIN, Quality::Exact, i32::MIN, i32::MIN), "the first representable hour is read");
    assert_eq!(store.cost().hour_entries, 1, "and read once");
}

fn damaged_chunk(found: &Found) -> Option<Span> {
    match found {
        Found::Damaged { chunk, .. } => Some(*chunk),
        _ => None,
    }
}

#[test]
fn evicting_an_unopened_level_invalidates_completion_and_wakes_the_paused_chart_after_rebake() {
    let branch = Span::new(360_000, 360_000 + 4_000).unwrap();
    let hours = series(branch, 6, &[]);
    let root = Root::new("evicted-level", branch);
    root.write(&scores(), &hours, branch.last(), true);
    let mut store = root.store();
    let whole = store.progress(&scores());
    assert_eq!((whole.hours_baked, whole.days_baked), (whole.hours, whole.days), "the unit is whole before any chart opens it");
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let scope = crate::page::scope(&CHART, &CHART.options(Vec::new()).unwrap(), &scores(), rect).unwrap();
    let (_, shift) = window_at(branch, &scope, branch.last());
    let level = chart_read::level_for(shift).map(|l| Level::Shift(LEVELS[l])).expect("the chart reads a stored level");
    let chunk = dataset::chunks(branch)[0];
    assert!(root.cache.discard_stream(&stream_key(&root.recording, &scores(), chunk, level)).unwrap(), "eviction removes the level nothing has opened");
    let kit = Kit::new();
    let mut page = page(&[(&CHART, rect)], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    let after = store.progress(&scores());
    assert!(after.hours_baked < after.hours || after.days_baked < after.days, "a read that finds the level gone revalidates the unit's completion: {after:?}");
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert_ne!(page.hosted(0).body(), &Body::Picture, "nothing whole is shown while the level is missing");
    drop(store);
    root.levels(&scores(), &hours, branch.last());
    let mut store = root.store();
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Picture, "the paused chart wakes when the unit is rebaked");
}

#[test]
fn a_subjects_unit_without_its_initial_seed_cannot_be_shown_as_exact_empty_history() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("unseeded", branch);
    let good = history(branch, 5, &[]);
    root.write(&pairs(), &good, branch.last(), true);
    let early = dataset::chunks(branch)[0];
    let mut bad = good;
    assert!(!bad[0].1.is_empty(), "the first entry seeds the relations open at the chunk's start");
    bad[0].1.clear();
    rewrite_hours(&root, &pairs(), early, &bad);
    let mut store = root.store();
    let found = ask(&mut store, &pairs(), 50, Scope { trailing: None, px: 0, zoom: None, log: None });
    assert_eq!(damaged_chunk(&found), Some(early), "a chunk whose first entry holds no seed is damage of its unit, not an exact empty history: {found:?}");
}

#[test]
fn a_bad_history_record_inside_a_short_read_still_names_its_unit() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("short-bad", branch);
    let good = history(branch, 5, &[]);
    root.write(&pairs(), &good, branch.last(), true);
    let (mut damaged, mut clean) = (root.store(), root.store());
    for store in [&mut damaged, &mut clean] {
        let whole = store.progress(&pairs());
        assert_eq!(whole.hours_baked, whole.hours, "the unit is whole when progress first sees it");
    }
    let early = dataset::chunks(branch)[0];
    let partial: Vec<(i32, Vec<u8>)> = good.iter().filter(|(h, _)| *h <= 300).cloned().collect();
    let mut bad = partial.clone();
    bad[200].1.push(0xff);
    rewrite_hours(&root, &pairs(), early, &bad);
    let scope = Scope { trailing: None, px: 0, zoom: None, log: None };
    let found = ask(&mut damaged, &pairs(), 500, scope.clone());
    assert_eq!(damaged_chunk(&found), Some(early), "a record that does not decode in the hours that arrived is damage of its unit, however short the read: {found:?}");
    rewrite_hours(&root, &pairs(), early, &partial);
    let found = ask(&mut clean, &pairs(), 500, scope);
    assert!(matches!(found, Found::Reading { shows: 300, quality: Quality::Beyond, .. }), "a clean prefix followed by hours not there shows the prefix and waits for progress: {found:?}");
}

struct Fallback {
    root: Root,
    army: Instance,
    chunks: Vec<Span>,
    path: std::path::PathBuf,
    good: Vec<u8>,
    bad: Vec<u8>,
}

fn fallback(name: &str) -> Fallback {
    let branch = Span::new(0, 3 * 4_320 - 1).unwrap();
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let root = Root::new(name, branch);
    root.write_chain(&army);
    let chunks = dataset::chunks(branch);
    assert!(root.cache.discard(&dataset::cache_key(&root.recording, &army, chunks[1])).unwrap(), "the asked hour's unit is not baked");
    let early = dataset::cache_key(&root.recording, &army, chunks[0]);
    assert!(root.cache.discard(&early).unwrap());
    let marked = {
        use widget_core::model::{Cell, Column, RowKey, Table};
        let mut table = Table::new(vec![Column::new("name", "name")]);
        table.push(RowKey::from("AAA"), vec![Cell::Text(widget_core::TextValue::from_option(Some("marker 4319"), widget_core::Reason::new("no name").unwrap()))]).unwrap();
        Arc::new(dataset::State::new(table))
    };
    let mut writer = root.cache.writer(&early, chunks[0], || dataset::StateCodec::of(army.descriptor), || Arc::new(dataset::State::default())).unwrap();
    for day in 0..chunks[0].day_count() {
        writer.append_day(day, None).unwrap();
    }
    for hour in chunks[0].first() + 1..=chunks[0].last() {
        writer.append_hour(hour, (hour == chunks[0].last()).then_some(&marked)).unwrap();
    }
    writer.close().unwrap();
    let path = root.cache.path(&early);
    let good = std::fs::read(&path).unwrap();
    let mut bad = good.clone();
    let at = bad.windows(11).position(|w| w == b"marker 4319").expect("the stored last hour");
    bad[at] = b'M';
    std::fs::write(&path, &bad).unwrap();
    Fallback { root, army, chunks, path, good, bad }
}

fn played(page: &mut Page, store: &mut Store, kit: &Kit, clock: &Clock, frames: usize) -> (Vec<crate::core::Damage>, Vec<Request>) {
    let (mut reports, mut asked) = (Vec::new(), Vec::new());
    for _ in 0..frames {
        let frame = page.frame(clock);
        reports.extend(frame.damaged);
        for request in frame.requests {
            let delivery = store.read(page.engine().instance(request.source), &request);
            asked.push(request);
            page.deliver(delivery);
        }
        page.update(&kit.cx(), clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    }
    (reports, asked)
}

#[test]
fn a_table_waiting_on_a_damaged_earlier_fallback_stops_reasking() {
    let Fallback { root, army, chunks, .. } = fallback("fallback");
    let branch = root.branch;
    let hour = 5_000;
    let probe = root.store().read(&army, &Request { source: 0, hour, generation: 0, serial: 0, window: None }).found;
    assert_eq!(damaged_chunk(&probe), Some(chunks[0]), "the table falls back to the damaged earlier unit: {probe:?}");
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&*METER, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(hour) + 0.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let named = dataset::Failure::Damaged { instance: army.clone(), chunk: chunks[0] }.to_string();
    for frame in 0..4 {
        let asked = page.frame(&clock);
        assert!(frame == 0 || asked.requests.is_empty(), "frame {frame}: an hour whose answer depends on a damaged earlier unit is not asked again: {:?}", asked.requests);
        for request in asked.requests {
            let delivery = store.read(page.engine().instance(request.source), &request);
            page.deliver(delivery);
        }
        page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
        let Body::Failed { failure, .. } = page.hosted(0).body() else { panic!("frame {frame}: the widget shows {:?}", page.hosted(0).body()) };
        assert_eq!(failure.reason.as_deref(), Some(named.as_str()), "frame {frame}: the failure names the earlier unit");
    }
    let later = chunks[2].first() + 100;
    let asked = page.frame(&Clock { position: f64::from(later), ..clock }).requests;
    assert_eq!(asked.iter().map(|r| r.hour).collect::<Vec<_>>(), [later], "a later hour is asked on its own");
    let delivery = store.read(&army, &asked[0]);
    assert!(matches!(delivery.found, Found::Reading { quality: Quality::Exact, .. }), "and its baked unit answers it: {:?}", delivery.found);
    assert!(page.deliver(delivery));
}

#[test]
fn a_paused_unit_rebuilt_into_identical_bad_bytes_stops_requesting_repairs() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("same-damage", branch);
    root.write(&scores(), &series(branch, 6, &[]), branch.last(), true);
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let hour = 5_000;
    let scope = crate::page::scope(&CHART, &CHART.options(Vec::new()).unwrap(), &scores(), rect).unwrap();
    let (_, shift) = window_at(branch, &scope, hour);
    let level = chart_read::level_for(shift).map_or(Level::Hour, |l| Level::Shift(LEVELS[l]));
    let early = dataset::chunks(branch)[0];
    let path = root.cache.stream_path(&stream_key(&root.recording, &scores(), early, level));
    let mut bad = std::fs::read(&path).unwrap();
    let at = bad.len() / 2;
    bad[at] ^= 0x5a;
    std::fs::write(&path, &bad).unwrap();
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, rect)], branch);
    let clock = Clock { position: f64::from(hour) + 0.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let mut reports = Vec::new();
    let frames = |page: &mut Page, store: &mut Store, reports: &mut Vec<crate::core::Damage>| {
        for _ in 0..4 {
            let asked = page.frame(&clock);
            reports.extend(asked.damaged);
            for request in asked.requests {
                let delivery = store.read(page.engine().instance(request.source), &request);
                page.deliver(delivery);
            }
            page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
        }
    };
    frames(&mut page, &mut store, &mut reports);
    assert_eq!(reports.len(), 1, "the damage is reported once");
    std::fs::write(&path, &bad).unwrap();
    store.bake_ended();
    page.bake_ended();
    frames(&mut page, &mut store, &mut reports);
    assert_eq!(reports.len(), 1, "a bake that writes the same damage again asks for no further repair");
    let named = dataset::Failure::Damaged { instance: scores(), chunk: early }.to_string();
    let Body::Failed { failure, .. } = page.hosted(0).body() else { panic!("the widget shows {:?}", page.hosted(0).body()) };
    assert!(failure.detail.contains(&named) && failure.detail.contains("baked again"), "the settled failure names the unit and says it was baked again: {}", failure.detail);
    assert!(page.retry(0), "the user's retry asks for the unit again");
    frames(&mut page, &mut store, &mut reports);
    assert_eq!(reports.len(), 2, "and reports it once more");
}

#[test]
fn stalled_playback_skips_passed_and_released_serials_before_reading_the_store() {
    use crate::core::AHEAD;
    let branch = Span::new(380_000, 380_000 + 3 * YEAR).unwrap();
    let root = Root::new("stalled-play", branch);
    root.write(&scores(), &series(branch, 8, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let mut page = page(&[(&CHART, rect)], branch);
    let mut clock = Clock { position: f64::from(branch.first() + 1_000), speed: 1_440.0, frame_rate: 30.0, playing: true, generation: 0 };
    let mut queued: Vec<Request> = Vec::new();
    for _ in 0..30 {
        clock.position += 48.0;
        queued.extend(page.frame(&clock).requests);
        page.update(&kit.cx(), &clock, 1.0 / 30.0, Fades::NONE, |_, _| {});
    }
    let wanted = page.wanted();
    let mut read = 0;
    for request in &queued {
        if wanted.wants(request) {
            read += 1;
            let delivery = store.read(page.engine().instance(request.source), request);
            assert!(page.deliver(delivery), "a read the worker performs is one the engine still takes");
        }
    }
    assert!(read > 0 && read <= AHEAD + 1, "of {} queued reads, {read} reach the store: only those still outstanding", queued.len());
    clock.position += 48.0;
    let released = page.frame(&clock).requests;
    assert!(!released.is_empty());
    page.arrange(Vec::new()).unwrap();
    assert!(released.iter().all(|r| !wanted.wants(r)), "a released source's queued reads are skipped");
    let mut other = self::page(&[(&CHART, rect)], branch);
    let dropped = other.frame(&clock).requests;
    let other_wanted = other.wanted();
    assert!(!dropped.is_empty() && dropped.iter().all(|r| other_wanted.wants(r)));
    drop(other);
    assert!(dropped.iter().all(|r| !other_wanted.wants(r)), "a dropped page's queued reads are skipped");
}

#[test]
fn a_withheld_instance_answers_its_widgets_with_the_bakes_reason_and_recovers_when_a_later_bake_succeeds() {
    let branch = Span::new(400_000, 400_000 + 2 * YEAR).unwrap();
    let hours = series(branch, 6, &[]);
    let root = Root::new("withheld", branch);
    root.write(&scores(), &hours, branch.first() + 3_000, true);
    let manifest = dataset::Manifest { recording: root.recording.clone(), span: branch };
    let reason = "the fold refused hour 403001 of the scores";
    let version = |instance: &Instance| registered(instance.name()).map_or(0, |registration| registration.descriptor().version);
    dataset::write_report(&root.cache, &manifest, &[(scores().to_string(), version(&scores()), dataset::Reported::Withheld(reason.to_owned())), (pairs().to_string(), version(&pairs()), dataset::Reported::Whole)]).unwrap();
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    let Body::Failed { failure, .. } = page.hosted(0).body() else { panic!("a withheld dataset is a named failure, not a wait: {:?}", page.hosted(0).body()) };
    assert!(failure.detail.contains(reason) && failure.detail.contains(&scores().to_string()), "the failure names the dataset and the bake's reason: {}", failure.detail);
    root.discard(&scores());
    root.write(&scores(), &hours, branch.last(), true);
    dataset::write_report(&root.cache, &manifest, &[(scores().to_string(), version(&scores()), dataset::Reported::Whole), (pairs().to_string(), version(&pairs()), dataset::Reported::Whole)]).unwrap();
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Picture, "a later report without the line clears it and the bake's files are read");
}

#[test]
fn two_stores_of_one_file_with_different_content_give_their_own_recordings() {
    let branch = Span::new(0, 1_000).unwrap();
    let root = Root::new("variants", branch);
    let variant = |label: &str, byte: u8| Recording { content: Some(([byte; 32], label.to_owned())), ..root.recording.clone() };
    let (english, german) = (variant("english", 1), variant("german", 2));
    let a = Store::new(root.cache.clone(), english.clone(), branch, registered);
    let b = Store::new(root.cache.clone(), german.clone(), branch, registered);
    assert_eq!((a.recording(), b.recording()), (&english, &german), "each store says the variant it was opened with");
}

fn report(root: &Root, lines: &[(Instance, dataset::Reported)]) {
    let manifest = dataset::Manifest { recording: root.recording.clone(), span: root.branch };
    let version = |instance: &Instance| registered(instance.name()).map_or(0, |registration| registration.descriptor().version);
    let lines: Vec<(String, u32, dataset::Reported)> = lines.iter().map(|(instance, reported)| (instance.to_string(), version(instance), reported.clone())).collect();
    dataset::write_report(&root.cache, &manifest, &lines).unwrap();
}

#[test]
fn a_report_only_withholding_wakes_a_paused_window_with_unchanged_frontiers() {
    let branch = Span::new(420_000, 420_000 + YEAR).unwrap();
    let root = Root::new("report-only", branch);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert!(!matches!(page.hosted(0).body(), Body::Failed { .. } | Body::Picture), "nothing is baked yet: {:?}", page.hosted(0).body());
    let before = store.progress(&scores());
    let reason = "the fold refused hour 420000 of the scores";
    report(&root, &[(scores(), dataset::Reported::Withheld(reason.to_owned()))]);
    settle_paused(&mut page, &mut store, &kit, &clock);
    let after = store.progress(&scores());
    assert_eq!((before.hours_baked, before.days_baked), (after.hours_baked, after.days_baked), "the bake wrote no hour");
    let Body::Failed { failure, .. } = page.hosted(0).body() else { panic!("the paused window learns of the withholding: {:?}", page.hosted(0).body()) };
    assert!(failure.detail.contains(reason), "{}", failure.detail);
}

#[test]
fn an_unreadable_report_cannot_reenable_a_previously_withheld_prefix() {
    let branch = Span::new(460_000, 460_000 + YEAR).unwrap();
    let root = Root::new("unreadable-report", branch);
    root.write(&scores(), &series(branch, 6, &[]), branch.first() + 3_000, true);
    root.write(&pairs(), &history(branch, 5, &[]), branch.last(), true);
    let reason = "the fold refused hour 463001 of the scores";
    report(&root, &[(scores(), dataset::Reported::Withheld(reason.to_owned()))]);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let mut clock = Clock { position: f64::from(branch.first() + 2_000), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert!(matches!(page.hosted(0).body(), Body::Failed { failure, .. } if failure.detail.contains(reason)), "{:?}", page.hosted(0).body());
    let manifest = dataset::Manifest { recording: root.recording.clone(), span: branch };
    std::fs::write(dataset::report_path(&root.cache, &manifest), "battleplan-bake-report=99\n").unwrap();
    settle_paused(&mut page, &mut store, &kit, &clock);
    clock = Clock { position: f64::from(branch.first() + 1_500), generation: 1, ..clock };
    settle_paused(&mut page, &mut store, &kit, &clock);
    let Body::Failed { failure, .. } = page.hosted(0).body() else { panic!("an unreadable report does not re-enable the withheld prefix: {:?}", page.hosted(0).body()) };
    assert!(failure.detail.contains(reason), "the last known withholding is kept: {}", failure.detail);
    let found = ask(&mut root.store(), &pairs(), branch.first() + 1_500, Scope { trailing: None, px: 0, zoom: None, log: None });
    assert!(matches!(&found, Found::Failed(why) if why.contains("report cannot be read")), "an instance with no known status while the report is unreadable is a named failure: {found:?}");
}

#[test]
fn a_level_rebuilt_between_progress_polls_wakes_the_paused_chart() {
    let branch = Span::new(440_000, 440_000 + 4_000).unwrap();
    let hours = series(branch, 6, &[]);
    let root = Root::new("rebuilt-level", branch);
    root.write(&scores(), &hours, branch.last(), true);
    let mut store = root.store();
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let scope = crate::page::scope(&CHART, &CHART.options(Vec::new()).unwrap(), &scores(), rect).unwrap();
    let (_, shift) = window_at(branch, &scope, branch.last());
    let level = chart_read::level_for(shift).map(|l| Level::Shift(LEVELS[l])).expect("the chart reads a stored level");
    let kit = Kit::new();
    let mut page = page(&[(&CHART, rect)], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    page.progress(&mut store);
    assert!(root.cache.discard_stream(&stream_key(&root.recording, &scores(), dataset::chunks(branch)[0], level)).unwrap());
    for _ in 0..3 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    assert_ne!(page.hosted(0).body(), &Body::Picture, "the read found the level gone");
    root.levels(&scores(), &hours, branch.last());
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Picture, "the rebuilt level wakes the chart although every poll saw the unit whole");
}

#[test]
fn a_good_prefix_after_rebake_does_not_rearm_identical_damage_later_in_the_chunk() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("good-prefix", branch);
    let good = history(branch, 5, &[]);
    root.write(&pairs(), &good, branch.last(), true);
    let mut bad = good;
    bad[200].1.push(0xff);
    rewrite_hours(&root, &pairs(), dataset::chunks(branch)[0], &bad);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&TIMELINE, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let at = |hour: i32, generation: u64| Clock { position: f64::from(hour), speed: 0.0, frame_rate: 60.0, playing: false, generation };
    let (reports, _) = played(&mut page, &mut store, &kit, &at(250, 0), 3);
    assert_eq!(reports.len(), 1, "the record at 200 is damage");
    store.bake_ended();
    page.bake_ended();
    let (more, _) = played(&mut page, &mut store, &kit, &at(100, 1), 3);
    assert_eq!(page.hosted(0).body(), &Body::Picture, "the hours before the bad record read");
    let (again, _) = played(&mut page, &mut store, &kit, &at(250, 2), 3);
    assert!(more.is_empty() && again.is_empty(), "a good prefix does not show the failing record recovered, so the same damage is not reported again: {more:?} {again:?}");
    let Body::Failed { failure, .. } = page.hosted(0).body() else { panic!("{:?}", page.hosted(0).body()) };
    assert!(failure.detail.contains("baked again"), "{}", failure.detail);
}

#[test]
fn retrying_a_settled_fallback_requests_the_paused_hour_once() {
    let Fallback { root, .. } = fallback("retry-fallback");
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&*METER, Rect::new(0.0, 0.0, 640.0, 300.0))], root.branch);
    let clock = Clock { position: 5_000.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let (reports, _) = played(&mut page, &mut store, &kit, &clock, 3);
    assert_eq!(reports.len(), 1);
    store.bake_ended();
    page.bake_ended();
    let (none, _) = played(&mut page, &mut store, &kit, &clock, 3);
    assert!(none.is_empty(), "the same damage after a bake settles");
    assert!(matches!(page.hosted(0).body(), Body::Failed { failure, .. } if failure.detail.contains("baked again")), "{:?}", page.hosted(0).body());
    assert!(page.retry(0), "the retry clears the settled unit");
    let (reported, asked) = played(&mut page, &mut store, &kit, &clock, 3);
    assert_eq!(asked.iter().map(|r| r.hour).collect::<Vec<_>>(), [5_000], "the retry issues one new request for the paused hour");
    assert_eq!(reported.len(), 1, "and the damage it finds is reported once");
}

#[test]
fn a_successful_fallback_read_clears_the_unit_it_actually_showed() {
    let Fallback { root, path, good, .. } = fallback("fallback-cleared");
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&*METER, Rect::new(0.0, 0.0, 640.0, 300.0))], root.branch);
    let clock = Clock { position: 5_000.5, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let (reports, _) = played(&mut page, &mut store, &kit, &clock, 3);
    assert_eq!(reports.len(), 1);
    std::fs::write(&path, &good).unwrap();
    store.bake_ended();
    page.bake_ended();
    let (_, asked) = played(&mut page, &mut store, &kit, &clock, 3);
    assert_eq!(asked.len(), 1, "the paused hour is asked again once");
    assert_eq!(page.engine().damaged_units(), 0, "the fallback showed hour 4,319 of the unit, so the engine holds no damage for it");
}

#[test]
fn a_bad_score_record_in_a_short_prefix_survives_frontier_revalidation() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("short-score", branch);
    let lines = series(branch, 5, &[]);
    root.write(&scores(), &lines, branch.last(), true);
    let mut store = root.store();
    let whole = store.progress(&scores());
    assert_eq!(whole.hours_baked, whole.hours, "the unit is memoized whole");
    let early = dataset::chunks(branch)[0];
    let mut bad: Vec<(i32, Vec<u8>)> = lines.iter().filter(|(h, _)| *h <= 300).cloned().collect();
    bad[200].1.push(0xff);
    rewrite_hours(&root, &scores(), early, &bad);
    assert!(root.cache.discard_stream(&stream_key(&root.recording, &scores(), early, Level::Shift(LEVELS[1]))).unwrap(), "a sibling level is absent");
    let found = ask(&mut store, &scores(), 500, Scope { trailing: None, px: 1_024, zoom: Some((0, 500)), log: None });
    assert_eq!(damaged_chunk(&found), Some(early), "a decode error in the hours that arrived names its unit on the first request: {found:?}");
}

#[test]
fn a_subjects_seed_without_coverage_cannot_publish_exact_empty_history() {
    let branch = Span::new(0, 2 * 4_320 + 999).unwrap();
    let root = Root::new("seed-unmarked", branch);
    let good = history(branch, 5, &[]);
    root.write(&pairs(), &good, branch.last(), true);
    let early = dataset::chunks(branch)[0];
    let mut bad = good;
    let mut w = widget_core::model::Writer { bytes: Vec::new() };
    dataset::stream::Encoder::default().encode(&mut w, &dataset::stream::Record::Seed { absent: Arc::from("") });
    bad[0].1 = w.bytes;
    rewrite_hours(&root, &pairs(), early, &bad);
    let mut store = root.store();
    let found = ask(&mut store, &pairs(), 50, Scope { trailing: None, px: 0, zoom: None, log: None });
    assert_eq!(damaged_chunk(&found), Some(early), "a seed with no lit or dark declaration is damage of its unit: {found:?}");
}

#[test]
fn a_report_withholding_revokes_an_already_exact_paused_picture() {
    let branch = Span::new(480_000, 480_000 + YEAR).unwrap();
    let root = Root::new("revoke-exact", branch);
    root.write(&scores(), &series(branch, 6, &[]), branch.first() + 3_000, true);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(branch.first() + 2_000), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Picture, "the paused prefix first displays its exact score");
    assert_eq!(page.hosted(0).frame().time, Some(widget_core::TimeChip::Live { playing: false }));

    let mut flight = self::page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    flight.progress(&mut store);
    let in_flight = flight.frame(&clock).requests;
    assert_eq!(in_flight.len(), 1);
    let exact_reply = store.read(&scores(), &in_flight[0]);
    assert!(matches!(exact_reply.found, Found::Reading { quality: Quality::Exact, .. }));

    let reason = "the fold refused hour 483001 of the scores";
    report(&root, &[(scores(), dataset::Reported::Withheld(reason.to_owned()))]);

    settle_paused(&mut page, &mut store, &kit, &clock);
    let Body::Failed { failure, .. } = page.hosted(0).body() else {
        panic!("the withholding revokes the already exact paused picture: {:?}", page.hosted(0).body());
    };
    assert!(failure.detail.contains(reason), "{}", failure.detail);

    flight.progress(&mut store);
    assert!(flight.deliver(exact_reply));
    flight.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    settle_paused(&mut flight, &mut store, &kit, &clock);
    let Body::Failed { failure: flight_failure, .. } = flight.hosted(0).body() else {
        panic!("an in-flight exact reply does not survive a report change: {:?}", flight.hosted(0).body());
    };
    assert!(flight_failure.detail.contains(reason), "{}", flight_failure.detail);
}

#[test]
fn retry_recovers_a_report_whose_read_access_changed_without_a_content_change() {
    let branch = Span::new(500_000, 500_000 + YEAR).unwrap();
    let root = Root::new("transient-report", branch);
    root.write(&scores(), &series(branch, 6, &[]), branch.first() + 3_000, true);
    report(&root, &[(scores(), dataset::Reported::Whole)]);
    let manifest = dataset::Manifest { recording: root.recording.clone(), span: branch };
    let path = dataset::report_path(&root.cache, &manifest);
    let before_meta = std::fs::metadata(&path).unwrap();
    let before_stamp = (before_meta.len(), before_meta.modified().unwrap());

    #[cfg(windows)]
    let hold = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap()
    };
    #[cfg(unix)]
    let restore = {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::metadata(&path).unwrap().permissions();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        perms
    };

    assert!(std::fs::metadata(&path).is_ok(), "metadata remains readable while the report content is blocked");
    assert!(std::fs::read_to_string(&path).is_err(), "reading the report content fails while the restriction holds");

    let mut retry_store = root.store();
    let mut poll_store = root.store();
    let kit = Kit::new();
    let clock = Clock { position: f64::from(branch.first() + 2_000), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let mut retry_page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let mut poll_page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    settle_paused(&mut retry_page, &mut retry_store, &kit, &clock);
    settle_paused(&mut poll_page, &mut poll_store, &kit, &clock);
    assert!(matches!(retry_page.hosted(0).body(), Body::Failed { failure, .. } if failure.detail.contains("report cannot be read")), "{:?}", retry_page.hosted(0).body());
    assert!(matches!(poll_page.hosted(0).body(), Body::Failed { failure, .. } if failure.detail.contains("report cannot be read")), "{:?}", poll_page.hosted(0).body());

    #[cfg(windows)]
    drop(hold);
    #[cfg(unix)]
    std::fs::set_permissions(&path, restore).unwrap();

    let after_meta = std::fs::metadata(&path).unwrap();
    assert_eq!((after_meta.len(), after_meta.modified().unwrap()), before_stamp, "releasing access does not change size or modification time");

    assert!(retry_page.retry(0), "local retry clears the failed read");
    for _ in 0..3 {
        drive(&mut retry_page, &mut retry_store, &kit, &clock);
    }
    assert_eq!(retry_page.hosted(0).body(), &Body::Picture, "local retry recovers once the report can be read");

    settle_paused(&mut poll_page, &mut poll_store, &kit, &clock);
    assert_eq!(poll_page.hosted(0).body(), &Body::Picture, "a later progress poll also recovers once the report can be read");
}

#[test]
fn an_arriving_army_chain_wakes_a_paused_table_before_its_series_is_complete() {
    let branch = Span::new(520_000, 520_000 + 3_000).unwrap();
    let army = dataset::catalogue::ARMY.instance(dataset::catalogue::ARMY.defaults());
    let root = Root::new("army-chain-wakes", branch);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&*METER, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    settle_paused(&mut page, &mut store, &kit, &clock);
    assert_eq!(page.hosted(0).body(), &Body::Waiting, "with no unit files yet the table waits");
    let before = store.progress(&army);
    assert_eq!((before.hours_baked, before.days_baked), (0, 0));

    root.write_chain(&army);
    let after = store.progress(&army);
    assert_eq!((after.hours_baked, after.days_baked), (0, 0), "common bake progress stays zero while the series is absent");
    assert_ne!(after.revision, before.revision, "the arriving table chain raises the instance revision");
    assert_eq!(store.progress(&army), after, "at rest the derived revision does not move again");

    page.set_progress(&army, after);
    for _ in 0..3 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    assert_eq!(page.hosted(0).body(), &Body::Picture, "the paused table wakes and draws its arriving chain");
}

fn country_labels_state(entries: &[(&str, &str, u8)]) -> Arc<dataset::State> {
    use widget_core::model::{Cell, Column, Paint, RowKey, Table};
    use widget_core::{Art, Reason, TextValue};
    let mut table = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let reason = Reason::new("no name").unwrap();
    for &(key, name, paint) in entries {
        let tag = key.split_once('#').map_or(key, |(tag, _)| tag);
        let name = Cell::Text(TextValue::from_option(Some(name), reason.clone()));
        let tag_cell = Cell::Text(TextValue::from_option(Some(tag), reason.clone()));
        let art = Cell::Art(Art::new(format!("flag-chain/1/{tag}"), tag));
        table.push(RowKey::from(key), vec![name, Cell::Paint(Paint::Series(paint)), art, tag_cell]).unwrap();
    }
    Arc::new(dataset::State::new(table))
}

static SERIES_TABLE: View = View {
    kind: "test",
    view: "nukes-table",
    title: "Nuclear table",
    group: "Test",
    label: "Table",
    family: Family::Table,
    reads: &[Reads { dataset: &native_world::nuclear::NUCLEAR, params: &[] }, views::series::LABELS],
    options: views::series::OPTIONS,
    choose: None,
    program: Program::Table(|o, s, p, _, h| {
        const LOOK: views::table::TableLook = views::table::TableLook {
            who: "Country",
            countries: true,
            shown: &[views::table::Shown::Figure(native_world::nuclear::NUKES.key)],
            sort: Some((native_world::nuclear::NUKES.key, widget_core::Direction::Descending)),
            ranked: true,
            absent: "No nuclear reading at this hour.",
            missing: "The dataset holds no nukes column",
            empty: "No country holds a nuclear weapon at this hour.",
        };
        views::table::table(&LOOK, o, s, p, h)
    }),
};

static SERIES_METER: View = View {
    kind: "test",
    view: "nukes-meter",
    title: "Nuclear meter",
    group: "Test",
    label: "Meter",
    family: Family::Meter,
    reads: &[Reads { dataset: &native_world::nuclear::NUCLEAR, params: &[] }, views::series::LABELS],
    options: &[],
    choose: None,
    program: Program::Meter(|_, s, _, _, h| {
        let mut b = widget_meter::MeterBuilder::new(h, "Nukes", widget_core::Format::Integer);
        let col = s.table.column(native_world::nuclear::NUKES.key).ok_or("no nukes column")?;
        let name_col = s.table.column(dataset::NAME.key).ok_or("no name column")?;
        for row in s.table.rows() {
            let name = row.cells[name_col].text().cloned().unwrap_or_else(|| widget_core::TextValue::NotRecorded(dataset::rows::reason("no name")));
            let val = row.cells[col].value().cloned().unwrap_or_else(|| widget_core::Value::NotRecorded(dataset::rows::reason("no value")));
            b.meter(row.key.as_str(), widget_meter::Who::new(name), val, widget_core::Value::known(widget_core::Fixed::integer(100)));
        }
        b.build().map_err(|e| e.to_string())
    }),
};

static SERIES_BREAKDOWN: View = View {
    kind: "test",
    view: "nukes-breakdown",
    title: "Nuclear share",
    group: "Test",
    label: "Ring",
    family: Family::Breakdown,
    reads: &[Reads { dataset: &native_world::nuclear::NUCLEAR, params: &[] }, views::series::LABELS],
    options: &[],
    choose: None,
    program: Program::Breakdown(|_, s, _, _, h| {
        let col = s.table.column(native_world::nuclear::NUKES.key).ok_or("no nukes column")?;
        let name_col = s.table.column(dataset::NAME.key).ok_or("no name column")?;
        let mut b = widget_breakdown::BreakdownBuilder::ring(h, "Nukes", widget_core::Format::Integer);
        let mut sum = widget_core::Fixed::ZERO;
        for (i, row) in s.table.rows().iter().enumerate() {
            let name = row.cells[name_col].text().cloned().unwrap_or_else(|| widget_core::TextValue::NotRecorded(dataset::rows::reason("no name")));
            let val = row.cells[col].value().cloned().unwrap_or_else(|| widget_core::Value::NotRecorded(dataset::rows::reason("no value")));
            if let Some(n) = val.measured() {
                sum = sum.checked_add(n).unwrap_or(sum);
            }
            b.part(row.key.as_str(), widget_breakdown::Who::new(name, widget_core::model::Paint::Series(u8::try_from(i % 20).unwrap_or(0))), val);
        }
        b.whole(widget_core::Value::known(sum));
        b.build().map_err(|e| e.to_string())
    }),
};

fn write_nukes_hours(branch: Span, dark: &[(i32, i32)]) -> Vec<(i32, Vec<u8>)> {
    let mut out = SeriesOut::new(native_world::nuclear::ABSENT);
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();
    let mut hours = Vec::new();
    for hour in branch.first()..=branch.last() {
        out.begin(hour);
        if dark.iter().any(|(a, z)| (*a..=*z).contains(&hour)) {
            out.dark(Dark::Gap(Arc::from(GAP)));
        } else {
            out.lit();
            out.set(3, Reading::Value(if hour < 301 { 10 } else { 15 }));
            out.set(5, Reading::Missing(Arc::from("Nuclear inventory not recorded for Brell")));
            out.set(9, Reading::Value(25));
        }
        let mut bytes = Vec::new();
        if starts.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    hours
}

#[test]
fn a_per_hour_program_reads_a_series_through_a_stepping_window_with_labels_and_darkness() {
    let branch = Span::new(0, 719).unwrap();
    let root = Root::new("series-at-playhead", branch);
    let nukes_view = ::catalogue::view("nuclear-arsenal", "race").expect("nuclear-arsenal/race is listed");
    let nukes_inst = native_world::nuclear::NUCLEAR.instance(native_world::nuclear::NUCLEAR.defaults());
    let countries_inst = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    let hours = write_nukes_hours(branch, &[(350, 360)]);
    let labels = country_labels_state(&[("KAA#3", "Kandor", 1), ("KBB#5", "Brell", 2)]);

    let mut store = root.store();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let mut p = page(&[(nukes_view, rect), (&SERIES_TABLE, rect), (&SERIES_METER, rect), (&SERIES_BREAKDOWN, rect)], branch);
    let mut clock = Clock { position: 300.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };

    settle_paused(&mut p, &mut store, &kit, &clock);
    assert_eq!(p.hosted(0).body(), &Body::Waiting, "while the series bake has not written its hour file yet, the view waits");
    let rev_before = store.progress(&nukes_inst).revision;

    root.write(&nukes_inst, &hours, branch.last(), false);
    root.write_chain_state(&countries_inst, labels);
    let after = store.progress(&nukes_inst);
    assert_ne!(after.revision, rev_before, "the arriving hour file raises the revision even before levels finish");

    settle_paused(&mut p, &mut store, &kit, &clock);
    for i in 0..4 {
        assert_eq!(p.hosted(i).body(), &Body::Picture, "per-hour view {i} draws from the series once baked");
    }
    let bars = p.panel(0).model().unwrap();
    let val_col = bars.rows.column(widget_bars::col::VALUE).unwrap();
    let name_col = bars.rows.column(widget_bars::col::NAME).unwrap();
    let kaa = bars.rows.position(&widget_core::model::RowKey::from("KAA#3")).expect("Kandor keyed by TAG#slot");
    let kbb = bars.rows.position(&widget_core::model::RowKey::from("KBB#5")).expect("Brell keyed by TAG#slot");
    assert!(bars.rows.position(&widget_core::model::RowKey::from("#9")).is_none(), "a slot no country holds at the hour is not a row");
    assert_eq!(bars.rows.cell(kaa, name_col).text().and_then(widget_core::TextValue::text).map(|t| t.as_str()), Some("Kandor"));
    assert_eq!(bars.rows.cell(kaa, val_col).value(), Some(&widget_core::Value::known(widget_core::Fixed::integer(10))));
    assert!(matches!(bars.rows.cell(kbb, val_col).value(), Some(widget_core::Value::NotRecorded(why)) if why.as_str().contains("Brell")));

    let seeks_at_300 = store.series_seeks();
    let entries_at_300 = store.cost().hour_entries;
    let rows_at_300 = store.series_rows_built();
    clock.position = 301.0;
    settle_paused(&mut p, &mut store, &kit, &clock);
    assert_eq!(store.series_seeks(), seeks_at_300, "stepping 300 -> 301 does not seek");
    assert_eq!(store.cost().hour_entries - entries_at_300, 1, "stepping 300 -> 301 decodes exactly 1 hour");
    assert_eq!(store.series_rows_built() - rows_at_300, 3, "hour 301 changed slot 3, rebuilding 3 rows");
    let bars301 = p.panel(0).model().unwrap();
    let kaa301 = bars301.rows.position(&widget_core::model::RowKey::from("KAA#3")).unwrap();
    assert_eq!(bars301.rows.cell(kaa301, val_col).value(), Some(&widget_core::Value::known(widget_core::Fixed::integer(15))));

    let rows_at_301 = store.series_rows_built();
    clock.position = 302.0;
    settle_paused(&mut p, &mut store, &kit, &clock);
    assert_eq!(store.series_seeks(), seeks_at_300, "stepping 301 -> 302 does not seek");
    assert_eq!(store.series_rows_built(), rows_at_301, "unchanged hour 302 reuses the cached State and builds 0 rows");

    clock.position = 355.0;
    settle_paused(&mut p, &mut store, &kit, &clock);
    assert!(matches!(p.hosted(0).body(), Body::NotRecorded { reason: Some(why), .. } if why == GAP), "a dark hour is NotRecorded with its darkness reason: {:?}", p.hosted(0).body());

    clock.position = 511.0;
    settle_paused(&mut p, &mut store, &kit, &clock);
    let seeks_at_511 = store.series_seeks();
    let entries_at_511 = store.cost().hour_entries;
    clock.position = 512.0;
    settle_paused(&mut p, &mut store, &kit, &clock);
    assert_eq!(store.series_seeks(), seeks_at_511, "stepping across the 256-hour seed 511 -> 512 does not seek");
    assert_eq!(store.cost().hour_entries - entries_at_511, 1, "crossing the seed decodes 1 hour");

    clock.position = 300.0;
    settle_paused(&mut p, &mut store, &kit, &clock);
    assert_eq!(store.series_seeks(), seeks_at_511 + 1, "jumping backward seeks once from the segment seed");

    let reason = "the fold withheld nuclear arsenal";
    report(&root, &[(nukes_inst.clone(), dataset::Reported::Withheld(reason.to_owned()))]);
    settle_paused(&mut p, &mut store, &kit, &clock);
    assert!(matches!(p.hosted(0).body(), Body::Failed { failure, .. } if failure.detail.contains(reason)), "withholding revokes the per-hour series picture");

    report(&root, &[(nukes_inst.clone(), dataset::Reported::Whole)]);
    let manifest = dataset::Manifest { recording: root.recording.clone(), span: branch };
    let path = dataset::report_path(&root.cache, &manifest);
    #[cfg(windows)]
    let hold = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap()
    };
    #[cfg(unix)]
    let restore = {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::metadata(&path).unwrap().permissions();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
        perms
    };
    let mut retry_store = root.store();
    let mut retry_page = page(&[(nukes_view, rect)], branch);
    settle_paused(&mut retry_page, &mut retry_store, &kit, &clock);
    assert!(matches!(retry_page.hosted(0).body(), Body::Failed { failure, .. } if failure.detail.contains("report cannot be read")), "{:?}", retry_page.hosted(0).body());
    #[cfg(windows)]
    drop(hold);
    #[cfg(unix)]
    std::fs::set_permissions(&path, restore).unwrap();
    assert!(retry_page.retry(0));
    for _ in 0..3 {
        drive(&mut retry_page, &mut retry_store, &kit, &clock);
    }
    assert_eq!(retry_page.hosted(0).body(), &Body::Picture, "retry re-reads the report and recovers");

    let corrupt_root = Root::new("series-at-corrupt", branch);
    let mut bad_hours = hours.clone();
    bad_hours[300].1 = vec![0xFF, 0xFF, 0xFF];
    corrupt_root.write(&nukes_inst, &bad_hours, branch.last(), false);
    corrupt_root.write_chain_state(&countries_inst, country_labels_state(&[("KAA#3", "Kandor", 1)]));
    let mut bad_store = corrupt_root.store();
    let mut bad_page = page(&[(nukes_view, rect)], branch);
    let frame = bad_page.frame(&clock);
    for req in frame.requests {
        let del = bad_store.read(bad_page.engine().instance(req.source), &req);
        bad_page.deliver(del);
    }
    let damage = bad_page.frame(&clock).damaged;
    assert_eq!(damage.len(), 1, "corrupt hour stream reports damage");
    corrupt_root.discard(&nukes_inst);
    corrupt_root.write(&nukes_inst, &hours, branch.last(), false);
    bad_store.repaired(&damage[0]);
    bad_page.repaired(&damage[0]);
    settle_paused(&mut bad_page, &mut bad_store, &kit, &clock);
    assert_eq!(bad_page.hosted(0).body(), &Body::Picture, "repaired series stream recovers");

    let bound_root = Root::new("series-steppers-bound", branch);
    let small = series(branch, 2, &[]);
    static MANY_SERIES: Descriptor = Descriptor {
        name: "test.many-series",
        version: 1,
        title: "Many series",
        shape: Shape::Series,
        key: "slot",
        columns: &[],
        cadence: Cadence::Hourly,
        content: false,
        params: &[dataset::ParamSpec { name: "id", meaning: "synthetic", choices: &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16", "17", "18", "19"], default: "0" }],
        missing: "none",
    };
    let mut bound_store = bound_root.store();
    for i in 0..20 {
        let params = MANY_SERIES.params([("id", &i.to_string() as &str)]).unwrap();
        let inst = MANY_SERIES.instance(params);
        bound_root.write(&inst, &small, branch.last(), false);
        let del = bound_store.read(&inst, &Request { source: i, hour: 10, generation: 0, serial: 0, window: None });
        assert!(matches!(del.found, Found::Reading { shows: 10, quality: Quality::Exact, .. }));
    }
    assert_eq!(bound_store.series_steppers(), 1, "unheld steppers are reclaimed as soon as their deliveries drop");
}

#[test]
fn a_per_hour_series_read_counts_bytes_decoded_and_rows_built_at_1500_keys() {
    const KEYS: u64 = 1_500;
    let branch = Span::new(0, 719).unwrap();
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();

    let build = |period: u64| -> Vec<(i32, Vec<u8>)> {
        let mut out = SeriesOut::new(ABSENT);
        let mut hours = Vec::with_capacity(720);
        for hour in branch.first()..=branch.last() {
            out.begin(hour);
            out.lit();
            let h = u64::try_from(hour).unwrap();
            for key in 0..KEYS {
                let value = if period == 1 {
                    i64::try_from(key * 10 + h).unwrap()
                } else {
                    let step = (h + (period - key % period)) / period;
                    i64::try_from(key * 10 + step).unwrap()
                };
                out.set(key, Reading::Value(value));
            }
            let mut bytes = Vec::new();
            if starts.contains(&hour) {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            hours.push((hour, bytes));
        }
        hours
    };

    let inst = scores();
    let read_hour = |store: &mut Store, hour: i32| {
        let found = store.read(&inst, &Request { source: 0, hour, generation: 0, serial: 0, window: None }).found;
        let Found::Reading { shows, quality: Quality::Exact, content: Content::Table(state) } = found else {
            panic!("hour {hour}: expected exact table state, got {found:?}");
        };
        assert_eq!((shows, state.table.len()), (hour, usize::try_from(KEYS).unwrap()));
    };

    for (label, period, max_bytes_per_hour) in [
        ("every hour", 1u64, 16_000u64),
        ("once a day", 24, 1_000),
        ("once a week", 168, 250),
    ] {
        let root = Root::new(&format!("count-1500-{period}"), branch);
        let hours = build(period);
        let stored_bytes: usize = hours.iter().map(|(_, b)| b.len()).sum();
        root.write(&inst, &hours, branch.last(), false);
        let mut store = root.store();

        read_hour(&mut store, 256);
        let before_cost = store.cost();
        let before_rows = store.series_rows_built();
        let before_seeks = store.series_seeks();
        for hour in 257..=511 {
            read_hour(&mut store, hour);
        }
        let step_hours = 255u64;
        let step_entries = store.cost().hour_entries - before_cost.hour_entries;
        let step_bytes = store.cost().hour_bytes - before_cost.hour_bytes;
        let step_rows = store.series_rows_built() - before_rows;
        let step_seeks = store.series_seeks() - before_seeks;
        assert_eq!(step_seeks, 0, "{label}: ordinary playback never seeks");
        assert_eq!(step_entries, step_hours, "{label}: 1 hour entry decoded per hour");
        let bytes_per_hour = step_bytes / step_hours;
        let rows_per_hour = step_rows / step_hours;
        assert!(bytes_per_hour <= max_bytes_per_hour, "{label}: {bytes_per_hour} B/h exceeds variant B bound {max_bytes_per_hour}");
        assert_eq!(rows_per_hour, KEYS, "{label}: 1,500 rows built per changing hour");

        let before_seed_cost = store.cost();
        let before_seed_seeks = store.series_seeks();
        read_hour(&mut store, 512);
        let seed_step_bytes = store.cost().hour_bytes - before_seed_cost.hour_bytes;
        assert_eq!(store.series_seeks(), before_seed_seeks, "{label}: crossing 511->512 steps without seeking");
        assert_eq!(store.cost().hour_entries - before_seed_cost.hour_entries, 1);

        let before_seek_mid = store.cost();
        let before_seek_mid_rows = store.series_rows_built();
        read_hour(&mut store, 384);
        let seek_mid_entries = store.cost().hour_entries - before_seek_mid.hour_entries;
        let seek_mid_bytes = store.cost().hour_bytes - before_seek_mid.hour_bytes;
        let seek_mid_rows = store.series_rows_built() - before_seek_mid_rows;
        assert_eq!(seek_mid_entries, 129, "{label}: seek to 384 reads segment 256..=384");
        assert_eq!(seek_mid_rows, KEYS, "{label}: seek builds State once at target hour");

        let before_seek_end = store.cost();
        let before_seek_end_rows = store.series_rows_built();
        read_hour(&mut store, 255);
        let seek_end_entries = store.cost().hour_entries - before_seek_end.hour_entries;
        let seek_end_bytes = store.cost().hour_bytes - before_seek_end.hour_bytes;
        let seek_end_rows = store.series_rows_built() - before_seek_end_rows;
        assert_eq!(seek_end_entries, 256, "{label}: worst-case seek to 255 reads segment 0..=255");
        assert_eq!(seek_end_rows, KEYS, "{label}: worst-case seek builds State once");

        eprintln!(
            "1500-key series [{label}]: stored={stored_bytes} B | step={bytes_per_hour} B/h ({step_bytes} B / {step_hours} h), rows={rows_per_hour}/h, seed_cross={seed_step_bytes} B | seek_mid(129h)={seek_mid_bytes} B ({seek_mid_rows} rows) | seek_worst(256h)={seek_end_bytes} B ({seek_end_rows} rows)"
        );
    }
}

#[test]
fn series_stepper_survives_segment_crossings_at_any_stride_and_tracks_live_sources() {
    let branch = Span::new(0, 1_500).unwrap();
    let root = Root::new("series-stride-and-live", branch);
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();

    let mut out = SeriesOut::new(ABSENT);
    let mut hours = Vec::with_capacity(1_501);
    for hour in branch.first()..=branch.last() {
        out.begin(hour);
        if (750..=760).contains(&hour) {
            out.dark(Dark::Gap(Arc::from(GAP)));
        } else {
            out.lit();
            let v0 = if hour < 520 { 10 } else { 20 };
            out.set(0, Reading::Value(v0));
            if hour < 515 {
                out.set(1, Reading::Value(30));
            } else {
                out.gone(1);
            }
            out.set(2, Reading::Value(40));
        }
        let mut bytes = Vec::new();
        if starts.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }

    let inst = scores();
    root.write(&inst, &hours, branch.last(), false);
    let mut store = root.store();
    let read_at = |store: &mut Store, hour: i32| -> Arc<dataset::State> {
        let Found::Reading { shows, quality: Quality::Exact, content: Content::Table(state) } =
            store.read(&inst, &Request { source: 0, hour, generation: 0, serial: 0, window: None }).found
        else {
            panic!("expected exact reading at {hour}");
        };
        assert_eq!(shows, hour);
        state
    };

    let s240 = read_at(&mut store, 240);
    assert_eq!(s240.table.len(), 3);
    let seeks = store.series_seeks();
    let rows = store.series_rows_built();

    let s264 = read_at(&mut store, 264);
    assert_eq!(store.series_seeks(), seeks, "stride-24 segment crossing 240 -> 264 does not seek");
    assert_eq!(store.series_rows_built(), rows, "quiet crossing 240 -> 264 reuses cached State with 0 rows built");
    assert!(Arc::ptr_eq(&s240, &s264));

    let s600 = read_at(&mut store, 600);
    assert_eq!(store.series_seeks(), seeks, "multi-segment forward stride 264 -> 600 does not seek");
    assert_eq!(s600.table.len(), 2, "key 1 disappeared across the crossing");
    let vcol = s600.table.column(views::series::VALUE).unwrap();
    let r0 = s600.table.position(&widget_core::model::RowKey::from("#0")).unwrap();
    assert_eq!(s600.table.cell(r0, vcol).value(), Some(&widget_core::Value::known(widget_core::Fixed::integer(20))));

    let s755 = read_at(&mut store, 755);
    assert_eq!(store.series_seeks(), seeks, "crossing into a dark hour in the next chunk does not seek");
    assert_eq!(s755.missing.as_deref(), Some(GAP));

    let s800 = read_at(&mut store, 800);
    assert_eq!(store.series_seeks(), seeks, "recovering from darkness across a segment does not seek");
    assert!(s800.missing.is_none());
    assert_eq!(s800.table.len(), 2);

    let s1300 = read_at(&mut store, 1_300);
    assert_eq!(store.series_seeks(), seeks, "quiet multi-segment crossing 800 -> 1300 does not seek");
    assert!(Arc::ptr_eq(&s800, &s1300), "unchanged state across 800 -> 1300 reuses State");

    let live_branch = Span::new(0, 600).unwrap();
    let live_root = Root::new("series-steppers-live", live_branch);
    let small = series(live_branch, 2, &[]);
    static MANY_LIVE: Descriptor = Descriptor {
        name: "test.many-live-series",
        version: 1,
        title: "Many live series",
        shape: Shape::Series,
        key: "slot",
        columns: &[],
        cadence: Cadence::Hourly,
        content: false,
        params: &[dataset::ParamSpec {
            name: "id",
            meaning: "synthetic",
            choices: &[
                "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11",
                "12", "13", "14", "15", "16", "17", "18", "19", "20", "21", "22", "23",
            ],
            default: "0",
        }],
        missing: "none",
    };
    let mut live_store = live_root.store();
    let mut insts = Vec::new();
    let mut held = Vec::new();
    for i in 0..24 {
        let params = MANY_LIVE.params([("id", &i.to_string() as &str)]).unwrap();
        let inst = MANY_LIVE.instance(params);
        live_root.write(&inst, &small, live_branch.last(), false);
        let del = live_store.read(&inst, &Request { source: i, hour: 240, generation: 0, serial: 0, window: None });
        assert!(matches!(del.found, Found::Reading { shows: 240, quality: Quality::Exact, .. }));
        insts.push(inst);
        held.push(del);
    }
    assert_eq!(live_store.series_steppers(), 24, "all 24 live sources keep their steppers without a 16-entry cap");

    let seeks_before = live_store.series_seeks();
    for (i, inst) in insts.iter().enumerate() {
        held[i] = live_store.read(inst, &Request { source: i, hour: 264, generation: 0, serial: 1, window: None });
    }
    assert_eq!(live_store.series_seeks(), seeks_before, "stepping all 24 live sources across 256 requires 0 seeks");

    held.truncate(14);
    held[0] = live_store.read(&insts[0], &Request { source: 0, hour: 288, generation: 0, serial: 2, window: None });
    assert_eq!(live_store.series_steppers(), 14, "dropped sources have their steppers reclaimed");

    let dark_branch = Span::new(0, 1_300).unwrap();
    let dark_root = Root::new("series-steppers-dark-recovery", dark_branch);
    let dark_hours = series(dark_branch, 2, &[(1_200, 1_205)]);
    let mut dark_store = dark_root.store();
    let mut dark_insts = Vec::new();
    let mut dark_held = Vec::new();
    for i in 0..4 {
        let params = MANY_LIVE.params([("id", &i.to_string() as &str)]).unwrap();
        let inst = MANY_LIVE.instance(params);
        dark_root.write(&inst, &dark_hours, dark_branch.last(), false);
        dark_held.push(dark_store.read(&inst, &Request { source: i, hour: 1_176, generation: 0, serial: 0, window: None }));
        dark_insts.push(inst);
    }
    let seeks_before_gap = dark_store.series_seeks();
    for (i, inst) in dark_insts.iter().enumerate() {
        dark_held[i] = dark_store.read(inst, &Request { source: i, hour: 1_200, generation: 0, serial: 1, window: None });
    }
    dark_held.clear();
    for (i, inst) in dark_insts.iter().enumerate() {
        dark_held.push(dark_store.read(inst, &Request { source: i, hour: 1_224, generation: 0, serial: 2, window: None }));
    }
    assert_eq!(dark_store.series_seeks(), seeks_before_gap, "recovering multiple sources after a dark hour does not evict siblings or seek");
}

#[test]
fn level_shift_spreads_reopens_and_skips_same_level_shifts() {
    let branch = Span::new(0, 2_400).unwrap();
    let root = Root::new("level-shift-spread", branch);
    let starts: Vec<i32> = dataset::chunks(branch).iter().map(|c| c.first()).collect();
    let mut out = SeriesOut::new(ABSENT);
    let mut hours = Vec::with_capacity(2_401);
    for hour in branch.first()..=branch.last() {
        out.begin(hour);
        if (1_200..=1_231).contains(&hour) {
            out.dark(Dark::Gap(Arc::from(GAP)));
        } else {
            out.lit();
            let quiet = hour > 0 && (hour / 24) % 4 == 1 && hour != 1_232;
            if hour == 0 || hour == 1_232 || (!quiet && hour % 24 == 0) {
                let step = i64::from(hour / 24);
                for slot in 0..4u64 {
                    out.set(slot, Reading::Value(100 + i64::try_from(slot).unwrap() * 10 + step));
                }
            }
        }
        let mut bytes = Vec::new();
        if starts.contains(&hour) {
            out.take(&mut Vec::new());
            out.seed(&mut bytes);
        } else {
            out.take(&mut bytes);
        }
        hours.push((hour, bytes));
    }
    static SPREAD_SERIES: Descriptor = Descriptor {
        name: "test.spread-series",
        version: 1,
        title: "Spread series",
        shape: Shape::Series,
        key: "slot",
        columns: &[],
        cadence: Cadence::Hourly,
        content: false,
        params: &[dataset::ParamSpec { name: "id", meaning: "synthetic", choices: &["0", "1", "2", "3"], default: "0" }],
        missing: "none",
    };
    static SPREAD_SET: StreamDataset = StreamDataset { descriptor: &SPREAD_SERIES, inputs: &[], kind: Kind::Series, seed: Seed::HourBefore, open: |_, _| panic!("test") };
    let insts: Vec<Instance> = (0..4).map(|i| SPREAD_SERIES.instance(SPREAD_SERIES.params([("id", &i.to_string() as &str)]).unwrap())).collect();
    for inst in &insts {
        root.write(inst, &hours, branch.last(), true);
    }
    let hist = pairs();
    root.write(&hist, &history(branch, 4, &[(1_200, 1_205)]), branch.last(), true);
    let reg = |name: &str| if name == "test.spread-series" { Some(Registration::Stream(&SPREAD_SET)) } else { registered(name) };
    let mut store = Store::new(root.cache.clone(), root.recording.clone(), branch, reg);
    let scope = Scope { trailing: None, px: 512, zoom: None, log: None };
    let mut held_series: Vec<Arc<views::Window>> = insts.iter().map(|inst| Arc::clone(&window(&ask(&mut store, inst, 240, scope.clone())).0.window)).collect();
    let held_hist = Arc::clone(&window(&ask(&mut store, &hist, 240, scope.clone())).0.window);

    for step_hour in [504, 528, 1_008, 1_032, 2_040] {
        let before_lvl = store.read_meters().chart_level_bytes;
        for (i, inst) in insts.iter().enumerate() {
            let next = Arc::clone(&window(&ask(&mut store, inst, step_hour, scope.clone())).0.window);
            assert!(Arc::ptr_eq(&held_series[i], &next), "same-level shift at {step_hour} keeps window {i} without reopening");
        }
        let next_hist = Arc::clone(&window(&ask(&mut store, &hist, step_hour, scope.clone())).0.window);
        assert!(Arc::ptr_eq(&held_hist, &next_hist), "history window never reopens on shift change at {step_hour}");
        assert_eq!(store.read_meters().chart_level_bytes, before_lvl, "no level bytes read at {step_hour}");
    }

    let before_2064 = store.read_meters();
    let mut reopened_2064 = 0usize;
    for (i, inst) in insts.iter().enumerate() {
        let next = Arc::clone(&window(&ask(&mut store, inst, 2_064, scope.clone())).0.window);
        if !Arc::ptr_eq(&held_series[i], &next) {
            reopened_2064 += 1;
            held_series[i] = next;
        }
    }
    assert_eq!(reopened_2064, 1, "at most 1 chart reopens on the level-shift horizon frame 2064");
    let lvl_one = store.read_meters().chart_level_bytes - before_2064.chart_level_bytes;
    assert!(lvl_one > 0, "the single reopened chart reads the coarser 16h level");

    let mut fresh = Store::new(root.cache.clone(), root.recording.clone(), branch, reg);
    let fresh_slice = window(&ask(&mut fresh, &insts[1], 2_064, scope.clone())).0.clone();
    let reused_slice = views::Slice { window: Arc::clone(&held_series[1]), through: 2_064 };
    let fresh_model = chart(&Options::defaults(&[]), &fresh_slice, &views::Beside::NONE, 2_064).unwrap();
    let reused_model = chart(&Options::defaults(&[]), &reused_slice, &views::Beside::NONE, 2_064).unwrap();
    assert_eq!(reused_model.gap_spans(), fresh_model.gap_spans());
    assert_eq!(reused_model.keys().len(), fresh_model.keys().len());
    for key in fresh_model.keys() {
        assert_eq!(reused_model.answer(key, 2_064), fresh_model.answer(key, 2_064));
    }

    let before_quiet = store.read_meters().chart_level_bytes;
    for (i, inst) in insts.iter().enumerate() {
        let next = Arc::clone(&window(&ask(&mut store, inst, 2_088, scope.clone())).0.window);
        if !Arc::ptr_eq(&held_series[i], &next) {
            held_series[i] = next;
        }
    }
    let after_2088 = store.read_meters().chart_level_bytes;
    assert!(after_2088 > before_quiet, "second chart upgrades on next non-quiet frame 2088");
    for (i, inst) in insts.iter().enumerate() {
        let next = Arc::clone(&window(&ask(&mut store, inst, 2_112, scope.clone())).0.window);
        if !Arc::ptr_eq(&held_series[i], &next) {
            held_series[i] = next;
        }
    }
    let before_2136 = store.read_meters().chart_level_bytes;
    for (i, inst) in insts.iter().enumerate() {
        let next = Arc::clone(&window(&ask(&mut store, inst, 2_136, scope.clone())).0.window);
        assert!(Arc::ptr_eq(&held_series[i], &next), "quiet frame 2136 does not trigger a level-shift reopen");
    }
    assert_eq!(store.read_meters().chart_level_bytes, before_2136, "quiet frame 2136 reads 0 level bytes");
    let next_hist = Arc::clone(&window(&ask(&mut store, &hist, 2_136, scope)).0.window);
    assert!(Arc::ptr_eq(&held_hist, &next_hist));
}

#[test]
fn same_hour_seek_reuses_series_and_history_windows() {
    let branch = Span::new(0, 2_400).unwrap();
    let root = Root::new("same-hour-seek", branch);
    root.write(&scores(), &series(branch, 4, &[]), branch.last(), true);
    root.write(&pairs(), &history(branch, 4, &[]), branch.last(), true);
    let mut store = root.store();
    let scope = Scope { trailing: None, px: 512, zoom: None, log: None };

    let read = |store: &mut Store, inst: &Instance, hour: i32, generation: u64| {
        let found = store.read(inst, &Request { source: 0, hour, generation, serial: 0, window: Some(scope.clone()) }).found;
        Arc::clone(&window(&found).0.window)
    };
    let s1 = read(&mut store, &scores(), 1_800, 1);
    let h1 = read(&mut store, &pairs(), 1_800, 1);
    let before = store.read_meters();

    let s2 = read(&mut store, &scores(), 1_800, 2);
    let h2 = read(&mut store, &pairs(), 1_800, 2);
    let delta = store.read_meters().delta(before);
    assert!(Arc::ptr_eq(&s1, &s2), "same-hour seek reuses series window");
    assert!(Arc::ptr_eq(&h1, &h2), "same-hour seek reuses history window");
    assert_eq!(delta.decoded_entries(), 0, "same-hour seek decodes 0 entries: {delta:?}");
    assert_eq!(delta.payload_bytes(), 0, "same-hour seek reads 0 payload bytes: {delta:?}");

    let s3 = read(&mut store, &scores(), 1_824, 2);
    let h3 = read(&mut store, &pairs(), 1_824, 2);
    assert!(Arc::ptr_eq(&s2, &s3), "playing forward after same-hour seek extends reused series window");
    assert!(Arc::ptr_eq(&h2, &h3), "playing forward after same-hour seek extends reused history window");

    let s_back = read(&mut store, &scores(), 600, 3);
    assert!(!Arc::ptr_eq(&s3, &s_back), "seeking behind window.read opens a fresh window");
}

#[test]
fn a_hovered_summary_reads_its_one_hour_and_the_tooltip_gives_each_line_its_exact_value() {
    let branch = Span::new(60_000, 60_000 + 2 * YEAR).unwrap();
    let root = Root::new("hover-exact", branch);
    root.write(&scores(), &series(branch, 3, &[]), branch.last(), true);
    let mut store = root.store();
    let kit = Kit::new();
    let mut page = page(&[(&CHART, Rect::new(0.0, 0.0, 640.0, 300.0))], branch);
    let clock = Clock { position: f64::from(branch.last()), speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    for _ in 0..3 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    assert_eq!(page.hosted(0).body(), &Body::Picture);
    let figures = |page: &Page| -> (Vec<Option<i64>>, Option<String>) {
        let tip = page.hosted(0).tooltip().expect("a hovered chart has a tooltip");
        let mut values: Vec<Option<i64>> = tip.rows.iter().map(|r| match &r.value { widget_core::TipValue::Figure(f) => f.replace(',', "").parse().ok(), _ => None }).collect();
        values.sort_unstable();
        (values, tip.note)
    };
    let hover = |page: &mut Page, x: f32| {
        page.input(0, &kit.cx(), crate::page::Input::Move(scene_marks::Point::new(x, 200.0)));
        page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
        page.panel_of::<TimeChart>(0).unwrap().state().hover.expect("the pointer is over the plot")
    };
    let at = hover(&mut page, 300.0);
    let (ranges, note) = figures(&page);
    assert!(ranges.iter().any(Option::is_none) && note.as_deref() == Some(widget_time_chart::RANGES), "before the hour arrives the columns' ranges show, marked as ranges: {ranges:?} {note:?}");
    assert_eq!(page.sources().count(), 2, "one small read for the hovered hour");
    for _ in 0..3 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    let mut expected: Vec<Option<i64>> = (0..3).map(|key| Some(score(key, at))).collect();
    if at.rem_euclid(500) < 40 {
        expected[2] = None;
    }
    expected.sort_unstable();
    assert_eq!(figures(&page), (expected, None), "every line's exact value at hour {at}");
    assert_eq!(page.sources().count(), 1, "the hour's read is let go once it has been given");

    let next = hover(&mut page, 420.0);
    assert_ne!(next, at);
    let replaced = hover(&mut page, 460.0);
    assert_ne!(replaced, next);
    assert_eq!(page.sources().count(), 2, "moving on replaces the read, never piles them up");
    for _ in 0..3 {
        drive(&mut page, &mut store, &kit, &clock);
    }
    assert_eq!(figures(&page).1, None, "the new hour's values arrive");
}

mod fixture;
mod runner;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;

use dashboard_engine::{Clock, Delivery, Found, Page, Placement, Progress, Read, Request, SourceId, Store};
use dataset::Instance;
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use serde::Deserialize;
use serde_json::{Value, json};
use widget_core::{Body, Ctx};

use crate::runner::{
    ActionDecl, DragDecl, FixtureDecl, GENERATOR, GENERATOR_VERSION, ManyWidgetsCase, ManyWidgetsDragCase, ManyWidgetsVariant, PerViewHoverCase,
    PerViewPlayCase, PerViewScrollSortCase, PerViewScrubCase, PerViewSeekCase, PlayDecl, PlayVariant, SCHEMA, ScrubDecl, ScrollSortDecl, SeekDecl,
    WarmDecl, run_many_widgets, run_many_widgets_drag, run_per_view_hover, run_per_view_play, run_per_view_scroll_sort, run_per_view_scrub, run_per_view_seek,
};

const INPUT: &str = "BATTLEPLAN_PERF_INPUT";
const OUTPUT: &str = "BATTLEPLAN_PERF_OUTPUT";
const SHARED_GENERATOR: &str = "bake::testing::countries_campaign";
const SHARED_GENERATOR_VERSION: u32 = 1;
const SHARED_READ: &str = "engine-shared-read";
const METRIC: &str = "scene_patch";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    schema: u32,
    scenario: String,
    fixture_hash: String,
    run: String,
    revision: String,
    profile: String,
    fixture: Fixture,
    #[serde(rename = "placement")]
    placements: Vec<Placed>,
    warm: Warm,
    play: Play,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Fixture {
    generator: String,
    version: u32,
    countries: u32,
    hours: u32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placed {
    key: u64,
    view: String,
    width: f32,
    height: f32,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Warm {
    hour: i32,
    generation: u64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Play {
    frames: u32,
    speed: f64,
    frame_rate: f64,
    offset: f64,
}

fn ordinary() -> Case {
    let placed = |key, view: &str| Placed { key, view: view.to_owned(), width: 480.0, height: 300.0 };
    Case {
        schema: SCHEMA,
        scenario: SHARED_READ.to_owned(),
        fixture_hash: "ordinary".to_owned(),
        run: "ordinary".to_owned(),
        revision: "ordinary".to_owned(),
        profile: "ordinary".to_owned(),
        fixture: Fixture { generator: SHARED_GENERATOR.to_owned(), version: SHARED_GENERATOR_VERSION, countries: 20, hours: 720 },
        placements: vec![placed(0, "army-size/race"), placed(1, "army-size/mix")],
        warm: Warm { hour: 240, generation: 0 },
        play: Play { frames: 2, speed: 1_440.0, frame_rate: 60.0, offset: 0.5 },
    }
}

struct Seen {
    source: SourceId,
    serial: u64,
    hour: i32,
    found: String,
}

struct Counted<'a> {
    store: &'a mut Store,
    seen: Vec<Seen>,
}

fn found(found: &Found) -> String {
    match found {
        Found::Reading { quality, .. } => format!("{quality:?}").to_lowercase(),
        Found::Nothing => "nothing".to_owned(),
        Found::Outside => "outside".to_owned(),
        Found::Gap(_) => "gap".to_owned(),
        Found::Failed(_) => "failed".to_owned(),
        Found::NotOverTime(_) => "not over time".to_owned(),
        Found::NotShown(_) => "not shown".to_owned(),
        Found::Damaged { .. } => "damaged".to_owned(),
    }
}

impl Read for Counted<'_> {
    fn read(&mut self, instance: &Instance, request: &Request) -> Delivery {
        let delivery = self.store.read(instance, request);
        self.seen.push(Seen { source: request.source, serial: request.serial, hour: request.hour, found: found(&delivery.found) });
        delivery
    }

    fn progress(&mut self, instance: &Instance) -> Progress {
        self.store.progress(instance)
    }
}

struct Frame<'a> {
    phase: &'a str,
    ordinal: u32,
    clock: Clock,
    dt: f32,
}

struct Bench<'a> {
    case: &'a Case,
    page: Page,
    store: Store,
    views: Vec<String>,
    read: BTreeMap<SourceId, BTreeSet<i32>>,
    work: Vec<dashboard_engine::Work>,
}

fn view(id: &str) -> &'static views::View {
    let (kind, name) = id.split_once('/').unwrap_or_else(|| panic!("the view {id:?} is not written as kind/view"));
    catalogue::view(kind, name).unwrap_or_else(|| panic!("no view {id} is declared"))
}

impl Bench<'_> {
    fn primary(&self) -> BTreeSet<SourceId> {
        (0..self.page.len()).map(|i| self.page.hosted(i).source()).collect()
    }

    fn step(&mut self, cx: &Ctx<'_>, frame: &Frame<'_>) -> Value {
        let mut counted = Counted { store: &mut self.store, seen: Vec::new() };
        let (requests, delivered) = self.page.read(&mut counted, &frame.clock);
        let seen = counted.seen;
        let mut bytes = vec![0usize; self.page.len()];
        let stats = self.page.update(cx, &frame.clock, frame.dt, Fades::NONE, |i, patch| bytes[i] += patch.bytes());
        let at = format!("{} {} frame {}", self.case.scenario, frame.phase, frame.ordinal);
        let hour = frame.clock.position.floor() as i32;
        assert_eq!(delivered, requests, "{at}: {requests} reads asked, {delivered} accepted");
        assert_eq!(stats.patch_bytes, bytes.iter().sum::<usize>(), "{at}: the page's patch total differs from the patches handed out");
        let ahead = frame.clock.playing && frame.clock.speed < frame.clock.frame_rate;
        let sources: Vec<SourceId> = self.page.sources().map(|(source, _)| source).collect();
        for source in sources {
            let held = self.read.entry(source).or_default();
            let wanted: BTreeSet<i32> = [Some(hour), ahead.then(|| hour + 1)].into_iter().flatten().filter(|h| !held.contains(h)).collect();
            let asked: Vec<i32> = seen.iter().filter(|s| s.source == source).map(|s| s.hour).collect();
            assert_eq!(asked.iter().copied().collect::<BTreeSet<_>>(), wanted, "{at}: source {source} read hours {asked:?}");
            assert_eq!(asked.len(), wanted.len(), "{at}: source {source} read an hour twice: {asked:?}");
            held.extend(asked);
        }
        for s in &seen {
            assert_eq!(s.found, "exact", "{at}: source {} at hour {} found {}", s.source, s.hour, s.found);
        }
        let mut placements = Vec::new();
        for (i, patch) in bytes.iter().enumerate() {
            let hosted = self.page.hosted(i);
            let decision = self.page.engine().decide(hosted.source(), frame.clock.playing);
            assert_eq!(*hosted.body(), Body::Picture, "{at}: placement {} ({}) shows {:?}", hosted.placement().key, self.views[i], hosted.body());
            assert_eq!(decision.hour, hour, "{at}: placement {} ({}) shows hour {}", hosted.placement().key, self.views[i], decision.hour);
            let work = hosted.work();
            let before = std::mem::replace(&mut self.work[i], work);
            placements.push(json!({
                "key": hosted.placement().key,
                "view": self.views[i],
                "source": hosted.source(),
                "shown": decision.hour,
                METRIC: patch,
                "projected": work.projected - before.projected,
                "stepped": work.stepped - before.stepped,
                "cloned": work.cloned - before.cloned,
            }));
        }
        let reads: Vec<Value> = seen.iter().map(|s| json!({ "source": s.source, "serial": s.serial, "hour": s.hour, "found": s.found })).collect();
        json!({
            "record": "frame",
            "phase": frame.phase,
            "ordinal": frame.ordinal,
            "position": frame.clock.position,
            "hour": hour,
            "counts": {
                METRIC: stats.patch_bytes,
                "requests": requests,
                "delivered": delivered,
                "models": stats.models,
                "rebuilt": stats.rebuilt,
                "restamps": stats.restamps,
            },
            "placements": placements,
            "reads": reads,
        })
    }
}

fn measure(case: &Case) -> Vec<Value> {
    assert_eq!(case.schema, SCHEMA, "the perf case has schema {}, this binary reads schema {SCHEMA}", case.schema);
    assert_eq!(case.scenario, SHARED_READ, "this test measures {SHARED_READ}, not {}", case.scenario);
    assert!(
        case.fixture.generator == SHARED_GENERATOR && case.fixture.version == SHARED_GENERATOR_VERSION,
        "the fixture generator {} version {} is not supported: this binary has {SHARED_GENERATOR} version {SHARED_GENERATOR_VERSION}",
        case.fixture.generator,
        case.fixture.version
    );
    assert!(case.play.frame_rate > 0.0 && case.play.speed > 0.0 && case.play.frames > 0, "the play steps need a positive speed, frame rate and frame count");
    let campaign = bake::testing::countries_campaign(case.fixture.countries, case.fixture.hours);
    let mut x = 0.0;
    let mut placements = Vec::new();
    let mut views = Vec::new();
    for placed in &case.placements {
        let declared = view(&placed.view);
        let options = declared.options(Vec::new()).unwrap_or_else(|e| panic!("the defaults of {} are refused: {e}", placed.view));
        placements.push(Placement { key: placed.key, view: declared, options, rect: Rect::new(x, 0.0, x + placed.width, placed.height) });
        views.push(declared.id());
        x += placed.width;
    }
    let page = Page::new(placements, campaign.span).unwrap_or_else(|e| panic!("the page of {} is refused: {e}", case.scenario));
    let mut units: Vec<(dataset::Registration, Instance)> = Vec::new();
    for (_, instance) in page.sources() {
        if !units.iter().any(|(_, i)| i == instance) {
            let registration = catalogue::dataset(instance.name()).unwrap_or_else(|| panic!("{instance} has no production registration"));
            units.push((registration, instance.clone()));
        }
    }
    let baked = bake::testing::bake_campaign(&campaign, &units).unwrap_or_else(|e| panic!("the fixture did not bake: {e}"));
    let store = Store::new(baked.cache.clone(), baked.recording.clone(), baked.span, catalogue::dataset);
    let work = vec![dashboard_engine::Work::default(); page.len()];
    let mut bench = Bench { case, page, store, views, read: BTreeMap::new(), work };

    let mut by_instance: BTreeMap<String, BTreeSet<SourceId>> = BTreeMap::new();
    for i in 0..bench.page.len() {
        let source = bench.page.hosted(i).source();
        by_instance.entry(bench.page.engine().instance(source).to_string()).or_default().insert(source);
    }
    for (instance, sources) in &by_instance {
        assert_eq!(sources.len(), 1, "{}: placements reading {instance} hold separate sources {sources:?}", case.scenario);
    }
    let primary = bench.primary();
    let side: BTreeSet<SourceId> = (0..bench.page.len()).flat_map(|i| bench.page.hosted(i).sides().to_vec()).filter(|s| !primary.contains(s)).collect();

    let text = TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 0);
    let mut records = Vec::new();
    let warm = Clock { position: f64::from(case.warm.hour), speed: 0.0, frame_rate: case.play.frame_rate, playing: false, generation: case.warm.generation };
    records.push(bench.step(&cx, &Frame { phase: "warm", ordinal: 0, clock: warm, dt: 0.0 }));
    let stride = case.play.speed / case.play.frame_rate;
    for ordinal in 0..case.play.frames {
        let position = f64::from(case.warm.hour) + case.play.offset + stride * f64::from(ordinal);
        let clock = Clock { position, speed: case.play.speed, frame_rate: case.play.frame_rate, playing: true, generation: case.warm.generation };
        records.push(bench.step(&cx, &Frame { phase: "play", ordinal, clock, dt: (1.0 / case.play.frame_rate) as f32 }));
    }

    let sources: Vec<Value> = bench
        .page
        .sources()
        .map(|(source, instance)| {
            let role = if primary.contains(&source) { "primary" } else if side.contains(&source) { "side" } else { "other" };
            json!({ "source": source, "instance": instance.to_string(), "version": instance.descriptor.version, "role": role, "hours_read": bench.read.get(&source).map_or(0, BTreeSet::len) })
        })
        .collect();
    let datasets: Vec<Value> = units.iter().map(|(_, instance)| json!({ "instance": instance.to_string(), "version": instance.descriptor.version })).collect();
    let header = json!({
        "record": "header",
        "schema": SCHEMA,
        "scenario": case.scenario,
        "test": "perf_engine_shared_read",
        "fixture_hash": case.fixture_hash,
        "run": case.run,
        "revision": case.revision,
        "profile": case.profile,
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "views": bench.views,
        "datasets": datasets,
    });
    let coverage = json!({
        "record": "coverage",
        "frames": { "warm": 1, "play": case.play.frames },
        "placements": bench.page.len(),
        "primary_sources": primary.len(),
        "side_sources": side.len(),
        "sources": sources,
        "pictures": "every placement drew its exact reading of the clock hour on every frame",
        "complete": true,
    });
    drop(bench);
    drop(baked);
    std::iter::once(header).chain(records).chain(std::iter::once(coverage)).collect()
}

fn var(name: &str) -> Option<OsString> {
    std::env::var_os(name).filter(|v| !v.is_empty())
}

fn dispatch<C: for<'de> Deserialize<'de>>(ordinary_run: impl FnOnce(), run_case: impl FnOnce(C) -> Vec<Value>) {
    match (var(INPUT), var(OUTPUT)) {
        (None, None) => ordinary_run(),
        (Some(_), None) => panic!("{OUTPUT} is not set: a perf run passes both {INPUT} and {OUTPUT}"),
        (None, Some(_)) => panic!("{INPUT} is not set: a perf run passes both {INPUT} and {OUTPUT}"),
        (Some(input), Some(output)) => {
            let input = input.into_string().unwrap_or_else(|_| panic!("{INPUT} is not UTF-8"));
            let case: C = serde_json::from_str(&input).unwrap_or_else(|e| panic!("{INPUT} is not a perf case: {e}"));
            let lines: String = run_case(case).iter().map(|record| format!("{record}\n")).collect();
            std::fs::write(&output, lines).unwrap_or_else(|e| panic!("{OUTPUT} {} cannot be written: {e}", std::path::Path::new(&output).display()));
        }
    }
}

fn ordinary_fixture(countries: u32, hours: u32) -> FixtureDecl {
    FixtureDecl {
        generator: GENERATOR.to_owned(),
        version: GENERATOR_VERSION,
        countries,
        hours,
        table_rows: Some(countries),
        quiet_stride: Some(4),
        one_change_hours: Some(vec![241, 264, 288]),
        dense_stride: Some(168),
        gap: None,
        reused_slot: Some([5, 60]),
        long_labels: Some(true),
    }
}

#[test]
fn perf_engine_shared_read() {
    dispatch::<Case>(
        || {
            let records = measure(&ordinary());
            assert_eq!(records.len(), 1 + 1 + 2 + 1);
            let play: Vec<&Value> = records.iter().filter(|r| r["phase"] == "play").collect();
            assert_eq!(play[0]["counts"]["requests"], 0, "the first playing frame reads again instead of reusing the paused hour");
            assert_eq!(play[1]["counts"]["requests"], 1, "the second playing frame does not read its new hour once");
            assert!(play.iter().all(|r| r["counts"][METRIC].as_u64().is_some()), "a playing frame has no {METRIC} count");
            for r in records.iter().filter(|r| r["record"] == "frame") {
                println!("{SHARED_READ} ordinary {} frame {}: {METRIC} {} bytes, {} reads", r["phase"].as_str().unwrap_or_default(), r["ordinal"], r["counts"][METRIC], r["counts"]["requests"]);
            }
        },
        |case| measure(&case),
    );
}

#[test]
fn perf_view_many_widgets_top_speed() {
    dispatch::<ManyWidgetsCase>(
        || {
            let mut variants = BTreeMap::new();
            variants.insert("default_pages".to_owned(), ManyWidgetsVariant { mode: "default_pages".to_owned(), placements: None });
            variants.insert("generated_60".to_owned(), ManyWidgetsVariant { mode: "generated_60".to_owned(), placements: Some(63) });
            let case = ManyWidgetsCase {
                schema: SCHEMA,
                scenario: "view-many-widgets-top-speed".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: ordinary_fixture(40, 720),
                warm: WarmDecl { hour: 240, generation: 0 },
                play: PlayDecl { frames: 16, speed: 1_440.0, frame_rate: 60.0, offset: 0.5 },
                variants,
            };
            let summary = run_many_widgets(&case);
            for line in &summary.diagnostics {
                println!("{line}");
            }
            let first_play: Vec<&Value> = summary.records.iter().filter(|r| r["phase"] == "play").collect();
            assert_eq!(first_play.len(), 32);
        },
        |case| {
            let summary = run_many_widgets(&case);
            for line in &summary.diagnostics {
                eprintln!("{line}");
            }
            summary.records
        },
    );
}

#[test]
fn perf_view_many_widgets_drag() {
    dispatch::<ManyWidgetsDragCase>(
        || {
            let mut variants = BTreeMap::new();
            variants.insert("default_pages".to_owned(), ManyWidgetsVariant { mode: "default_pages".to_owned(), placements: None });
            variants.insert("generated_60".to_owned(), ManyWidgetsVariant { mode: "generated_60".to_owned(), placements: Some(63) });
            let case = ManyWidgetsDragCase {
                schema: SCHEMA,
                scenario: "view-many-widgets-drag".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: ordinary_fixture(40, 720),
                warm: WarmDecl { hour: 240, generation: 0 },
                drag: DragDecl { frame_rate: 60.0, pixels: 240, rest: 2, sweeps: vec![[0.0, 239.0, 0.1], [239.0, 0.0, 0.1]] },
                variants,
            };
            let summary = run_many_widgets_drag(&case);
            for line in &summary.diagnostics {
                println!("{line}");
            }
            let drag: Vec<&Value> = summary.records.iter().filter(|r| r["phase"] == "drag").collect();
            assert_eq!(drag.len(), 2 * (6 + 6 + 2 + 2));
            assert!(drag.iter().all(|r| r["counts"]["behind"] == 0), "a drag over synchronous reads left a widget behind");
        },
        |case| {
            let summary = run_many_widgets_drag(&case);
            for line in &summary.diagnostics {
                eprintln!("{line}");
            }
            summary.records
        },
    );
}

#[test]
fn perf_view_top_play() {
    dispatch::<PerViewPlayCase>(
        || {
            let mut variants = BTreeMap::new();
            variants.insert("known".to_owned(), PlayVariant { withheld: Vec::new() });
            variants.insert("withheld".to_owned(), PlayVariant { withheld: vec!["land.army".to_owned(), "world.factories".to_owned()] });
            let case = PerViewPlayCase {
                schema: SCHEMA,
                scenario: "view-top-play".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: ordinary_fixture(40, 720),
                warm: WarmDecl { hour: 240, generation: 0 },
                play: PlayDecl { frames: 4, speed: 1_440.0, frame_rate: 60.0, offset: 0.5 },
                variants: Some(variants),
            };
            let records = run_per_view_play(&case, "perf_view_top_play");
            assert_eq!(records.last().unwrap()["complete"], true);
        },
        |case| run_per_view_play(&case, "perf_view_top_play"),
    );
}

#[test]
fn perf_view_hourly_play() {
    dispatch::<PerViewPlayCase>(
        || {
            let case = PerViewPlayCase {
                schema: SCHEMA,
                scenario: "view-hourly-play".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: ordinary_fixture(40, 720),
                warm: WarmDecl { hour: 240, generation: 0 },
                play: PlayDecl { frames: 4, speed: 60.0, frame_rate: 60.0, offset: 0.5 },
                variants: None,
            };
            let records = run_per_view_play(&case, "perf_view_hourly_play");
            assert_eq!(records.last().unwrap()["complete"], true);
        },
        |case| run_per_view_play(&case, "perf_view_hourly_play"),
    );
}

#[test]
fn perf_view_seek() {
    dispatch::<PerViewSeekCase>(
        || {
            let mut f = ordinary_fixture(40, 720);
            f.gap = Some([400, 405]);
            let case = PerViewSeekCase {
                schema: SCHEMA,
                scenario: "view-seek".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: f,
                warm: WarmDecl { hour: 240, generation: 0 },
                seek: SeekDecl { targets: vec![520, 120, 402, 600] },
            };
            let records = run_per_view_seek(&case);
            assert_eq!(records.last().unwrap()["complete"], true);
        },
        |case| run_per_view_seek(&case),
    );
}

#[test]
fn perf_view_scrub() {
    dispatch::<PerViewScrubCase>(
        || {
            let case = PerViewScrubCase {
                schema: SCHEMA,
                scenario: "view-scrub".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: ordinary_fixture(40, 720),
                warm: WarmDecl { hour: 240, generation: 0 },
                scrub: ScrubDecl { targets: vec![250, 260, 290, 270] },
            };
            let records = run_per_view_scrub(&case);
            assert_eq!(records.last().unwrap()["complete"], true);
        },
        |case| run_per_view_scrub(&case),
    );
}

#[test]
fn perf_view_hover() {
    dispatch::<PerViewHoverCase>(
        || {
            let case = PerViewHoverCase {
                schema: SCHEMA,
                scenario: "view-hover".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: ordinary_fixture(40, 720),
                warm: WarmDecl { hour: 240, generation: 0 },
                hover: ActionDecl { turns: 4 },
            };
            let records = run_per_view_hover(&case);
            assert_eq!(records.last().unwrap()["complete"], true);
        },
        |case| run_per_view_hover(&case),
    );
}

#[test]
fn perf_view_scroll_sort() {
    dispatch::<PerViewScrollSortCase>(
        || {
            let case = PerViewScrollSortCase {
                schema: SCHEMA,
                scenario: "view-scroll-sort".to_owned(),
                fixture_hash: "ordinary".to_owned(),
                run: "ordinary".to_owned(),
                revision: "ordinary".to_owned(),
                profile: "ordinary".to_owned(),
                fixture: ordinary_fixture(40, 720),
                warm: WarmDecl { hour: 240, generation: 0 },
                actions: ScrollSortDecl { scroll_turns: 2, sort_turns: 2 },
            };
            let records = run_per_view_scroll_sort(&case);
            assert_eq!(records.last().unwrap()["complete"], true);
        },
        |case| run_per_view_scroll_sort(&case),
    );
}

#[test]
fn perf_repeated_1500_row_traversal_is_detected() {
    let view = catalogue::view("next-elections", "default").expect("next-elections/default");
    let options = fixture::default_options(view, "K000");
    let cfg = fixture::FixtureConfig::mod_default(1_500, 720);
    let span = timeline::Span::new(0, 719).expect("span");
    let mut page = Page::new(vec![Placement { key: 0, view, options, rect: Rect::new(0.0, 0.0, 640.0, 360.0) }], span).expect("page");
    let units = fixture::collect_units(&page);
    let built = fixture::build_fixture("repeat-1500", &cfg, &units);
    let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
    let text = TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 0);
    let views = vec![view.id()];
    let mut prev = vec![dashboard_engine::Work::default()];

    let warm = Clock { position: 240.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 0 };
    let f0 = app_harness::dashboard::step_counted(&mut page, &mut store, &cx, &warm, 0.0, Fades::NONE, &views, &mut prev);
    assert_eq!(f0.placements[0].body, Body::Picture);
    assert_eq!(f0.stats.rows_projected, 1_500, "initial projection visits all 1,500 rows once");

    let next_quiet = Clock { position: 265.0, speed: 1_440.0, frame_rate: 60.0, playing: true, generation: 0 };
    let f1 = app_harness::dashboard::step_counted(&mut page, &mut store, &cx, &next_quiet, 1.0 / 60.0, Fades::NONE, &views, &mut prev);
    assert_eq!(f1.placements[0].body, Body::Picture);
    assert_eq!(f1.stats.rows_projected, 1_500, "repeating a 1,500-row table traversal on a quiet hour is detected in raw counts");
    assert_eq!(page.hosted(0).work().rows_projected, 3_000, "cumulative raw count reflects both 1,500-row traversals");
}

fn table_at(store: &mut Store, instance: &Instance, hour: i32) -> Option<std::sync::Arc<dataset::State>> {
    let request = Request { source: 0, hour, generation: 0, serial: 0, window: None };
    match store.read(instance, &request).found {
        Found::Reading { content, .. } => content.table().cloned(),
        _ => None,
    }
}

fn stamp_only<M: views::stamp::Stamp + PartialEq + std::fmt::Debug>(program: views::PerHour<M>, options: &views::Options, state: &dataset::State, beside: &views::Beside<'_>, at: i32, later: i32) -> Result<(), String> {
    let population = dataset::rows::population(state);
    let direct = program(options, state, &population, beside, later);
    let engine = views::stamp::project(program, options, state, &population, beside, later);
    if engine != direct {
        return Err(format!("projected at {later} it is {direct:?}, and stamped by the engine it is {engine:?}"));
    }
    let restamped = program(options, state, &population, beside, at).and_then(|mut model| views::stamp::stamp(&mut model, later).map(|()| model));
    match (&direct, restamped) {
        (Ok(direct), Ok(restamped)) if *direct != restamped => Err(format!("projected at {at} and stamped {later} it is {restamped:?}, not {direct:?}")),
        _ => Ok(()),
    }
}

fn log_page_at(store: &mut Store, view: &views::View, options: &views::Options, primary: &Instance, hour: i32) -> Option<dataset::log_read::Page> {
    let window = dashboard_engine::scope(view, options, primary, Rect::new(0.0, 0.0, 480.0, 300.0));
    let request = Request { source: 0, hour, generation: 0, serial: 0, window };
    match store.read(primary, &request).found {
        Found::Reading { content, .. } => content.slice().and_then(|slice| views::log::page(slice, hour).ok()),
        _ => None,
    }
}

fn log_stamp_only(project: views::log::Project, options: &views::Options, page: &dataset::log_read::Page, beside: &views::Beside<'_>, later: i32) -> Result<(), String> {
    let quiet = dataset::log_read::Page { hour: later, ..page.clone() };
    let direct = project(options, &quiet, beside, later);
    let engine = views::log::stamped(project, options, &quiet, beside, later);
    if engine != direct {
        return Err(format!("projected at {later} it is {direct:?}, and stamped by the engine it is {engine:?}"));
    }
    let restamped = project(options, page, beside, page.hour).and_then(|mut model| views::stamp::stamp(&mut model, later).map(|()| model));
    match (&direct, restamped) {
        (Ok(direct), Ok(restamped)) if *direct != restamped => Err(format!("projected at {} and stamped {later} it is {restamped:?}, not {direct:?}", page.hour)),
        (Ok(_), Err(why)) => Err(format!("projected at {} it could not be stamped {later}: {why}", page.hour)),
        _ => Ok(()),
    }
}

#[test]
fn perf_every_stamped_log_gives_the_same_rows_at_two_hours_when_no_entry_arrived() {
    let declared: Vec<&'static views::View> = catalogue::views().filter(|v| matches!(v.program, views::Program::Stamped(views::Stamped::Log(_)))).collect();
    assert!(declared.len() >= 12, "the catalogue declares its stamped logs");
    let span = timeline::Span::new(0, 1_999).expect("span");
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let placements = declared.iter().enumerate().map(|(i, &view)| Placement { key: i as u64, view, options: fixture::default_options(view, "K000"), rect }).collect();
    let probe = Page::new(placements, span).expect("a page of every stamped log");
    let units = fixture::collect_units(&probe);
    drop(probe);
    let built = fixture::build_fixture("stamped-logs", &fixture::FixtureConfig::mod_default(300, 2_000), &units);
    let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
    let mut failures = Vec::new();
    for view in &declared {
        let views::Program::Stamped(views::Stamped::Log(program)) = view.program else { unreachable!("only stamped logs are checked") };
        let chosen = fixture::default_options(view, "K000");
        let mut sources = view.sources(&chosen).expect("its sources").into_iter();
        let primary = sources.next().expect("a first read");
        let reads = view.sides();
        let mut checked = 0;
        for hour in [264, 1_032, 1_500] {
            let Some(page) = log_page_at(&mut store, view, &chosen, &primary, hour) else { panic!("{}: its log is read at {hour}", view.id()) };
            if page.light.is_some() {
                continue;
            }
            let sides: Vec<views::Side> = sources.clone().map(|side| table_at(&mut store, &side, hour).map_or_else(|| views::Side::Without(std::sync::Arc::from("not read")), views::Side::Read)).collect();
            let beside = views::Beside::new(&reads, &sides);
            let options = views::log::options_for(&program, &chosen, &beside).unwrap_or_else(|why| panic!("{}: its options at {hour}: {why}", view.id()));
            for later in [hour + 1, hour + 8_760] {
                checked += 1;
                if let Err(why) = log_stamp_only(program.project, &options, &page, &beside, later) {
                    failures.push(format!("{} (log of {hour}, {} rows): {why}", view.id(), page.rows.len()));
                }
            }
        }
        if checked == 0 {
            failures.push(format!("{}: no hour of the fixture showed its log lit, so nothing was checked", view.id()));
        }
    }
    assert!(failures.is_empty(), "a stamped log read the hour beyond its stamp:\n{}", failures.join("\n"));
}

#[test]
fn perf_every_stamped_program_uses_the_hour_only_as_its_stamp() {
    let declared: Vec<&'static views::View> = catalogue::views().filter(|v| matches!(v.program, views::Program::Stamped(s) if !matches!(s, views::Stamped::Log(_)))).collect();
    assert!(declared.len() > 50, "the catalogue declares its stamped programs");
    let span = timeline::Span::new(0, 1_999).expect("span");
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let placements = declared.iter().enumerate().map(|(i, &view)| Placement { key: i as u64, view, options: fixture::default_options(view, "K000"), rect }).collect();
    let probe = Page::new(placements, span).expect("a page of every stamped view");
    let units = fixture::collect_units(&probe);
    drop(probe);
    let built = fixture::build_fixture("stamped", &fixture::FixtureConfig::mod_default(300, 2_000), &units);
    let mut store = Store::new(built.cache.clone(), built.recording.clone(), built.span, catalogue::dataset);
    let mut failures = Vec::new();
    for view in &declared {
        let options = fixture::default_options(view, "K000");
        let mut sources = view.sources(&options).expect("its sources").into_iter();
        let primary = sources.next().expect("a first read");
        let reads = view.sides();
        for hour in [264, 1_032] {
            let Some(state) = table_at(&mut store, &primary, hour) else { panic!("{}: its table is read at {hour}", view.id()) };
            let sides: Vec<views::Side> = sources.clone().map(|side| table_at(&mut store, &side, hour).map_or_else(|| views::Side::Without(std::sync::Arc::from("not read")), views::Side::Read)).collect();
            let beside = views::Beside::new(&reads, &sides);
            let state = if primary.descriptor.shape == dataset::Shape::Series { views::series::label_state(&state, &beside) } else { state };
            for later in [hour + 1, hour + 8_760] {
                let checked = match view.program {
                    views::Program::Stamped(views::Stamped::Bars(p)) => stamp_only(p, &options, &state, &beside, hour, later),
                    views::Program::Stamped(views::Stamped::Table(p)) => stamp_only(p, &options, &state, &beside, hour, later),
                    views::Program::Stamped(views::Stamped::Meter(p)) => stamp_only(p, &options, &state, &beside, hour, later),
                    views::Program::Stamped(views::Stamped::Breakdown(p)) => stamp_only(p, &options, &state, &beside, hour, later),
                    views::Program::Stamped(views::Stamped::Card(p)) => stamp_only(p, &options, &state, &beside, hour, later),
                    views::Program::Stamped(views::Stamped::Flow(p)) => stamp_only(p, &options, &state, &beside, hour, later),
                    views::Program::Stamped(views::Stamped::HeatMatrix(p)) => stamp_only(p, &options, &state, &beside, hour, later),
                    _ => unreachable!("only stamped programs are checked"),
                };
                if let Err(why) = checked {
                    failures.push(format!("{} (table of {hour}): {why}", view.id()));
                }
            }
        }
    }
    assert!(failures.is_empty(), "a stamped program read the hour beyond its stamp:\n{}", failures.join("\n"));
}

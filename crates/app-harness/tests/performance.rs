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

const INPUT: &str = "BATTLEPLAN_PERF_INPUT";
const OUTPUT: &str = "BATTLEPLAN_PERF_OUTPUT";
const SCHEMA: u32 = 1;
const GENERATOR: &str = "bake::testing::countries_campaign";
const GENERATOR_VERSION: u32 = 1;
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
        fixture: Fixture { generator: GENERATOR.to_owned(), version: GENERATOR_VERSION, countries: 20, hours: 720 },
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
        Found::Failed(_) => "failed".to_owned(),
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
        case.fixture.generator == GENERATOR && case.fixture.version == GENERATOR_VERSION,
        "the fixture generator {} version {} is not supported: this binary has {GENERATOR} version {GENERATOR_VERSION}",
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

#[test]
fn perf_engine_shared_read() {
    match (var(INPUT), var(OUTPUT)) {
        (None, None) => {
            let records = measure(&ordinary());
            assert_eq!(records.len(), 1 + 1 + 2 + 1);
            let play: Vec<&Value> = records.iter().filter(|r| r["phase"] == "play").collect();
            assert_eq!(play[0]["counts"]["requests"], 0, "the first playing frame reads again instead of reusing the paused hour");
            assert_eq!(play[1]["counts"]["requests"], 1, "the second playing frame does not read its new hour once");
            assert!(play.iter().all(|r| r["counts"][METRIC].as_u64().is_some()), "a playing frame has no {METRIC} count");
            for r in records.iter().filter(|r| r["record"] == "frame") {
                println!("{SHARED_READ} ordinary {} frame {}: {METRIC} {} bytes, {} reads", r["phase"].as_str().unwrap_or_default(), r["ordinal"], r["counts"][METRIC], r["counts"]["requests"]);
            }
        }
        (Some(_), None) => panic!("{OUTPUT} is not set: a perf run passes both {INPUT} and {OUTPUT}"),
        (None, Some(_)) => panic!("{INPUT} is not set: a perf run passes both {INPUT} and {OUTPUT}"),
        (Some(input), Some(output)) => {
            let input = input.into_string().unwrap_or_else(|_| panic!("{INPUT} is not UTF-8"));
            let case: Case = serde_json::from_str(&input).unwrap_or_else(|e| panic!("{INPUT} is not a perf case: {e}"));
            let lines: String = measure(&case).iter().map(|record| format!("{record}\n")).collect();
            std::fs::write(&output, lines).unwrap_or_else(|e| panic!("{OUTPUT} {} cannot be written: {e}", std::path::Path::new(&output).display()));
        }
    }
}

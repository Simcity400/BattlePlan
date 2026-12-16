
pub(crate) trait PageExt {
    fn panel(&self, widget: usize) -> &widget_core::Panel<widget_bars::Bars>;
}

impl PageExt for dashboard_engine::Page {
    fn panel(&self, widget: usize) -> &widget_core::Panel<widget_bars::Bars> {
        self.panel_of(widget).unwrap_or_else(|| panic!("widget {widget} is not a bars widget"))
    }
}

use std::sync::Arc;

use dataset::{Instance, State, catalogue};
use proptest::prelude::*;
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::Quality;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Fixed, Reason, TextValue, TimeChip, Value};

use dashboard_engine::cadence::{Clock, cadence, stride};
use dashboard_engine::core::{Content, Delivery, Engine, Found, Request, SourceId};
use dashboard_engine::page::{Page, Placement};
use dashboard_engine::store::Read;

pub(crate) fn view(kind: &str, view: &str) -> &'static views::View {
    let view = ::catalogue::view(kind, view).unwrap();
    let options: Vec<views::OptionSpec> = view.options.iter().filter(|o| o.name != views::common::FOLLOW.name).cloned().collect();
    Box::leak(Box::new(views::View { options: Box::leak(options.into_boxed_slice()), ..*view }))
}

fn clock(position: f64, speed: f64, playing: bool, generation: u64) -> Clock {
    Clock { position, speed, frame_rate: 60.0, playing, generation }
}

fn army() -> Instance {
    catalogue::ARMY.instance(catalogue::ARMY.defaults())
}

fn state(hour: i32) -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("manpower", "Fielded manpower")]);
    for (i, tag) in ["AAA", "BBB", "CCC"].into_iter().enumerate() {
        let value = Value::known(Fixed::from(i64::from(hour % 97) + i as i64 * 10));
        let name = TextValue::from_option(Some(tag), Reason::new("no name").unwrap());
        table.push(RowKey::from(tag), vec![Cell::Text(name), Cell::Paint(Paint::Series(i as u8)), Cell::Empty, Cell::Value(value.clone()), Cell::Value(value)]).unwrap();
    }
    Arc::new(State::new(table))
}


fn asks(requests: &[Request]) -> Vec<(SourceId, i32, u64)> {
    requests.iter().map(|r| (r.source, r.hour, r.generation)).collect()
}

fn exact(request: &Request) -> Delivery {
    Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(state(request.hour)) } }
}

#[test]
fn the_cadence_is_hourly_at_low_speed_wider_as_speed_rises_and_daily_at_the_top() {
    crate::install();
    widget_frame::install();
    assert_eq!(stride(1.0, 60.0), 1);
    assert_eq!(stride(60.0, 60.0), 1);
    assert_eq!(stride(61.0, 60.0), 2);
    assert_eq!(stride(240.0, 60.0), 4);
    assert_eq!(stride(300.0, 60.0), 6);
    assert_eq!(stride(720.0, 60.0), 12);
    assert_eq!(stride(1_440.0, 60.0), 24);
    assert_eq!(stride(100_000.0, 60.0), 24);
    assert_eq!(stride(0.0, 60.0), 1);
    let top = cadence(&clock(61_000_000.5, 1_440.0, true, 0));
    assert_eq!((top.hour, top.slot.rem_euclid(24), top.next), (61_000_000, 23, None));
    let slow = cadence(&clock(61_000_000.25, 15.0, true, 0));
    assert_eq!((slow.stride, slow.hour, slow.next), (1, 61_000_000, Some(61_000_001)));
    assert!((slow.fraction - 0.25).abs() < 1e-6);
    let paused = cadence(&clock(61_000_000.9, 1_440.0, false, 0));
    assert_eq!((paused.stride, paused.hour, paused.next, paused.fraction), (1, 61_000_000, None, 0.0));
}

#[test]
fn an_engine_driven_without_a_page_keeps_no_state_the_clock_has_passed() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    engine.source(army(), None);
    let mut passed = Vec::new();
    for hour in 0..3_000 {
        let c = clock(f64::from(hour) + 0.5, 15.0, true, u64::try_from(hour / 500).unwrap());
        for request in engine.frame(&c).requests {
            let shows = request.hour;
            let state = state(shows);
            if shows < 2_900 {
                passed.push(Arc::clone(&state));
            }
            engine.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(state) } });
        }
    }
    dashboard_engine::retire::drained();
    let held = passed.iter().filter(|s| Arc::strong_count(s) > 1).count();
    assert_eq!(held, 0, "of {} states delivered for hours the clock has passed, {held} are still held", passed.len());
}

#[test]
fn pause_shows_the_exact_reading_of_the_clock_hour() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let requests = engine.frame(&clock(500.9, 0.0, false, 0)).requests;
    assert_eq!(asks(&requests), [(source, 500, 0)]);
    assert!(engine.deliver(exact(&requests[0])).accepted());
    let decision = engine.decide(source, false);
    assert_eq!(decision.body, Body::Picture);
    assert_eq!(decision.hour, 500);
    assert_eq!(decision.now.as_ref().and_then(Content::table).map(|s| &**s), Some(&*state(500)));
    assert!(decision.next.is_none());
    assert!(engine.frame(&clock(500.95, 0.0, false, 0)).requests.is_empty());
    for hour in [300, 420, 120, 500] {
        let requests = engine.frame(&clock(f64::from(hour) + 0.5, 0.0, false, 0)).requests;
        let shown = engine.decide(source, false);
        assert!(shown.body != Body::Picture || shown.hour == hour, "scrubbed to {hour} in one generation, the picture of {} is shown unmarked", shown.hour);
        for request in &requests {
            assert!(engine.deliver(exact(request)).accepted());
        }
        let decision = engine.decide(source, false);
        assert_eq!((decision.body, decision.hour), (Body::Picture, hour), "scrubbed to {hour} in one generation and its reading arrived");
    }
}

#[test]
fn a_seek_reads_again_and_shows_what_the_older_generation_asked_for_only_as_behind() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let before = engine.frame(&clock(100.0, 60.0, true, 0)).requests;
    let after = engine.frame(&clock(9_000.0, 60.0, true, 1)).requests;
    assert_eq!(after[0].hour, 9_000);
    assert!(engine.deliver(exact(&before[0])).accepted(), "the newest reading that finished is kept");
    let held = engine.decide(source, true);
    assert_eq!((held.body, held.chip), (Body::Held { since: 100 }, TimeChip::Held { hour: 100 }), "an answer from before the seek is shown behind, never as the hour");
    assert!(!engine.deliver(exact(&before[0])).accepted(), "and is taken once");
    assert!(engine.deliver(exact(&after[0])).accepted());
    assert_eq!(engine.decide(source, true).hour, 9_000);
    let same_hour = engine.frame(&clock(9_000.0, 0.0, false, 2)).requests;
    assert_eq!(same_hour.len(), 1, "a seek to the same hour still reads it again");
}

#[test]
fn in_a_drag_an_answer_slower_than_a_frame_still_shows_behind_and_the_newest_finished_wins() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let mut asked: Vec<Request> = Vec::new();
    let mut shown = Vec::new();
    for (generation, hour) in (0..12u64).zip((500..).step_by(7)) {
        asked.extend(engine.frame(&clock(f64::from(hour) + 0.5, 0.0, false, generation)).requests);
        if generation >= 3 {
            let slow = asked.remove(0);
            assert!(engine.deliver(exact(&slow)).accepted(), "the answer for {} finished three frames late and is not starved by newer asks", slow.hour);
        }
        let decision = engine.decide(source, false);
        assert!(decision.body != Body::Picture || decision.hour == hour, "a late answer is never shown as the hour: {} at {hour}", decision.hour);
        shown.push(decision.hour);
    }
    assert_eq!(shown[3..], [500, 507, 514, 521, 528, 535, 542, 549, 556], "each frame shows the newest answer that finished, behind the pointer");
    let older = Request { serial: 0, ..asked[0].clone() };
    assert!(!engine.deliver(exact(&older)).accepted(), "an answer older than the one shown never replaces it");
    let current = asked.pop().unwrap();
    assert!(engine.deliver(exact(&current)).accepted());
    assert_eq!((engine.decide(source, false).body, engine.decide(source, false).hour), (Body::Picture, 577), "the answer for the pointer's own hour is shown as the hour");
}

#[test]
fn past_the_frontier_the_newest_reading_is_held_and_labelled() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let request = engine.frame(&clock(2_000.0, 0.0, false, 0)).requests.remove(0);
    assert!(engine.deliver(Delivery { request, found: Found::Reading { shows: 1_200, quality: Quality::Beyond, content: Content::Table(state(1_200)) } }).accepted());
    let decision = engine.decide(source, false);
    assert_eq!(decision.body, Body::Held { since: 1_200 });
    assert_eq!(decision.chip, TimeChip::Held { hour: 1_200 });
    let coarse = engine.frame(&clock(2_010.0, 0.0, false, 0)).requests.remove(0);
    assert!(engine.deliver(Delivery { request: coarse, found: Found::Reading { shows: 1_991, quality: Quality::Coarse, content: Content::Table(state(1_991)) } }).accepted());
    assert_eq!(engine.decide(source, false).body, Body::Held { since: 1_991 });
}

#[test]
fn a_widget_waits_for_its_first_reading() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let request = engine.frame(&clock(10.0, 0.0, false, 0)).requests.remove(0);
    assert!(engine.deliver(Delivery { request, found: Found::Nothing }).accepted());
    let decision = engine.decide(source, false);
    assert_eq!(decision.body, Body::Waiting);
    assert!(matches!(decision.chip, TimeChip::Reading { spinner: true, .. }));
}

#[test]
fn a_reading_the_recording_does_not_hold_shows_as_not_recorded_and_an_hour_in_a_gap_as_the_gap_with_its_dates() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    engine.set_extent(timeline::Span::new(0, 99).unwrap());
    let source = engine.source(army(), None);
    let request = engine.frame(&clock(10.0, 0.0, false, 0)).requests.remove(0);
    let refused = Arc::new(State::with_missing(Table::default(), "Army totals are not recorded"));
    engine.deliver(Delivery { request, found: Found::Reading { shows: 10, quality: Quality::Exact, content: Content::Table(refused) } });
    assert!(matches!(engine.decide(source, false).body, Body::NotRecorded { reason: Some(r), span: None } if r.contains("not recorded")));
    let gap = dashboard_engine::live::Gap { first: 20, last: 29, reason: Arc::from(dataset::live::GAP) };
    let span = Some(widget_core::body::Span { first: 20, last: 29 });
    for request in engine.frame(&clock(25.0, 0.0, false, 1)).requests.into_iter().filter(|request| request.source == source) {
        engine.deliver(Delivery { request, found: Found::Gap(gap.clone()) });
    }
    assert!(matches!(engine.decide(source, false).body, Body::NotRecorded { span: s, .. } if s == span), "a followed widget in a gap shows the gap and its dates");
    let pinned = engine.source_bound(army(), None, dashboard_engine::TimeBind::Pin(22));
    for request in engine.frame(&clock(25.0, 0.0, false, 1)).requests.into_iter().filter(|request| request.source == pinned) {
        engine.deliver(Delivery { request, found: Found::Gap(gap.clone()) });
    }
    assert!(matches!(engine.decide(pinned, false).body, Body::NotRecorded { span: s, .. } if s == span), "a pinned widget in a gap shows the gap and its dates");
}

#[test]
fn placements_reading_one_dataset_share_its_source() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let a = engine.source(army(), None);
    let b = engine.source(army(), None);
    let host = engine.source(catalogue::ARMY.instance(catalogue::ARMY.params([("count", "host")]).unwrap()), None);
    assert_eq!(a, b);
    assert_ne!(a, host);
    assert_eq!(engine.frame(&clock(5.0, 0.0, false, 0)).requests.len(), 2);
}

type Step = (f64, f64, bool, u64);

fn stride_case(steps: &[Step]) -> Result<(), TestCaseError> {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let mut position = 61_000_000.0;
    let mut generation = 0;
    let mut fetched_next: Option<(i32, u64)> = None;
    let mut last_read: Option<(i32, i32, u64)> = None;
    let mut motion = None;
    for &(advance, speed, playing, seek) in steps {
        position += advance;
        generation += seek;
        let c = clock(position, speed, playing && speed > 0.0, generation);
        let requests = engine.frame(&c).requests;
        let cadence = engine.cadence().unwrap();
        let hour = position.floor() as i32;
        prop_assert_eq!(cadence.hour, hour);
        if motion.replace((c.speed, c.playing)).is_some_and(|m| m != (c.speed, c.playing)) {
            fetched_next = fetched_next.filter(|&(next, _)| next <= hour);
        }
        let reading_frame = last_read != Some((cadence.slot, cadence.stride, generation));
        let now: Vec<_> = requests.iter().filter(|r| r.hour == hour).collect();
        let next: Vec<_> = requests.iter().filter(|r| Some(r.hour) == cadence.next).collect();
        prop_assert!(now.len() <= 1 && next.len() <= 1 && now.len() + next.len() == requests.len(), "{:?}", requests);
        for r in &now {
            prop_assert_eq!(r.hour, hour);
            prop_assert!(reading_frame, "a frame inside a stride read again");
            prop_assert!(fetched_next != Some((hour, generation)), "the next reading was fetched again as now");
        }
        for r in &next {
            prop_assert_eq!(Some(r.hour), cadence.next);
            fetched_next = Some((r.hour, generation));
        }
        if reading_frame { last_read = Some((cadence.slot, cadence.stride, generation)); }
        for r in &requests {
            prop_assert_eq!(r.source, source);
            prop_assert_eq!(r.generation, generation);
            prop_assert!(engine.deliver(exact(r)).accepted());
        }
        let decision = engine.decide(source, c.playing);
        prop_assert_eq!(decision.body, Body::Picture);
        prop_assert!((cadence.slot..=hour).contains(&decision.hour), "a picture of {} outside the stride {}..={hour}", decision.hour, cadence.slot);
        prop_assert_eq!(decision.next.is_some(), cadence.next.is_some());
    }
    Ok(())
}

#[test]
fn a_next_reading_a_pause_dropped_is_read_again_when_a_step_reaches_its_hour() {
    crate::install();
    widget_frame::install();
    let steps = [(0.0, 0.0, false, 0), (0.0, 0.0, false, 0), (41.293_897_231_002_23, 0.0, false, 0), (0.0, 0.0, false, 0), (0.0, 1.0, true, 0), (0.0, 0.0, false, 0), (1.196_544_548_577_766_8, 0.0, false, 0)];
    stride_case(&steps).unwrap();
}

proptest! {
    #[test]
    fn every_request_is_for_the_clock_hour_or_the_next_each_new_hour_is_read_once_and_every_frame_shows_its_stride(
        steps in proptest::collection::vec((0.0f64..48.0, prop_oneof![Just(0.0), Just(1.0), Just(30.0), Just(60.0), Just(240.0), Just(500.0), Just(1_440.0), Just(5_000.0)], any::<bool>(), 0u64..3), 1..60)
    ) {
        stride_case(&steps)?;
    }

    #[test]
    fn a_delivery_from_an_older_generation_is_only_ever_shown_behind(hours in proptest::collection::vec(0i32..5_000, 2..20)) {
        let mut engine = Engine::new();
        let source = engine.source(army(), None);
        let mut stale = Vec::new();
        for (generation, hour) in hours.iter().enumerate() {
            stale.extend(engine.frame(&clock(f64::from(*hour), 0.0, false, generation as u64)).requests);
        }
        let last = stale.last().unwrap();
        for request in &stale[..stale.len() - 1] {
            engine.deliver(exact(request));
            let shown = engine.decide(source, false);
            prop_assert_eq!(shown.body, Body::Held { since: request.hour });
        }
        prop_assert!(engine.deliver(exact(last)).accepted());
        let shown = engine.decide(source, false);
        prop_assert_eq!((shown.body, shown.hour), (Body::Picture, *hours.last().unwrap()));
    }
}

struct Fake {
    frontier: i32,
    reads: usize,
}

impl Read for Fake {
    fn read(&mut self, _: &Instance, request: &Request) -> Delivery {
        self.reads += 1;
        let found = if request.hour <= self.frontier {
            Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(state(request.hour)) }
        } else {
            Found::Reading { shows: self.frontier, quality: Quality::Beyond, content: Content::Table(state(self.frontier)) }
        };
        Delivery { request: request.clone(), found }
    }

}

#[test]
fn a_page_plays_reads_once_per_reading_and_shows_the_same_picture_as_a_direct_build() {
    crate::install();
    widget_frame::install();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let text = MonoMeasure { em: 0.55 };
    let cx = Ctx::new(&tokens, &styles, &text, 0);
    let race = crate::tests::view("army-size", "race");
    let table = crate::tests::view("army-size", "table");
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let placements = vec![
        Placement { key: 0, view: race, options: race.options(Vec::new()).unwrap(), rect },
        Placement { key: 1, view: table, options: table.options(Vec::new()).unwrap(), rect },
    ];
    let mut page = Page::new(placements, timeline::Span::new(0, 1_000_000).unwrap()).unwrap();
    assert_eq!(sources(&page), [ARMY_SOURCE, NAMES_SOURCE], "the race and the table share the army source, and the table also reads the recorded country names");
    let mut store = Fake { frontier: 1_000, reads: 0 };
    let paused = clock(700.0, 0.0, false, 0);
    page.read(&mut store, &paused);
    page.update(&cx, &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(store.reads, 2, "each source once");
    assert_eq!(*page.panel(0).body(), Body::Picture);

    let bind = match race.program {
        views::Program::Bars(f) => f(&race.options(Vec::new()).unwrap()),
        _ => unreachable!(),
    };
    let direct_model = widget_bars::project(&bind, &state(700).table, 700).unwrap();
    let mut direct = widget_core::Panel::<widget_bars::Bars>::new(page.panel(0).frame().clone(), page.panel(0).subject().clone(), (480.0, 300.0));
    direct.set_model(direct_model, None);
    direct.set_body(Body::Picture);
    direct.rebuild(&cx, Fades::NONE);
    direct.pose(&cx, &widget_core::Clock::still(0.0));
    assert_eq!(page.panel(0).model(), direct.model());
    assert_eq!(page.panel(0).scene().semantics(), direct.scene().semantics());
    assert_eq!(page.panel(0).scene().mark_count(), direct.scene().mark_count());

    for frame in 0..48 {
        let playing = clock(700.0 + f64::from(frame) * 24.0 + 0.5, 1_440.0, true, 0);
        page.read(&mut store, &playing);
        page.update(&cx, &playing, 1.0 / 60.0, Fades::NONE, |_, _| {});
    }
    assert_eq!(store.reads, 2 * (1 + 47), "each source once per reading: the first playing frame is the paused hour, already read exactly");
    assert_eq!(*page.hosted(1).body(), Body::Held { since: 1_000 });
}

struct Kit {
    tokens: Tokens,
    styles: FamilyStyles,
    text: MonoMeasure,
}

impl Kit {
    fn new() -> Self {
        Self { tokens: Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } }
    }

    fn cx(&self) -> Ctx<'_> {
        Ctx::new(&self.tokens, &self.styles, &self.text, 0)
    }
}

fn key(view: &views::View, options: &views::Options) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    (view.id(), options).hash(&mut hasher);
    hasher.finish()
}

fn placement(kind: &str, view: &str, rect: Rect) -> Placement {
    let view = crate::tests::view(kind, view);
    let options = view.options(Vec::new()).unwrap();
    Placement { key: key(view, &options), view, options, rect }
}

fn owned(rect: Rect) -> Placement {
    let view = crate::tests::view("army-size", "race");
    let options = view.options([("countFor".to_owned(), views::OptionValue::Choice(Arc::from("owner")))]).unwrap();
    Placement { key: key(view, &options), view, options, rect }
}

const ARMY_SOURCE: &str = "land.army?count=host&parts=group-manpower";
const NAMES_SOURCE: &str = "world.countries";

fn sources(page: &Page) -> Vec<String> {
    page.sources().map(|(_, instance)| instance.to_string()).collect()
}

fn asked(page: &Page, requests: &[Request]) -> Vec<String> {
    requests.iter().map(|r| page.sources().find(|(id, _)| *id == r.source).map(|(_, instance)| instance.to_string()).unwrap_or_default()).collect()
}

fn exact_everywhere(page: &mut Page, clock: &Clock) -> Vec<Request> {
    let requests = page.requests(clock);
    for request in &requests {
        page.deliver(exact(request));
    }
    requests
}

#[test]
fn a_resized_or_rearranged_widget_keeps_its_reading_and_a_removed_one_stops_reading() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let (small, wide) = (Rect::new(0.0, 0.0, 480.0, 300.0), Rect::new(10.0, 20.0, 910.0, 420.0));
    let mut page = Page::new(vec![placement("army-size", "race", small), owned(small)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    assert_eq!(exact_everywhere(&mut page, &paused).len(), 2);
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let model = page.panel(0).model().cloned();
    assert!(model.is_some());

    page.place(0, wide);
    assert!(page.requests(&paused).is_empty(), "a move asks nothing again");
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!((page.rect(0), page.panel(0).size(), page.panel(0).body()), (wide, (900.0, 400.0), &Body::Picture));
    assert_eq!(page.panel(0).model().cloned(), model, "the reading is kept and laid out again");

    page.arrange(vec![placement("army-size", "table", small), owned(wide), placement("army-size", "race", small)]).unwrap();
    assert_eq!(page.len(), 3);
    let names = exact_everywhere(&mut page, &paused);
    assert_eq!(asked(&page, &names), [NAMES_SOURCE], "the new widget reads its army source, already answered for this hour, again only for the country names it adds");
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.panel(2).model().cloned(), model, "the army race moved to the end with its reading");
    assert_eq!((page.rect(1), page.panel(1).body()), (wide, &Body::Picture));
    assert_eq!(page.hosted(0).body(), &Body::Picture, "a new widget on a source in hand draws at once");

    page.arrange(vec![placement("army-size", "race", small)]).unwrap();
    assert_eq!(sources(&page), [ARMY_SOURCE]);
    let later = clock(800.0, 0.0, false, 0);
    assert_eq!(page.requests(&later).iter().map(|r| r.source).collect::<Vec<_>>(), [0], "a source no widget shows is not read");
    page.arrange(vec![owned(small)]).unwrap();
    assert_eq!(asks(&page.requests(&later)), [(3, 800, 0)], "a source shown again reads again, under an id never given before");
}

#[test]
fn hiding_a_legend_entry_keeps_the_widget_so_its_bars_ease_and_any_other_change_makes_a_new_one() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::page::Input;
    use widget_core::{Mods, Nav};
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 300.0);
    let view = crate::tests::view("army-size", "race");
    let with = |extra: Vec<(String, views::OptionValue)>| {
        let options = view.options([("byType".to_owned(), views::OptionValue::Toggle(true))].into_iter().chain(extra)).unwrap();
        Placement { key: 7, view, options, rect }
    };
    let mut page = Page::new(vec![with(Vec::new())], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    exact_everywhere(&mut page, &paused);
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    page.input(0, &kit.cx(), Input::Key { nav: Nav::Down, mods: Mods::default(), time_ms: 0 });
    let focused = page.panel(0).state().list.focus.clone();
    assert!(focused.is_some());

    let hidden: Arc<str> = Arc::from("part:part:infantry");
    page.arrange(vec![with(vec![(widget_core::legend_toggle::OPTION.to_owned(), views::OptionValue::Rows(vec![hidden.clone()]))])]).unwrap();
    assert!(page.requests(&paused).is_empty(), "the source is unchanged, so nothing is read again");
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.panel(0).model().map(|m| m.spec.0.hidden.to_vec()), Some(vec![hidden]), "the widget projects again with the entry hidden");
    assert_eq!(page.panel(0).state().list.focus, focused, "and it is the same widget, whose pose carries the bars from where they were");

    page.arrange(vec![with(vec![("countFor".to_owned(), views::OptionValue::Choice(Arc::from("owner")))])]).unwrap();
    assert_eq!(page.panel(0).state().list.focus, None, "another option makes a new widget, which redraws at once");
}

fn find(panel: &widget_core::Panel<widget_bars::Bars>, wanted: impl Fn(&widget_core::Target<widget_bars::BarTarget>) -> bool) -> scene_marks::Point {
    let (w, h) = panel.size();
    (0..(w as i32 / 4)).flat_map(|x| (0..(h as i32 / 4)).map(move |y| scene_marks::Point::new(x as f32 * 4.0, y as f32 * 4.0))).find(|p| panel.over(*p).is_some_and(|t| wanted(&t))).expect("a point over the target")
}

#[test]
fn pointer_and_keys_reach_the_widget_the_host_names_and_its_state_outlives_a_new_reading() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::page::Input;
    use widget_core::{Button, Mods, Nav, Target};
    let kit = Kit::new();
    let rect = Rect::new(100.0, 50.0, 580.0, 350.0);
    let mut page = Page::new(vec![placement("army-size", "race", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    exact_everywhere(&mut page, &paused);
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let local = find(page.panel(0), |t| matches!(t, Target::Body(widget_bars::BarTarget::Row(_))));
    let Some(Target::Body(row)) = page.panel(0).over(local) else { unreachable!() };
    let at = scene_marks::Point::new(local.x + rect.x0, local.y + rect.y0);
    page.input(0, &kit.cx(), Input::Move(at));
    assert_eq!(page.panel(0).state().list.hover.as_ref(), Some(&row), "a pointer in page coordinates hovers the row under it");
    page.input(0, &kit.cx(), Input::Key { nav: Nav::Down, mods: Mods::default(), time_ms: 0 });
    let focused = page.panel(0).state().list.focus.clone();
    assert!(focused.is_some(), "a key moves the focus");

    let next = clock(701.0, 0.0, false, 0);
    exact_everywhere(&mut page, &next);
    page.update(&kit.cx(), &next, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.panel(0).model().map(|m| m.hour), Some(701));
    assert_eq!((page.panel(0).state().list.hover.as_ref(), page.panel(0).state().list.focus.clone()), (Some(&row), focused), "hover and focus outlive the reading");
    page.input(0, &kit.cx(), Input::Leave);
    assert_eq!(page.panel(0).state().list.hover, None);

    let failing = clock(900.0, 0.0, false, 0);
    for request in page.requests(&failing) {
        page.deliver(Delivery { request, found: Found::Failed("read failed".into()) });
    }
    page.update(&kit.cx(), &failing, 0.0, Fades::NONE, |_, _| {});
    let local = find(page.panel(0), |t| matches!(t, Target::Action(widget_core::body::Action::Retry(_))));
    let at = scene_marks::Point::new(local.x + rect.x0, local.y + rect.y0);
    let pressed = page.input(0, &kit.cx(), Input::Press(at, Button::Primary));
    assert!(pressed.intents.is_empty() && pressed.used, "a press the panel captures for its release is used");
    let intents = page.input(0, &kit.cx(), Input::Release(at, Button::Primary)).intents;
    assert_eq!(intents, [widget_core::Intent::State(widget_core::body::Action::Retry(widget_core::body::Retry::Local))]);
    assert_eq!(asks(&page.requests(&failing)), [(0, 900, 0)], "the retry the failure offers is done by the page");
}

fn army_parts(hour: i32) -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("part:infantry", "Infantry"), Column::new("manpower", "Fielded manpower")]);
    for (i, tag) in ["AAA", "BBB", "CCC"].into_iter().enumerate() {
        let value = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
        let name = TextValue::from_option(Some(tag), Reason::new("no name").unwrap());
        table.push(RowKey::from(tag), vec![Cell::Text(name), Cell::Paint(Paint::Series(i as u8)), Cell::Empty, value(i64::from(hour % 97) + i as i64 * 10), value(30 - i as i64 * 10), value(i64::from(hour % 97) + i as i64 * 10)]).unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn the_army_table_is_hosted_beside_the_bars_on_one_source_and_a_header_press_sorts_it() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::page::Input;
    use widget_core::{Button, Target};
    use widget_table::{TableFamily, TableTarget};
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 360.0);
    let mut page = Page::new(vec![placement("army-size", "race", rect), placement("army-size", "table", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    assert_eq!(sources(&page), [ARMY_SOURCE, NAMES_SOURCE], "both families read one army source, and the table also reads the recorded country names");
    let paused = clock(700.0, 0.0, false, 0);
    for request in page.requests(&paused) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(army_parts(700)) } });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!((page.hosted(0).body(), page.hosted(1).body()), (&Body::Picture, &Body::Picture));
    let table = page.panel_of::<TableFamily>(1).expect("the second widget is a table");
    assert_eq!(table.model().map(|m| (m.hour(), m.len())), Some((700, 3)));
    assert!(page.panel_of::<TableFamily>(0).is_none() && page.panel_of::<widget_bars::Bars>(1).is_none());
    let (w, h) = table.size();
    let head = (0..(w as i32 / 2)).flat_map(|x| (0..(h as i32 / 2)).map(move |y| scene_marks::Point::new(x as f32 * 2.0, y as f32 * 2.0))).find(|p| matches!(table.over(*p), Some(Target::Body(TableTarget::Head(key))) if &*key == "part:infantry")).expect("the infantry header");
    page.input(1, &kit.cx(), Input::Press(head, Button::Primary));
    page.input(1, &kit.cx(), Input::Release(head, Button::Primary));
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let table = page.panel_of::<TableFamily>(1).unwrap();
    assert_eq!(table.state().sort.as_ref().map(|(key, _)| &**key), Some("part:infantry"), "a header press sorts by that column");
    assert!(page.hosted(1).scene().faults().is_empty());
}

#[test]
fn a_widget_draws_nothing_until_every_side_it_reads_has_answered_so_its_first_picture_is_its_whole_one() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 360.0);
    let mut page = Page::new(vec![placement("army-size", "table", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    let requests = page.requests(&paused);
    assert_eq!(asked(&page, &requests), [ARMY_SOURCE, NAMES_SOURCE]);
    let names = requests.iter().find(|request| asked(&page, std::slice::from_ref(request)) == [NAMES_SOURCE]).cloned().expect("the table asks for the country names");
    for request in requests.into_iter().filter(|request| request.source != names.source) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(army_parts(700)) } });
    }
    for _ in 0..4 {
        page.update(&kit.cx(), &paused, 1.0 / 60.0, Fades::NONE, |_, _| {});
        assert!(page.panel_of::<widget_table::TableFamily>(0).and_then(|table| table.model()).is_none() && !matches!(page.hosted(0).body(), Body::Picture | Body::Held { .. }), "without its names the table is not drawn with placeholder names that change once they come: {:?}", page.hosted(0).body());
    }
    page.deliver(exact(&names));
    page.update(&kit.cx(), &paused, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::Picture, "once its names answer, the table draws");
}

fn folded(dataset: &str, hours: u32, write: impl FnMut(&mut replay_journal::synthetic::Synthetic, u32)) -> Vec<State> {
    use dataset::fold::Facts;
    let recording = dataset::testing::recording(hours, write);
    let Some(dataset::Registration::Chain(dataset)) = ::catalogue::dataset(dataset) else { panic!("{dataset} is a registered table chain") };
    let instance = dataset.descriptor.instance(dataset.descriptor.defaults());
    let mut fold = (dataset.open)(&instance, &Facts::default());
    let mut cursor = recording.cursor(0, dataset.inputs);
    let mut out = Vec::new();
    for hour in 0..hours {
        fold.hour(&cursor.at(hour as i32, hour == 0));
        fold.take(&mut Vec::new());
        out.push(fold.shown().clone());
    }
    out
}

#[test]
fn readings_the_fold_could_not_place_withhold_the_ranks_by_name_through_the_engine() {
    crate::install();
    widget_frame::install();
    use replay_data::rows::{ArmyTotalRow, Recorded, TableId, TagHolderRow};
    use replay_journal::synthetic::{Input, Sample};
    let states = folded("land.army", 2, |synthetic, hour| {
        let mut holders = vec![TagHolderRow { number: 1, epoch: 0, slot: 7, id: 70, tag: b"AAA".to_vec() }];
        if hour == 1 {
            holders.push(TagHolderRow { number: u32::MAX, epoch: 0, slot: 0, id: 0, tag: Vec::new() });
        }
        synthetic.table(TableId::TagHolders, Input::Snapshot { rows: &holders, partial: None, read: true, sample: Sample::FromReadBit }).unwrap();
        let totals = |slot: u32| ArmyTotalRow { slot, owner_battalions: Recorded::Value(5), ..Default::default() };
        synthetic.table(TableId::ArmyTotals, Input::Snapshot { rows: &[totals(7), totals(8), totals(9)], partial: None, read: true, sample: Sample::FromReadBit }).unwrap();
    });
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 360.0);
    let mut page = Page::new(vec![placement("army-size", "race", rect), placement("army-size", "table", rect)], timeline::Span::new(0, 1).unwrap()).unwrap();
    for (hour, state) in states.into_iter().enumerate() {
        let at = clock(hour as f64, 0.0, false, 0);
        let state = Arc::new(state);
        for request in page.requests(&at) {
            let shows = request.hour;
            page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(Arc::clone(&state)) } });
        }
        page.update(&kit.cx(), &at, 0.0, Fades::NONE, |_, _| {});
        let model = page.panel(0).model().expect("a picture of the placed country");
        let unranked = model.spec.0.unranked.as_deref().unwrap_or_default();
        let why = if hour == 0 { "2 contenders are not placed" } else { "who holds a tag is not known" };
        assert!(unranked.contains(why), "hour {hour}: the ranks are withheld saying {why:?}, not {unranked:?}");
        let table = page.panel_of::<widget_table::TableFamily>(1).unwrap().model().expect("a table of the placed country");
        assert_eq!(table.spec().ranks, widget_table::Ranks::Off, "hour {hour}: the table gives no rank the bars withhold");
        assert!(table.spec().warnings.iter().any(|w| w.contains(why)), "hour {hour}: the table says why, as the bars do: {:?}", table.spec().warnings);
    }
}

fn late_by_one(floor: Option<u64>) -> Vec<Body> {
    let kit = Kit::new();
    let mut page = Page::new(vec![placement("army-size", "race", Rect::new(0.0, 0.0, 480.0, 300.0))], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    if let Some(floor) = floor {
        page.set_late(floor);
    }
    let mut late: Vec<Request> = Vec::new();
    let mut shown = Vec::new();
    for hour in [100, 101, 102, 103] {
        let at = clock(f64::from(hour), 60.0, true, 0);
        for request in late.drain(..) {
            page.deliver(exact(&request));
        }
        for request in page.requests(&at) {
            if request.hour == 103 { late.push(request) } else { page.deliver(exact(&request)); }
        }
        page.update(&kit.cx(), &at, 1.0 / 60.0, Fades::NONE, |_, _| {});
        shown.push(page.panel(0).body().clone());
    }
    shown
}

#[test]
fn a_lateness_the_host_states_is_planned_for_before_any_answer_is_late() {
    crate::install();
    widget_frame::install();
    assert_eq!(late_by_one(None)[3], Body::Held { since: 102 }, "a lateness never seen is learnt by being late once");
    assert_eq!(late_by_one(Some(1)), [Body::Picture, Body::Picture, Body::Picture, Body::Picture], "a host that states one frame is answered ahead from the start");
}

#[test]
fn what_a_source_holds_is_bounded_across_a_silent_host_a_late_burst_a_frame_rate_change_and_a_pause() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::core::AHEAD;
    let mut engine = Engine::new();
    engine.set_extent(timeline::Span::new(0, 100_000).unwrap());
    let source = engine.source(army(), None);
    engine.set_late(1);
    let held = |e: &Engine| {
        let s = &e.sources[source];
        (s.asked.len(), s.answers.len() + s.ahead().len() + usize::from(s.picture.is_some()))
    };
    let playing = |frame: u32| clock(700.5 + f64::from(frame) * 24.0, 1_440.0, true, 0);
    let mut silent = Vec::new();
    for frame in 0..300 {
        silent.extend(engine.frame(&playing(frame)).requests);
        engine.presented();
        assert!(held(&engine).0 <= AHEAD + 1, "frame {frame}: a silent host leaves {} requests outstanding", held(&engine).0);
    }
    for request in &silent {
        engine.deliver(exact(request));
    }
    for frame in 300..320 {
        let asked = engine.frame(&playing(frame)).requests;
        assert!(asked.len() <= AHEAD + 1, "frame {frame}: a late burst asks {} hours", asked.len());
        for request in &asked {
            engine.deliver(exact(request));
        }
        engine.presented();
        let (outstanding, readings) = held(&engine);
        assert!(outstanding <= AHEAD + 1 && readings <= 2 * AHEAD + 2, "frame {frame}: {outstanding} outstanding, {readings} readings held");
    }
    let mut rated = Engine::new();
    rated.set_extent(timeline::Span::new(0, 100_000).unwrap());
    let other = rated.source(army(), None);
    rated.set_late(16);
    rated.frame(&Clock { position: 100.0, speed: 60.0, frame_rate: 60.0, playing: true, generation: 0 });
    rated.presented();
    rated.frame(&Clock { position: 102.0, speed: 60.0, frame_rate: 30.0, playing: true, generation: 0 });
    assert!(rated.sources[other].asked.len() <= AHEAD + 1, "a frame-rate change leaves {} requests outstanding", rated.sources[other].asked.len());
    let paused = clock(playing(319).position, 0.0, false, 0);
    engine.frame(&paused);
    let (outstanding, readings) = held(&engine);
    assert!(outstanding <= 1 && readings <= 2 && engine.sources[source].ahead().is_empty(), "paused, a source keeps the window's hour and its picture, nothing ahead: {outstanding} outstanding, {readings} readings");
}

#[test]
fn a_source_shown_again_does_not_take_the_reply_to_a_request_made_before_it_was_released() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let mut page = Page::new(vec![placement("army-size", "race", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    let before = page.frame(&paused).requests;
    page.arrange(Vec::new()).unwrap();
    page.arrange(vec![placement("army-size", "race", rect)]).unwrap();
    let after = page.frame(&paused).requests;
    assert_eq!(after.len(), 1);
    assert!(!page.deliver(Delivery { request: before[0].clone(), found: Found::Nothing }), "the reply to a request made before the release is obsolete");
    assert!(page.deliver(exact(&after[0])));
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.panel(0).body(), &Body::Picture);
}

#[test]
fn reusing_a_source_before_update_never_offers_host_counts_to_the_owner_widget() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let mut page = Page::new(vec![owned(rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    let (host, _) = page.sources().next().unwrap();
    assert_eq!(exact_everywhere(&mut page, &paused).len(), 1, "the host count is answered and accepted, not yet presented");
    page.arrange(Vec::new()).unwrap();
    page.arrange(vec![placement("army-size", "race", rect)]).unwrap();
    let owner = page.hosted(0).source();
    let asked = page.frame(&paused).requests;
    assert_eq!(asked.iter().map(|r| r.source).collect::<Vec<_>>(), [owner], "the owner read is outstanding");
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert!(page.hosted(0).shows().is_none(), "the owner widget has received no owner data, so it shows none: {:?}", page.hosted(0).body());
    assert!(matches!(page.hosted(0).body(), Body::Loading { .. }), "{:?}", page.hosted(0).body());
    assert_ne!(owner, host, "a released source's id is never given to another source");
}

#[test]
fn a_widget_is_matched_by_the_key_its_host_gives_so_identical_widgets_keep_their_own_state() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::page::Input;
    use widget_core::{Button, Target};
    use widget_table::{TableFamily, TableTarget};
    let kit = Kit::new();
    let table = crate::tests::view("army-size", "table");
    let at = |key: u64, x: f32| Placement { key, view: table, options: table.options(Vec::new()).unwrap(), rect: Rect::new(x, 0.0, x + 640.0, 360.0) };
    let mut page = Page::new(vec![at(1, 0.0), at(2, 700.0), at(3, 1_400.0)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    for request in page.requests(&paused) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(army_parts(700)) } });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let middle = page.panel_of::<TableFamily>(1).unwrap();
    let (w, h) = middle.size();
    let head = (0..(w as i32 / 2)).flat_map(|x| (0..(h as i32 / 2)).map(move |y| scene_marks::Point::new(x as f32 * 2.0, y as f32 * 2.0))).find(|p| matches!(middle.over(*p), Some(Target::Body(TableTarget::Head(key))) if &*key == "part:infantry")).unwrap();
    let head = scene_marks::Point::new(head.x + 700.0, head.y);
    page.input(1, &kit.cx(), Input::Press(head, Button::Primary));
    page.input(1, &kit.cx(), Input::Release(head, Button::Primary));
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let sort = |page: &Page, w: usize| page.panel_of::<TableFamily>(w).unwrap().state().sort.as_ref().map(|(key, _)| key.to_string());
    assert_eq!(sort(&page, 1).as_deref(), Some("part:infantry"));
    page.arrange(vec![at(1, 0.0), at(3, 1_400.0)]).unwrap();
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!((sort(&page, 0), sort(&page, 1)), (None, None), "the right table keeps its own state, not the removed middle one's");
    assert_eq!(page.hosted(1).placement().key, 3);
    let saved = widget_table::Saved { choices: std::sync::Arc::new(widget_table::Choices { rank: Some(true), ..widget_table::Choices::default() }), sort: Some((std::sync::Arc::from("part:infantry"), widget_core::Direction::Ascending)) };
    page.set_presentation(1, dashboard_engine::Presentation { table: Some(saved.clone()), ..dashboard_engine::Presentation::default() });
    assert_eq!(page.panel_of::<TableFamily>(1).unwrap().state().saved(), saved, "a layout's saved sort and choices become the table's own");
    assert_eq!(page.panel_of::<TableFamily>(0).unwrap().state().saved(), widget_table::Saved::default(), "and no other table's");
    page.set_presentation(1, dashboard_engine::Presentation { table: Some(widget_table::Saved::default()), ..dashboard_engine::Presentation::default() });
    assert_eq!(page.panel_of::<TableFamily>(1).unwrap().state().saved(), widget_table::Saved::default(), "a reset widget returns its table to the view's defaults");
}

#[test]
fn a_widget_placed_on_a_source_in_hand_is_offered_what_the_source_holds() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 360.0);
    let mut page = Page::new(vec![placement("army-size", "race", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(12.0, 0.0, false, 0);
    for request in page.requests(&paused) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 11, quality: Quality::Beyond, content: Content::Table(army_parts(11)) } });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::Held { since: 11 });
    page.arrange(vec![placement("army-size", "race", rect), placement("army-size", "table", rect)]).unwrap();
    let names = page.requests(&paused);
    assert_eq!(asked(&page, &names), [NAMES_SOURCE], "the army source's coverage has not moved, so only the table's country names are asked");
    for request in names {
        page.deliver(Delivery { request, found: Found::Reading { shows: 11, quality: Quality::Beyond, content: Content::Table(army_parts(11)) } });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(1).body(), &Body::Held { since: 11 }, "the table draws the reading its source holds");
}

#[test]
fn a_hovered_widget_gives_its_tooltip_anchored_in_page_coordinates() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::page::Input;
    use widget_core::Target;
    let kit = Kit::new();
    let rect = Rect::new(100.0, 50.0, 580.0, 350.0);
    let mut page = Page::new(vec![placement("army-size", "race", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    exact_everywhere(&mut page, &paused);
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).tooltip(), None, "nothing pointed, nothing to say");
    let local = find(page.panel(0), |t| matches!(t, Target::Frame(widget_core::FrameControl::Total)));
    page.input(0, &kit.cx(), Input::Move(scene_marks::Point::new(local.x + rect.x0, local.y + rect.y0)));
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let tip = page.hosted(0).tooltip().expect("the hovered control's tooltip");
    let own = page.panel(0).tooltip().unwrap();
    assert_eq!((tip.title.as_str(), tip.rows.len()), (own.title.as_str(), own.rows.len()));
    assert_eq!((tip.anchor.x0, tip.anchor.y0), (own.anchor.x0 + rect.x0, own.anchor.y0 + rect.y0), "the anchor is moved into the page");
}

#[test]
fn the_host_learns_whether_a_widget_used_an_input_so_a_wheel_it_cannot_scroll_scrolls_the_page() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::page::Input;
    let kit = Kit::new();
    let (short, tall) = (Rect::new(0.0, 0.0, 640.0, 110.0), Rect::new(0.0, 400.0, 640.0, 900.0));
    let view = crate::tests::view("army-size", "table");
    let every = view.options([("top".to_owned(), views::OptionValue::Count(None))]).unwrap();
    let table = Placement { key: key(view, &every), view, options: every, rect: short };
    let mut page = Page::new(vec![table, placement("army-size", "race", tall)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    for request in page.requests(&paused) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(army_parts(700)) } });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let down = |rect: Rect| Input::Wheel { at: scene_marks::Point::new(rect.x0 + 200.0, rect.y0 + 80.0), delta: scene_marks::Point::new(0.0, 40.0), step: widget_core::Step::Free };
    assert!(page.input(0, &kit.cx(), down(short)).used, "a table taller than its widget scrolls its own body");
    assert!(!page.input(1, &kit.cx(), down(tall)).used, "a race that fits has nothing to scroll, so the page scrolls");
}

#[test]
fn a_hidden_widget_asks_and_builds_nothing_and_shown_again_presents_what_it_kept_and_the_source_holds() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let keyed = |key| Placement { key, ..placement("army-size", "race", rect) };
    let mut page = Page::new(vec![keyed(1), keyed(2)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let mut page_one = Page::new(vec![placement("army-size", "race", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let first = clock(700.0, 0.0, false, 0);
    exact_everywhere(&mut page, &first);
    exact_everywhere(&mut page_one, &first);
    page.update(&kit.cx(), &first, 0.0, Fades::NONE, |_, _| {});
    page_one.update(&kit.cx(), &first, 0.0, Fades::NONE, |_, _| {});
    page_one.show(0, false);
    assert_eq!(page_one.sources().count(), 1, "a source whose widgets are all hidden is quiet, not released");
    let later = clock(701.0, 0.0, false, 0);
    assert!(page_one.requests(&later).is_empty(), "a quiet source asks for nothing");
    let mut patched = Vec::new();
    page_one.update(&kit.cx(), &later, 1.0 / 60.0, Fades::NONE, |w, _| patched.push(w));
    assert!(patched.is_empty(), "a hidden widget patches nothing");
    assert_eq!(page_one.panel(0).model().map(|m| m.hour), Some(700), "and keeps what it had");
    page_one.show(0, true);
    assert_eq!(asks(&page_one.requests(&later)), [(0, 701, 0)], "shown again it asks for the clock's window");
    page_one.update(&kit.cx(), &later, 1.0 / 60.0, Fades::NONE, |w, _| patched.push(w));
    assert_eq!((patched, page_one.panel(0).body()), (vec![0], &Body::Held { since: 700 }), "and presents what it kept until the answer comes");

    page.show(1, false);
    exact_everywhere(&mut page, &later);
    let mut patched = Vec::new();
    page.update(&kit.cx(), &later, 1.0 / 60.0, Fades::NONE, |w, _| patched.push(w));
    assert_eq!((patched, page.panel(1).model().map(|m| m.hour)), (vec![0], Some(700)), "hidden beside a shown widget, it is skipped");
    page.show(1, true);
    page.update(&kit.cx(), &later, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!((page.panel(1).body(), page.panel(1).model().map(|m| m.hour)), (&Body::Picture, Some(701)), "shown again it presents what its source holds");

    let light_tokens = Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE);
    let light_cx = Ctx::new(&light_tokens, &kit.styles, &kit.text, 1);
    page.show(1, false);
    let during = clock(702.0, 0.0, false, 0);
    exact_everywhere(&mut page, &during);
    page.update(&light_cx, &during, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(page.panel(1).model().map(|m| m.hour), Some(701), "still hidden during the theme change");

    page.show(1, true);
    page.set_budget(0);
    let reveal = clock(703.0, 0.0, false, 0);
    exact_everywhere(&mut page, &reveal);
    let mut reveal_patched = vec![0usize; 2];
    let stats = page.update(&light_cx, &reveal, 1.0 / 60.0, Fades::NONE, |w, patch| {
        reveal_patched[w] += patch.bytes();
    });
    assert_eq!(stats.deferred, 1, "zero budget defers one of the two updated widgets on reveal");
    assert!(reveal_patched[1] > 0, "the hidden widget that returned after a style change must repaint immediately even when deferred: {reveal_patched:?}");
    assert_eq!(page.panel(1).model().map(|m| m.hour), Some(701), "deferred restyle keeps the held model until its data turn");
    page.update(&light_cx, &reveal, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(page.panel(1).model().map(|m| m.hour), Some(703), "and its data update still lands on the next turn");
}

#[test]
fn resume_rejects_the_abandoned_reply() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let mut page = Page::new(vec![placement("army-size", "race", Rect::new(0.0, 0.0, 480.0, 300.0))], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let playing = clock(100.0, 30.0, true, 0);
    let mut late = Vec::new();
    for request in page.requests(&playing) {
        if request.hour == 100 { page.deliver(exact(&request)); } else { late.push(request); }
    }
    page.update(&kit.cx(), &playing, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(late.iter().map(|r| r.hour).collect::<Vec<_>>(), [101]);
    let paused = clock(100.5, 0.0, false, 0);
    page.requests(&paused);
    let resumed = clock(100.75, 30.0, true, 0);
    let again = page.requests(&resumed);
    assert_eq!(again.iter().map(|r| r.hour).collect::<Vec<_>>(), [101], "the dropped lookahead is asked again");
    assert!(!page.deliver(Delivery { request: late[0].clone(), found: Found::Nothing }), "the reply to the abandoned asking is not taken for the new one");
    assert!(again.iter().all(|request| page.deliver(exact(request))));
    let at = clock(101.0, 0.0, false, 0);
    page.requests(&at);
    page.update(&kit.cx(), &at, 0.0, Fades::NONE, |_, _| {});
    assert_eq!((page.panel(0).body(), page.panel(0).model().map(|m| m.hour)), (&Body::Picture, Some(101)));
}

#[test]
fn the_lookahead_keeps_the_windows_nearest_where_the_clock_lands_and_reaches_the_branchs_last_hour() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    engine.set_extent(timeline::Span::new(0, 100_000).unwrap());
    engine.source(army(), None);
    engine.set_late(1);
    let slow = Clock { position: 1_000.5, speed: 1_440.0, frame_rate: 3.0, playing: true, generation: 0 };
    let asked: Vec<i32> = engine.frame(&slow).requests.iter().map(|r| r.hour).collect();
    let landing = dashboard_engine::cadence::on_grid(1_480, 24);
    assert!(asked.contains(&landing), "at 3 fps the window the clock lands in after one frame ({landing}) is asked: {asked:?}");
    assert!(asked.len() <= dashboard_engine::core::AHEAD + 1);

    let mut engine = Engine::new();
    engine.set_extent(timeline::Span::new(0, 121).unwrap());
    engine.source(army(), None);
    engine.set_late(1);
    let near = clock(120.5, 240.0, true, 0);
    let asked: Vec<i32> = engine.frame(&near).requests.iter().map(|r| r.hour).collect();
    assert!(asked.contains(&121), "the branch's last hour, off the grid, is asked ahead when the lookahead reaches it: {asked:?}");
}

#[test]
fn the_army_table_and_the_race_agree_that_a_chosen_country_without_a_reading_is_a_missing_contender() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 640.0, 360.0);
    let chosen = || vec![("countries".to_owned(), views::OptionValue::Countries(vec![Arc::from("AAA"), Arc::from("BBB")]))];
    let at = |key: u64, view: &str| {
        let view = crate::tests::view("army-size", view);
        Placement { key, view, options: view.options(chosen()).unwrap(), rect }
    };
    let mut page = Page::new(vec![at(1, "race"), at(2, "table")], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("part:infantry", "Infantry"), Column::new("manpower", "Fielded manpower")]);
    let value = |v: i64| Cell::Value(Value::known(Fixed::from(v)));
    table.push(RowKey::from("AAA"), vec![Cell::Text(TextValue::from_option(Some("AAA"), Reason::new("no name").unwrap())), Cell::Paint(Paint::Series(0)), Cell::Empty, value(12), value(12), value(12)]).unwrap();
    let only_aaa = Arc::new(State::new(table));
    let paused = clock(700.0, 0.0, false, 0);
    for request in page.requests(&paused) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(Arc::clone(&only_aaa)) } });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    let race = page.panel(0).model().unwrap().spec.0.unranked.clone();
    assert!(race.is_some(), "the race withholds its ranks for BBB's missing reading");
    let layout = page.panel_of::<widget_table::TableFamily>(1).unwrap().layout().expect("a laid out table");
    assert!(layout.order.unranked.is_some(), "the table withholds its ranks as the race does, not ranking AAA first");
    let rows = page.panel_of::<widget_table::TableFamily>(1).unwrap().model().unwrap().len();
    assert_eq!(rows, 2, "the missing contender is a row saying so");
}

static PROJECTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn counted(_: &views::Options, state: &State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<widget_core::model::Valid<widget_table::TableModel>, views::Blocked> {
    PROJECTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut b = widget_table::TableBuilder::new(hour);
    let value = b.figure("value", "Battalions", widget_core::Format::Integer).id();
    let total = state.table.column("battalions").ok_or("no totals").map_err(views::not_recorded)?;
    for (i, row) in state.table.rows().iter().enumerate() {
        b.row(row.key.as_str()).value(value, state.table.cell(i, total).value().cloned().ok_or("no value").map_err(views::not_recorded)?);
    }
    b.build().map_err(|e| e.to_string()).map_err(views::not_recorded)
}

static COUNTED: views::View = views::View {
    kind: "test",
    view: "counted",
    title: "Counted",
    group: "Test",
    label: "Counted",
    family: views::Family::Table,
    reads: &[views::Read { dataset: &dataset::catalogue::ARMY, params: &[("count", views::Param::Fixed("owner"))] }],
    options: &[views::common::TOP],
    program: views::Program::Table(counted),
    choose: None,
};

#[test]
fn a_hidden_widget_rearranged_with_other_options_projects_nothing_until_shown() {
    crate::install();
    widget_frame::install();
    use std::sync::atomic::Ordering;
    let kit = Kit::new();
    let at = |top: u32| Placement { key: 7, view: &COUNTED, options: COUNTED.options([("top".to_owned(), views::OptionValue::Count(Some(top)))]).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 360.0) };
    let mut page = Page::new(vec![at(10)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    for request in page.requests(&paused) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(army_parts(700)) } });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    page.show(0, false);
    let before = PROJECTED.load(Ordering::Relaxed);
    page.arrange(vec![at(5)]).unwrap();
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(PROJECTED.load(Ordering::Relaxed), before, "the hidden replacement projects nothing");
    page.show(0, true);
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert!(PROJECTED.load(Ordering::Relaxed) > before, "shown, it projects what its source holds");
    assert_eq!(page.hosted(0).body(), &Body::Picture);
}

#[test]
fn a_verdict_goes_with_the_answer_it_came_from() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    engine.set_extent(timeline::Span::new(0, 2_499).unwrap());
    let source = engine.source(army(), None);
    let paused = clock(2_500.25, 0.0, false, 0);
    for request in engine.frame(&paused).requests {
        engine.deliver(Delivery { request, found: Found::Outside });
    }
    assert_eq!(engine.decide(source, false).body, Body::OutsideRecording { covers: None });
    engine.frame(&clock(2_500.25, 15.0, true, 0));
    let asked = engine.frame(&paused).requests;
    assert_eq!(asks(&asked), [(source, 2_500, 0)], "the dropped answer is asked again");
    assert!(!matches!(engine.decide(source, false).body, Body::OutsideRecording { .. }), "and its verdict was dropped with it");
}

fn swapping(hour: i32) -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("manpower", "Fielded manpower")]);
    for (i, tag) in ["AAA", "BBB", "CCC"].into_iter().enumerate() {
        let value = match (tag, hour >= 101) {
            ("AAA", false) => 10,
            ("AAA", true) => 40,
            ("BBB", _) => 30,
            _ => 20,
        };
        let name = TextValue::from_option(Some(tag), Reason::new("no name").unwrap());
        table.push(RowKey::from(tag), vec![Cell::Text(name), Cell::Paint(Paint::Series(i as u8)), Cell::Empty, Cell::Value(Value::known(Fixed::from(value))), Cell::Value(Value::known(Fixed::from(value)))]).unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn reduced_motion_snaps_a_rank_swap_during_playback() {
    crate::install();
    widget_frame::install();
    use scene_style::{Appearance, ChartMotion};
    use widget_bars::Bars;
    for motion in [ChartMotion::Snappy, ChartMotion::Smooth, ChartMotion::Cinematic] {
        let theme = Theme::built_in(Mode::Dark).with_appearance(&Appearance { chart_motion: motion, ..Appearance::REFERENCE });
        let kit = Kit { tokens: Tokens::resolve(&theme, Scale::ONE), styles: FamilyStyles::at(Scale::ONE), text: MonoMeasure { em: 0.55 } };
        let mut page = Page::new(vec![placement("army-size", "race", Rect::new(0.0, 0.0, 480.0, 300.0))], timeline::Span::new(0, 5_000).unwrap()).unwrap();
        page.set_reduced(true);
        for hour in 98..=101 {
            let at = clock(f64::from(hour), 60.0, true, 0);
            for request in page.requests(&at) {
                let shows = request.hour;
                page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
            }
            page.update(&kit.cx(), &at, 1.0 / 60.0, Fades::NONE, |_, _| {});
        }
        let panel = page.panel_of::<Bars>(0).unwrap();
        assert_eq!((page.hosted(0).body(), panel.model().map(|m| m.hour)), (&Body::Picture, Some(101)), "{motion:?}: the swap is drawn");
        let mut settled = widget_core::Panel::<Bars>::new(panel.frame().clone(), panel.subject().clone(), panel.size());
        settled.set_model(panel.model().unwrap().clone(), None);
        settled.set_body(panel.body().clone());
        settled.rebuild(&kit.cx(), Fades::NONE);
        settled.pose(&kit.cx(), &widget_core::Clock { dt: 1.0 / 60.0, fraction: 0.0, interval: 1.0 / 60.0, playing: true, reduced: true, reset: true });
        let records = |p: &widget_core::Panel<Bars>| p.scene().draw_list().into_iter().map(|(r, s)| (scene_marks::record::Record { slot: 0, clip: 0, ..r }, s)).collect::<Vec<_>>();
        let mut left = records(&settled);
        let same = records(panel).into_iter().all(|drawn| left.iter().position(|at| *at == drawn).map(|i| left.swap_remove(i)).is_some()) && left.is_empty();
        assert!(same, "{motion:?}: under reduced motion the swapped rows are at their new places on the next frame, whichever draws on top");
    }
}

#[test]
fn a_seek_past_a_jump_settles_the_ranks_in_about_a_quarter_second_without_a_cue() {
    crate::install();
    widget_frame::install();
    use scene_marks::{Key, Node, Role};
    use widget_bars::Bars;
    let kit = Kit::new();
    let mut page = Page::new(vec![placement("army-size", "race", Rect::new(0.0, 0.0, 480.0, 300.0))], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let dt = 1.0 / 60.0;
    let show = |page: &mut Page, at: &Clock| {
        for request in page.requests(at) {
            let shows = request.hour;
            page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
        }
        page.update(&kit.cx(), at, dt, Fades::NONE, |_, _| {});
    };
    let rows = |nodes: Vec<Node>| nodes.into_iter().filter(|n| n.role == Role::ListItem).map(|n| (n.name, n.bounds.y0)).collect::<Vec<_>>();
    let cued = |page: &Page| {
        let scene = page.panel_of::<Bars>(0).unwrap().scene();
        ["AAA", "BBB", "CCC"].iter().any(|row| ["up", "down"].iter().any(|cue| scene.transform(Key::of(("bars", *cue, *row))).is_some_and(|t| t.opacity > 0.0)))
    };
    let before = clock(98.0, 0.0, false, 0);
    for _ in 0..3 {
        show(&mut page, &before);
    }
    let after = clock(400.0, 0.0, false, 1);
    show(&mut page, &after);
    let panel = page.panel_of::<Bars>(0).unwrap();
    assert_eq!(panel.model().map(|m| m.hour), Some(400), "the reading the seek asked for is drawn");
    let mut settled = widget_core::Panel::<Bars>::new(panel.frame().clone(), panel.subject().clone(), panel.size());
    settled.set_model(panel.model().unwrap().clone(), None);
    settled.set_body(panel.body().clone());
    settled.rebuild(&kit.cx(), Fades::NONE);
    settled.pose(&kit.cx(), &widget_core::Clock::still(0.0));
    let target = rows(settled.semantics());
    assert_eq!(target.first().map(|(name, _)| name.as_str()), Some("AAA"), "AAA leads after the seek");
    assert_ne!(rows(page.hosted(0).semantics()), target, "a seek does not snap: the rows set off for their new places");
    let quick = widget_core::pose::seconds(kit.tokens.followers.rank_cue.jump_ms);
    let mut waited = dt;
    while waited < quick + dt {
        assert!(!cued(&page), "a seek past a jump shows no cue");
        show(&mut page, &after);
        waited += dt;
    }
    let landed = rows(page.hosted(0).semantics());
    let near = landed.iter().zip(&target).all(|((a, y), (b, at))| a == b && (y - at).abs() <= 1.0);
    assert!(near, "within the jump time the rows reach their new places: {landed:?} for {target:?}");
    assert!(!cued(&page));
}

#[test]
fn a_page_turned_to_shows_its_new_readings_in_place_with_no_glide_then_moves_again() {
    crate::install();
    widget_frame::install();
    use scene_marks::{Node, Role};
    use widget_bars::Bars;
    let kit = Kit::new();
    let mut page = Page::new(vec![placement("army-size", "race", Rect::new(0.0, 0.0, 480.0, 300.0))], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let dt = 1.0 / 60.0;
    let show = |page: &mut Page, at: &Clock| {
        for request in page.requests(at) {
            let shows = request.hour;
            page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
        }
        page.update(&kit.cx(), at, dt, Fades::NONE, |_, _| {});
    };
    let rows = |nodes: Vec<Node>| nodes.into_iter().filter(|n| n.role == Role::ListItem).map(|n| (n.name, n.bounds.y0)).collect::<Vec<_>>();
    let settled_rows = |page: &Page| {
        let panel = page.panel_of::<Bars>(0).unwrap();
        let mut settled = widget_core::Panel::<Bars>::new(panel.frame().clone(), panel.subject().clone(), panel.size());
        settled.set_model(panel.model().unwrap().clone(), None);
        settled.set_body(panel.body().clone());
        settled.rebuild(&kit.cx(), Fades::NONE);
        settled.pose(&kit.cx(), &widget_core::Clock::still(0.0));
        rows(settled.semantics())
    };
    let before = clock(98.0, 0.0, false, 0);
    for _ in 0..3 {
        show(&mut page, &before);
    }
    page.snap();
    assert!(page.snapping(), "a page turned to waits for the readings its hour asks for");
    let after = clock(400.0, 0.0, false, 1);
    let asked = page.requests(&after);
    for _ in 0..4 {
        page.update(&kit.cx(), &after, dt, Fades::NONE, |_, _| {});
    }
    assert!(page.snapping(), "while its reading is still on the way the widget holds its old picture and the page keeps snapping");
    for request in asked {
        let shows = request.hour;
        page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
    }
    show(&mut page, &after);
    assert_eq!(page.panel_of::<Bars>(0).unwrap().model().map(|m| m.hour), Some(400));
    assert_eq!(rows(page.hosted(0).semantics()), settled_rows(&page), "the reading the page was turned to for is drawn with every row already in its place: no glide, no reshuffle");
    show(&mut page, &after);
    assert!(!page.snapping(), "once its widgets hold their hour's reading the page stops snapping");
    let later = clock(50.0, 0.0, false, 2);
    show(&mut page, &later);
    assert_ne!(rows(page.hosted(0).semantics()), settled_rows(&page), "a seek made on the page after it settled moves its rows as before");
}

#[test]
fn presentation_sets_custom_title_measure_country_chip_and_zoom_without_dropping_view_switch_labels() {
    crate::install();
    widget_frame::install();
    use widget_bars::Bars;
    use widget_core::{CountryChip, ViewSwitch};
    let kit = Kit::new();
    let mut page = Page::new(vec![placement("army-size", "race", Rect::new(0.0, 0.0, 640.0, 320.0))], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let at = clock(100.0, 0.0, false, 0);
    for request in page.requests(&at) {
        let shows = request.hour;
        page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
    }
    page.update(&kit.cx(), &at, 1.0 / 60.0, Fades::NONE, |_, _| {});
    let base_zoom = page.panel_of::<Bars>(0).unwrap().zoom();
    assert_eq!(base_zoom, 1.0);

    let presentation = dashboard_engine::Presentation {
        title: Some("Frontline Force".into()),
        icon: None,
        icon_ink: None,
        country: Some(CountryChip { label: "Following".into(), art: None, count: None, shown: None, pinned: false }),
        folded: Vec::new(),
        views: Some(ViewSwitch { icon: widget_core::Icon::ChartBars, label: "Frontline Force view".into(), choices: vec!["Race".into(), "Lines".into()], ids: Vec::new(), current: 0 }),
        measure: None,
        window: None,
        zoom: 150,
        editing: true,
        time_static: false,
        footers: true,
        table: None,
        exported: None,
        expand: None,
        expand_key: None,
        short: None,
        counted: None,
        campaign: None,
        root: Vec::new(),
        drill: Vec::new(),
        pane: false,
        over_time: None,
        dated: false,
        room: None,
    };
    page.set_presentation(0, presentation.clone());
    page.update(&kit.cx(), &at, 1.0 / 60.0, Fades::NONE, |_, _| {});
    let frame = page.hosted(0).frame();
    assert!(frame.editing, "an edited layout draws each header's grip");
    assert_eq!(frame.title, "Frontline Force");
    assert_eq!(frame.country.as_ref().map(|c| c.label.as_str()), Some("Following"));
    assert_eq!(frame.views.as_ref().map(|v| v.choices.clone()), Some(vec!["Race".to_owned(), "Lines".to_owned()]));
    assert_eq!(page.panel_of::<Bars>(0).unwrap().zoom(), 1.5);

    let semantics = page.hosted(0).semantics();
    let views = semantics.iter().find(|n| n.role == scene_marks::Role::Button && n.name == "Frontline Force view: Race").expect("view chip");
    assert_eq!(page.activate(0, &kit.cx(), views.key), vec![widget_core::Intent::Control(widget_core::FrameControl::ViewMenu)]);

    let measured = dashboard_engine::Presentation { measure: Some("Fielded Manpower".into()), ..presentation };
    page.set_presentation(0, measured.clone());
    page.update(&kit.cx(), &at, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).frame().measure.as_deref(), Some("Fielded Manpower"), "the measure sits beside the title");
    let semantics = page.hosted(0).semantics();
    let measure = semantics.iter().find(|n| n.role == scene_marks::Role::Button && n.name == "Frontline Force: measure, Fielded Manpower").expect("the measure is a button beside the title");
    assert_eq!(page.activate(0, &kit.cx(), measure.key), vec![widget_core::Intent::Control(widget_core::FrameControl::Measure)], "it opens the measure menu");

    use dashboard_engine::TimeBind;
    let first = widget_core::date::engine_hour(widget_core::date::GameDate { year: 1941, month: 1, day: 1, hour: 1 }).unwrap();
    page.set_extent(timeline::Span::new(first, first + 480).unwrap());
    let at = clock(f64::from(first + 216), 0.0, false, 1);
    let exported = Some(widget_core::Exported { title: true, country: true });
    page.set_presentation(0, dashboard_engine::Presentation { exported, ..measured });
    for (time, context) in [
        (TimeBind::Pin(first), "Fielded Manpower \u{b7} Pinned 1 Jan 1941"),
        (TimeBind::Range { from: first, to: first + 24 }, "Fielded Manpower \u{b7} 1 Jan 1941 \u{2013} 2 Jan 1941"),
        (TimeBind::Campaign, "Fielded Manpower \u{b7} Whole campaign"),
        (TimeBind::Follow, "Fielded Manpower"),
    ] {
        page.set_time(0, time);
        for request in page.requests(&at) {
            let shows = request.hour;
            page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
        }
        page.update(&kit.cx(), &at, 1.0 / 60.0, Fades::NONE, |_, _| {});
        let nodes = page.hosted(0).semantics();
        assert!(
            nodes.iter().any(|node| node.role == scene_marks::Role::Label && node.name.ends_with(context)),
            "{time:?} must retain {context} in the exported footer: {:?}",
            nodes.iter().map(|node| &node.name).collect::<Vec<_>>()
        );
        assert!(!nodes.iter().any(|node| node.role == scene_marks::Role::Button && node.name.starts_with("Frontline Force")));
    }
}

#[test]
fn a_repeated_1500_row_traversal_is_detected_in_raw_work_counts() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rows = 1_500usize;
    let make = |hour: i32| -> Arc<State> {
        let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions")]);
        for i in 0..rows {
            let tag = format!("K{i:04}");
            let name = TextValue::from_option(Some(&tag), Reason::new("no name").unwrap());
            table.push(RowKey::new(tag), vec![Cell::Text(name), Cell::Paint(Paint::Series((i % 20) as u8)), Cell::Empty, Cell::Value(Value::known(Fixed::from(i as i64 + i64::from(hour))))]).unwrap();
        }
        Arc::new(State::new(table))
    };
    let mut page = Page::new(
        vec![Placement { key: 1, view: &COUNTED, options: COUNTED.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 360.0) }],
        timeline::Span::new(0, 5_000).unwrap(),
    )
    .unwrap();
    let state = make(100);
    let at = clock(100.0, 0.0, false, 0);
    for request in page.requests(&at) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 100, quality: Quality::Exact, content: Content::Table(Arc::clone(&state)) } });
    }
    let first = page.update(&kit.cx(), &at, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(first.projections, 1);
    assert_eq!(first.rows_projected, rows as u64);
    assert_eq!(first.rows_visited(), rows as u64);

    let repeat = clock(124.0, 1_440.0, true, 0);
    for request in page.requests(&repeat) {
        page.deliver(Delivery { request, found: Found::Reading { shows: 124, quality: Quality::Exact, content: Content::Table(Arc::clone(&state)) } });
    }
    let second = page.update(&kit.cx(), &repeat, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(second.projections, 1, "a non-restamping table projects again even on an identical Arc<State>");
    assert_eq!(second.rows_projected, rows as u64);
    assert_eq!(page.hosted(0).work().rows_projected, (rows * 2) as u64, "the repeated 1,500-row traversal is visible in raw work counts");
}

static STAMPED: views::View = views::View {
    view: "stamped",
    reads: &[views::Read { dataset: &dataset::catalogue::ARMY, params: &[("count", views::Param::Fixed("owner"))] }, views::series::LABELS],
    program: views::Program::Stamped(views::Stamped::Table(counted)),
    ..COUNTED
};

fn labels(name: &str) -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name")]);
    table.push(RowKey::from("AAA"), vec![Cell::Text(TextValue::from_option(Some(name), Reason::new("no name").unwrap()))]).unwrap();
    Arc::new(State::new(table))
}

fn stamped_at(page: &mut Page, kit: &Kit, hour: i32, army: &Arc<State>, side: &Arc<State>) -> ((u64, u64, Body, Option<i32>), (usize, usize, usize)) {
    let paused = clock(f64::from(hour), 0.0, false, 0);
    for request in page.requests(&paused) {
        let content = if page.engine().instance(request.source).descriptor.name == catalogue::ARMY.name { army } else { side };
        page.deliver(Delivery { request, found: Found::Reading { shows: hour, quality: Quality::Exact, content: Content::Table(Arc::clone(content)) } });
    }
    let mut patch = 0;
    let stats = page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, p| patch += p.bytes());
    let shown = page.panel_of::<widget_table::TableFamily>(0).and_then(|p| p.model()).map(|m| m.hour());
    ((stats.projections, stats.rows_visited(), page.hosted(0).body().clone(), shown), (stats.rebuilt, stats.placements_touched, patch))
}

fn lower_bound(state: Arc<State>) -> Arc<State> {
    let mut table = Table::new(state.table.columns().to_vec());
    let battalions = state.table.column("battalions").unwrap();
    for (at, row) in state.table.rows().iter().enumerate() {
        let cells: Vec<Cell> = (0..table.columns().len())
            .map(|column| match state.table.cell(at, column) {
                Cell::Value(value) if column == battalions => Cell::Value(Value::partial(value.measured().unwrap(), Reason::new("Part of the army was not read").unwrap(), widget_core::Bound::AtLeast)),
                cell => cell.clone(),
            })
            .collect();
        table.push(row.key.clone(), cells).unwrap();
    }
    Arc::new(State::new(table))
}

fn stamped_page() -> Page {
    Page::new(vec![Placement { key: 1, view: &STAMPED, options: STAMPED.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 640.0, 360.0) }], timeline::Span::new(0, 5_000).unwrap()).unwrap()
}

#[test]
fn a_stamped_table_on_the_same_table_and_sides_restamps_and_any_change_projects_again() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let mut page = stamped_page();
    let (first, second) = (army_parts(100), army_parts(172));
    let gap = Arc::new(State::with_missing(Table::new(Vec::new()), Arc::from("The army was not read at this hour")));
    let (alpha, renamed) = (labels("Alpha"), labels("Renamed"));
    let mut at = |hour: i32, army: &Arc<State>, side: &Arc<State>| stamped_at(&mut page, &kit, hour, army, side).0;
    assert_eq!(at(100, &first, &alpha), (1, 3, Body::Picture, Some(100)));
    assert_eq!(at(124, &first, &alpha), (0, 0, Body::Picture, Some(124)), "the same table and sides at a later hour are the same model stamped with the hour");
    assert_eq!(at(148, &first, &renamed), (1, 3, Body::Picture, Some(148)), "a side that changed is a change");
    assert_eq!(at(172, &second, &renamed), (1, 3, Body::Picture, Some(172)), "a table that changed is a change");
    assert_eq!(at(196, &gap, &renamed).2, Body::NotRecorded { reason: Some("The army was not read at this hour".into()), span: None }, "a gap is shown as not recorded");
    assert_eq!(at(220, &second, &renamed), (1, 3, Body::Picture, Some(220)), "after the gap the table is projected again, never restamped across it");
}

#[test]
fn a_quiet_hour_moves_only_the_stamp_and_its_tooltip_and_tree_read_as_a_full_rebuild_at_that_hour() {
    crate::install();
    widget_frame::install();
    use dashboard_engine::page::Input;
    let kit = Kit::new();
    let mut page = stamped_page();
    let (first, second) = (lower_bound(army_parts(100)), army_parts(172));
    let (alpha, renamed) = (labels("Alpha"), labels("Renamed"));
    let ((_, _, body, _), (rebuilt, touched, _)) = stamped_at(&mut page, &kit, 100, &first, &alpha);
    assert_eq!((body, rebuilt, touched), (Body::Picture, 1, 1));
    let (shown, quiet) = stamped_at(&mut page, &kit, 124, &first, &alpha);
    assert_eq!(shown, (0, 0, Body::Picture, Some(124)));
    assert_eq!(quiet, (0, 0, 0), "a quiet hour rebuilds nothing, touches no placement and patches nothing");
    let mut direct = stamped_page();
    stamped_at(&mut direct, &kit, 124, &first, &alpha);
    let tree = page.hosted(0).semantics();
    assert_eq!(tree, direct.hosted(0).semantics(), "the tree after a stamp is the tree of a full rebuild at that hour");
    assert!(tree.iter().any(|n| n.role == scene_marks::Role::Table && n.hour == Some(124)), "the table node reads the stamped hour");
    assert_eq!(page.hosted(0).drawn(), direct.hosted(0).drawn());
    let row = tree.iter().find(|n| n.role == scene_marks::Role::Row).expect("a row node").bounds.centre();
    for p in [&mut page, &mut direct] {
        p.input(0, &kit.cx(), Input::Move(row));
    }
    let tip = page.hosted(0).tooltip().expect("a row whose figure is a lower bound has a card that says why");
    assert_eq!(Some(&tip), direct.hosted(0).tooltip().as_ref(), "the tooltip after a stamp is the tooltip of a full rebuild at that hour");
    assert_eq!(tip.hour, Some(124));
    let (_, moved) = stamped_at(&mut page, &kit, 148, &first, &renamed);
    assert_eq!((moved.0, moved.1), (1, 1), "a side that changed rebuilds what shows it");
    let (_, changed) = stamped_at(&mut page, &kit, 172, &second, &renamed);
    assert_eq!((changed.0, changed.1), (1, 1), "a table that changed rebuilds what shows it");
}

fn played_at(page: &mut Page, kit: &Kit, hour: i32, army: &Arc<State>, side: &Arc<State>) -> (usize, usize, usize, u64) {
    let playing = clock(f64::from(hour), 24.0, true, 0);
    for request in page.requests(&playing) {
        let content = if page.engine().instance(request.source).descriptor.name == catalogue::ARMY.name { army } else { side };
        let shows = request.hour;
        page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(Arc::clone(content)) } });
    }
    let mut patch = 0;
    let stats = page.update(&kit.cx(), &playing, 1.0 / 60.0, Fades::NONE, |_, p| patch += p.bytes());
    (stats.rebuilt, stats.placements_touched, patch, stats.rows_visited())
}

#[test]
fn a_live_header_while_playing_rebuilds_touches_and_patches_nothing_on_a_quiet_hour() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let mut page = stamped_page();
    let (first, second, alpha) = (army_parts(100), army_parts(196), labels("Alpha"));
    let (rebuilt, touched, _, _) = played_at(&mut page, &kit, 100, &first, &alpha);
    assert_eq!((rebuilt, touched), (1, 1));
    assert_eq!(page.hosted(0).frame().time, Some(TimeChip::Live { playing: true }), "the header is live, and its dot pulses");
    assert!(page.hosted(0).scene().draw_list().iter().any(|(_, slot)| slot.wave().is_some()), "the pulse is declared to the renderer once, as a wave");
    for hour in [124, 148, 172] {
        assert_eq!(played_at(&mut page, &kit, hour, &first, &alpha), (0, 0, 0, 0), "playing hour {hour}: a quiet hour rebuilds nothing, touches nothing and patches nothing, its pulsing Live dot included");
    }
    assert!(page.hosted(0).scene().draw_list().iter().any(|(_, slot)| slot.wave().is_some()), "and the dot still pulses");
    let (rebuilt, touched, _, _) = played_at(&mut page, &kit, 196, &second, &alpha);
    assert_eq!((rebuilt, touched), (1, 1), "a table that changed rebuilds what shows it");
}

#[test]
fn a_pinned_widget_does_not_retime_or_rebuild_while_playing_and_outside_pin_is_not_recorded() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let mut page = stamped_page();
    let pinned_hour = 100;
    page.set_time(0, dashboard_engine::TimeBind::Pin(pinned_hour));
    let paused = clock(200.0, 0.0, false, 1);
    let old = page.requests(&paused);
    assert!(!old.is_empty());
    page.retry_not_up_to_date();
    assert!(old.iter().all(|request| !page.wanted().wants(request)), "a superseded reader can drop every unanswered pin");
    let (first, second) = (army_parts(pinned_hour), army_parts(200));
    let (alpha, renamed) = (labels("Alpha"), labels("Renamed"));

    let step_playing = |page: &mut Page, play_hour: i32, army: &Arc<State>, side: &Arc<State>| {
        let clock = Clock { position: f64::from(play_hour), speed: 24.0, frame_rate: 60.0, playing: true, generation: 1 };
        let frame = page.frame(&clock);
        let source = page.hosted(0).source();
        let side_source = page.hosted(0).sides()[0];
        for request in frame.requests {
            let content = if request.source == source {
                Content::Table(Arc::clone(army))
            } else if request.source == side_source {
                Content::Table(Arc::clone(side))
            } else {
                continue;
            };
            page.deliver(Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content } });
        }
        page.update(&kit.cx(), &clock, 1.0 / 60.0, Fades::NONE, |_, _| {})
    };

    let settled = step_playing(&mut page, 100, &first, &alpha);
    assert!(old.iter().all(|request| !page.deliver(exact(request))), "the superseded replies cannot replace the new reader's");
    page.retry_not_up_to_date();
    assert!(page.requests(&paused).is_empty(), "the pin already has its answer");
    assert_eq!(settled.rebuilt, 1);
    assert_eq!(page.hosted(0).frame().time, Some(TimeChip::Pinned { hour: Some(pinned_hour) }));

    for play_hour in [124, 148, 172, 200, 240] {
        let stats = step_playing(&mut page, play_hour, &second, &renamed);
        assert_eq!(stats.models, 0, "play hour {play_hour}: pinned widget builds no models");
        assert_eq!(stats.rebuilt, 0, "play hour {play_hour}: pinned widget never rebuilds");
        assert_eq!(stats.retimes, 0, "play hour {play_hour}: pinned widget is never retimed");
        assert_eq!(stats.restamps, 0, "play hour {play_hour}: pinned widget is never restamped");
        assert_eq!(stats.projections, 0, "play hour {play_hour}: pinned widget projects nothing");
        assert_eq!(stats.placements_touched, 0, "play hour {play_hour}: pinned widget touches no placement");
        assert_eq!(stats.patch_bytes, 0, "play hour {play_hour}: pinned widget emits zero patch bytes");
    }

    page.set_time(0, dashboard_engine::TimeBind::Pin(9_999));
    let outside_clock = Clock { position: 240.0, speed: 0.0, frame_rate: 60.0, playing: false, generation: 2 };
    let outside_frame = page.frame(&outside_clock);
    assert!(outside_frame.requests.is_empty(), "an out-of-recording pin issues no store request");
    page.update(&kit.cx(), &outside_clock, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::NotRecorded { reason: Some(dashboard_engine::PINNED_OUTSIDE.into()), span: None });
    assert_eq!(page.hosted(0).frame().time, Some(TimeChip::Pinned { hour: None }));

    let mut range_engine = Engine::new();
    range_engine.set_extent(timeline::Span::new(0, 5_000).unwrap());
    let range_scope = views::Scope { trailing: None, px: 640, zoom: Some((100, 400)), log: None };
    let range_source = range_engine.source_bound(
        army(),
        Some(range_scope.clone()),
        dashboard_engine::TimeBind::Range { from: 100, to: 400 },
    );
    let initial = range_engine.frame(&clock(200.0, 24.0, true, 1));
    assert_eq!(initial.requests.len(), 1);
    assert_eq!(initial.requests[0].hour, 400);
    assert_eq!(initial.requests[0].window, Some(range_scope));
    range_engine.deliver(exact(&initial.requests[0]));
    for play_hour in [224, 248, 300, 500] {
        let playing = range_engine.frame(&clock(f64::from(play_hour), 24.0, true, 2));
        assert!(playing.requests.is_empty(), "play hour {play_hour}: settled range issues no new requests");
        let decision = range_engine.decide(range_source, true);
        assert_eq!(decision.body, Body::Picture);
        assert_eq!(decision.hour, 400);
    }

    let outside_range = range_engine.source_bound(
        army(),
        Some(views::Scope { trailing: None, px: 640, zoom: Some((9_000, 9_500)), log: None }),
        dashboard_engine::TimeBind::Range { from: 9_000, to: 9_500 },
    );
    let outside = range_engine.frame(&clock(200.0, 0.0, false, 3));
    assert!(outside.requests.is_empty(), "an out-of-recording range issues no store request");
    assert_eq!(
        range_engine.decide(outside_range, false).body,
        Body::OutsideRecording { covers: Some(widget_core::body::Span { first: 0, last: 5_000 }) }
    );
}

#[test]
fn a_date_range_binds_an_instant_view_to_its_last_hour_clamped_to_the_recording_as_the_old_app_did() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    engine.set_extent(timeline::Span::new(0, 5_000).unwrap());
    for (from, to, asked) in [(100, 400, Some(400)), (-50, 300, Some(300)), (4_000, 6_000, Some(5_000)), (5_001, 6_000, None), (-90, -10, None)] {
        let source = engine.source_bound(army(), None, dashboard_engine::TimeBind::Range { from, to });
        let frame = engine.frame(&clock(200.0, 24.0, true, 1));
        let hours: Vec<i32> = frame.requests.iter().filter(|request| request.source == source).map(|request| request.hour).collect();
        assert_eq!(hours, asked.into_iter().collect::<Vec<_>>(), "range {from}..{to}: the view's cutoff is the range's last hour inside the recording");
        assert!(frame.requests.iter().filter(|request| request.source == source).all(|request| request.window.is_none()), "an instant view asks one hour, never a window");
        engine.release(source);
    }

    let campaign = engine.source_bound(army(), None, dashboard_engine::TimeBind::Campaign);
    let range = engine.source_bound(army(), None, dashboard_engine::TimeBind::Range { from: 4_000, to: 6_000 });
    let pin = engine.source_bound(army(), None, dashboard_engine::TimeBind::Pin(5_000));
    let paused = clock(200.0, 0.0, false, 1);
    for request in engine.frame(&paused).requests {
        engine.deliver(exact(&request));
    }
    engine.set_extent(timeline::Span::new(0, 7_000).unwrap());
    let refreshed = engine.frame(&paused).requests;
    assert_eq!(asks(&refreshed), [(campaign, 7_000, 0), (range, 6_000, 0)], "only the two cutoffs that moved need new readings");
    for request in refreshed {
        engine.deliver(exact(&request));
    }
    for (source, hour) in [(campaign, 7_000), (range, 6_000), (pin, 5_000)] {
        let decision = engine.decide(source, false);
        assert_eq!((decision.body, decision.hour), (Body::Picture, hour));
    }
}

#[test]
fn exported_trade_ranges_read_their_shared_start_and_each_end_on_the_planned_line() {
    use dashboard_engine::live::{At, LineId, Revision};
    use dashboard_engine::{ExactState, Missing, Outstanding, Participant, TimeBind};

    crate::install();
    widget_frame::install();
    let view = ::catalogue::view("trade-flows", "flow").unwrap();
    let placement = |key| Placement {
        key,
        view,
        options: view.options([("measure".to_owned(), views::OptionValue::Choice("ic".into()))]).unwrap(),
        rect: Rect::new(0.0, 0.0, 640.0, 360.0),
    };
    let mut page = Page::new(vec![placement(1), placement(2), placement(3), placement(4)], timeline::Span::new(0, 36).unwrap()).unwrap();
    page.set_time(0, TimeBind::Range { from: 10, to: 24 });
    page.set_time(1, TimeBind::Range { from: 10, to: 48 });
    page.set_time(2, TimeBind::Range { from: 10, to: 60 });
    page.set_time(3, TimeBind::Pin(10));
    let mut live = Vec::new();
    for request in page.requests(&clock(0.0, 0.0, false, 1)) {
        if page.engine().instance(request.source).descriptor.name == "economy.trade-totals" {
            live.push(request.hour);
        }
    }
    live.sort_unstable();
    live.dedup();
    page.set_extent(timeline::Span::new(0, 72).unwrap());
    let at = |hour| At { revision: Revision { number: 3, length: 123, root: [7; 16] }, line: LineId(2), hour };
    let end = |hour| Participant::Read { at: at(hour), next: None, fraction: 0.0 };
    let gap = Participant::Absent { hour: 60, missing: Missing::Gap { first: 59, last: 61 } };
    let following_pin = end(30);
    page.exact(5, false, vec![(1, end(24)), (2, end(48)), (3, gap), (4, following_pin)]);
    let mut totals = Vec::new();
    for question in page.exact_questions() {
        assert_eq!(question.at, at(question.request.hour));
        if question.instance.descriptor.name == "economy.trade-totals" {
            totals.push(question.at.hour);
        }
    }
    totals.sort_unstable();
    assert_eq!(live, [10, 24, 36], "ranges crossing the recording's end read the last recorded hour");
    assert_eq!(totals, [10, 24, 30, 48], "Follow Pinned moves the pin to hour 30 while the two recorded ranges share their start at 10");
    let ExactState::Outstanding(missing) = page.exact_state() else { panic!("the answers are still due") };
    assert!(!missing.iter().any(|(_, item)| matches!(item, Outstanding::Failed(_))), "{missing:?}");
}

#[test]
fn every_catalogued_view_draws_a_one_line_header_of_one_height_with_one_title_box() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let cx = kit.cx();
    let chip = widget_core::CountryChip { label: "Arvenia · Pinned".into(), art: None, count: None, shown: None, pinned: true };
    let mut drawn: std::collections::BTreeMap<(u32, Vec<u32>), Vec<String>> = std::collections::BTreeMap::new();
    for view in ::catalogue::views() {
        for country in [None, Some(chip.clone())] {
            let presentation = dashboard_engine::Presentation { country, ..dashboard_engine::Presentation::default() };
            let content = crate::hosted::frame(view, Some(widget_core::TimeChip::Live { playing: false }), &presentation);
            let layout = widget_core::frame::layout(&content, 640.0, 320.0, true, &cx);
            let mut out: widget_core::Out<()> = widget_core::Out::new();
            widget_core::frame::marks(&content, &layout, None, false, false, &cx, &mut out);
            let (build, _) = out.finish();
            let mut scene = scene_marks::Scene::new();
            scene.reconcile(build, Fades::NONE);
            let baselines: std::collections::BTreeSet<u32> = scene.draw_list().iter().filter(|(record, _)| record.kind == scene_marks::record::kind::GLYPH).map(|(record, _)| record.a[1].to_bits()).collect();
            let text_lines: Vec<u32> = baselines.into_iter().collect();
            drawn.entry((layout.body.y0.to_bits(), text_lines)).or_default().push(format!("{}/{}", view.kind, view.view));
        }
    }
    assert!(drawn.values().map(Vec::len).sum::<usize>() > 200, "every catalogued view was laid out");
    assert_eq!(drawn.len(), 1, "every header is one line at one height with its title in one box: {drawn:?}");
}

fn counted_page(follow: usize, pinned: usize) -> Page {
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let families = ["race", "mix", "table"];
    let placements = (0..follow + pinned)
        .map(|at| {
            let view = ::catalogue::view("army-size", if at < follow { families[at % families.len()] } else { "race" }).unwrap();
            Placement { key: at as u64, view, options: view.options(Vec::new()).unwrap(), rect }
        })
        .collect();
    let mut page = Page::new(placements, timeline::Span::new(0, 50_000).unwrap()).unwrap();
    for at in follow..follow + pinned {
        page.set_time(at, dashboard_engine::TimeBind::Pin(100 + at as i32));
    }
    page
}

fn answer_all(page: &mut Page, clock: &Clock) {
    for request in page.requests(clock) {
        page.deliver(Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(army_parts(700)) } });
    }
}

fn settle(page: &mut Page, kit: &Kit, at: &Clock) {
    let followers = &kit.tokens.followers;
    let ms = followers.rank_follower.max_ms.max(followers.bar_follower.settle_ms);
    for _ in 0..=ms.div_ceil(1000 / 60) {
        page.update(&kit.cx(), at, 1.0 / 60.0, Fades::NONE, |_, _| {});
    }
}

fn work(stats: &dashboard_engine::FrameStats) -> (usize, usize, usize, u64, usize) {
    (stats.updated, stats.rebuilt, stats.patch_bytes, stats.projections, stats.models)
}

#[test]
fn the_update_works_on_what_changed_none_on_an_unchanged_frame_and_k_of_n_in_proportion_to_k() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let played = |follow: usize, pinned: usize| {
        let mut page = counted_page(follow, pinned);
        let paused = clock(700.0, 0.0, false, 0);
        answer_all(&mut page, &paused);
        page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
        settle(&mut page, &kit, &paused);
        let still = page.update(&kit.cx(), &paused, 1.0 / 60.0, Fades::NONE, |_, _| {});
        let mut changed = Vec::new();
        for frame in 1..=4 {
            let playing = clock(700.0 + f64::from(frame) * 24.0 + 0.5, 1_440.0, true, 0);
            answer_all(&mut page, &playing);
            changed.push(page.update(&kit.cx(), &playing, 1.0 / 60.0, Fades::NONE, |_, _| {}));
        }
        let mut held = Vec::new();
        for frame in 5..=12 {
            let playing = clock(700.0 + f64::from(frame) * 24.0 + 0.5, 1_440.0, true, 0);
            let _ = page.requests(&playing);
            held.push(page.update(&kit.cx(), &playing, 1.0 / 60.0, Fades::NONE, |_, _| {}));
        }
        assert!((0..follow).all(|at| matches!(page.hosted(at).body(), Body::Held { .. })), "the followed widgets hold their last answer once answers stop");
        (still, changed, held)
    };
    for (follow, pinned) in [(3, 1), (3, 9), (6, 1), (6, 24)] {
        let (still, changed, held) = played(follow, pinned);
        assert_eq!(work(&still), (0, 0, 0, 0, 0), "{follow} of {}: a paused frame where nothing changed does no work", follow + pinned);
        for (at, stats) in held.iter().enumerate().skip(1) {
            assert_eq!(work(stats), (0, 0, 0, 0, 0), "{follow} of {}: held frame {at}, the hour moved but nothing shown changed, does no work", follow + pinned);
        }
        for stats in &changed[1..] {
            assert_eq!(stats.updated, follow, "{follow} of {}: a frame where the followed widgets got a new hour updates those widgets and no other", follow + pinned);
        }
    }
    let per = |follow: usize, pinned: usize| played(follow, pinned).1[1..].iter().map(work).collect::<Vec<_>>();
    assert_eq!(per(3, 1), per(3, 9), "the work of a frame where 3 widgets changed does not grow with the widgets that did not");
    assert_eq!(per(6, 1), per(6, 24), "nor where 6 changed");
    let (three, six) = (per(3, 1), per(6, 1));
    for (three, six) in three.iter().zip(&six) {
        assert_eq!((2 * three.0, 2 * three.1, 2 * three.2, 2 * three.3, 2 * three.4), *six, "twice the changed widgets is twice the work");
    }
}

#[test]
fn a_frame_over_its_budget_applies_the_oldest_changes_and_the_rest_keep_their_picture_unmarked_until_their_turn() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let mut page = counted_page(5, 0);
    let first = clock(700.0, 0.0, false, 0);
    answer_all(&mut page, &first);
    page.update(&kit.cx(), &first, 0.0, Fades::NONE, |_, _| {});
    assert!((0..5).all(|at| page.hosted(at).shown() == Some(dashboard_engine::Shown::Hour(700))));
    page.set_budget(0);
    let moved = clock(900.0, 0.0, false, 0);
    answer_all(&mut page, &moved);
    let mut admitted = Vec::new();
    for frame in 0..5 {
        let stats = page.update(&kit.cx(), &moved, 1.0 / 60.0, Fades::NONE, |_, _| {});
        admitted.push((stats.admitted, stats.deferred));
        for at in 0..5 {
            let body = page.hosted(at).body().clone();
            let hour = page.hosted(at).shown();
            match at.cmp(&frame) {
                std::cmp::Ordering::Greater => assert_eq!((body, hour), (Body::Picture, Some(dashboard_engine::Shown::Hour(700))), "frame {frame}: widget {at} keeps its picture, unmarked, however late its turn"),
                _ => assert_eq!((body, hour), (Body::Picture, Some(dashboard_engine::Shown::Hour(900))), "frame {frame}: widget {at} shows the hour asked, oldest change first"),
            }
        }
    }
    assert_eq!(admitted, [(1, 4), (1, 3), (1, 2), (1, 1), (1, 0)], "one change a frame over a spent budget, never none, each widget in turn");
    settle(&mut page, &kit, &moved);
    let quiet = page.update(&kit.cx(), &moved, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(work(&quiet), (0, 0, 0, 0, 0), "and once every change is applied the frame does nothing");
}

#[test]
fn a_projection_that_fits_the_frame_is_applied_in_it_and_one_that_does_not_keeps_the_picture_until_it_lands() {
    crate::install();
    widget_frame::install();
    type Queue = Arc<std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
    let kit = Kit::new();
    let queue: Queue = Arc::default();
    let held = Arc::clone(&queue);
    let mut page = counted_page(2, 0);
    page.set_spawn(Some(Arc::new(move |job| held.lock().unwrap().push(job))));
    let run_all = |queue: &Queue| {
        let jobs: Vec<_> = std::mem::take(&mut *queue.lock().unwrap());
        let ran = jobs.len();
        for job in jobs {
            job();
        }
        ran
    };
    let first = clock(700.0, 0.0, false, 0);
    answer_all(&mut page, &first);
    page.update(&kit.cx(), &first, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(page.hosted(0).body(), &Body::Loading { label: widget_core::body::LoadingLabel::Loading, label_shown: false }, "nothing drawn yet while the first projection is made");
    assert_eq!(run_all(&queue), 2, "one projection a widget, off the frame thread");
    page.update(&kit.cx(), &first, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!((0..2).all(|at| page.hosted(at).shown() == Some(dashboard_engine::Shown::Hour(700))), "the landed projections are shown in the next frame");
    let near = clock(800.0, 0.0, false, 0);
    answer_all(&mut page, &near);
    page.update(&kit.cx(), &near, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!((0..2).all(|at| (page.hosted(at).body(), page.hosted(at).shown()) == (&Body::Picture, Some(dashboard_engine::Shown::Hour(800)))), "a projection whose measured cost fits what the frame has left is made in the frame that got its answer");
    assert_eq!(run_all(&queue), 0, "and nothing is sent off the frame thread");
    page.set_budget(0);
    let moved = clock(900.0, 0.0, false, 0);
    answer_all(&mut page, &moved);
    for frame in 0..8 {
        page.update(&kit.cx(), &moved, 1.0 / 60.0, Fades::NONE, |_, _| {});
        assert!((0..2).all(|at| (page.hosted(at).body(), page.hosted(at).shown()) == (&Body::Picture, Some(dashboard_engine::Shown::Hour(800)))), "frame {frame}: a projection that does not fit the frame leaves it, and the picture stays, unmarked, however long it is made");
    }
    assert_eq!(run_all(&queue), 2, "a projection is asked once, not again each frame it is late, and a widget waiting for one never takes another's turn");
    page.set_budget(u64::MAX);
    page.update(&kit.cx(), &moved, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!((0..2).all(|at| (page.hosted(at).body(), page.hosted(at).shown()) == (&Body::Picture, Some(dashboard_engine::Shown::Hour(900)))), "and its picture once it lands");
    settle(&mut page, &kit, &moved);
    let quiet = page.update(&kit.cx(), &moved, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert_eq!(work(&quiet), (0, 0, 0, 0, 0), "then nothing");
}

struct FirstMeasured {
    inner: MonoMeasure,
    seen: std::sync::Mutex<std::collections::HashMap<(String, u32, u32), std::thread::ThreadId>>,
}

impl scene_marks::TextMeasure for FirstMeasured {
    fn shape(&self, text: &str, style: &scene_style::TypeStyle, max_width: Option<f32>) -> scene_marks::ShapedText {
        let key = (text.to_owned(), style.size.to_bits(), max_width.map_or(u32::MAX, f32::to_bits));
        self.seen.lock().unwrap().entry(key).or_insert_with(|| std::thread::current().id());
        self.inner.shape(text, style, max_width)
    }
}

fn first_install(measured: bool) -> Vec<String> {
    type Queue = Arc<std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
    let kit = Kit::new();
    let text = Arc::new(FirstMeasured { inner: kit.text, seen: std::sync::Mutex::default() });
    let queue: Queue = Arc::default();
    let held = Arc::clone(&queue);
    let mut page = counted_page(3, 0);
    page.set_spawn(Some(Arc::new(move |job| held.lock().unwrap().push(job))));
    if measured {
        let (tokens, styles, shared) = (kit.tokens.clone(), kit.styles, Arc::clone(&text));
        page.set_measure(Some(Arc::new(move |f: &mut dyn FnMut(&Ctx<'_>)| f(&Ctx::new(&tokens, &styles, &*shared, 0)))));
    }
    let cx = Ctx::new(&kit.tokens, &kit.styles, &*text, 0);
    let first = clock(700.0, 0.0, false, 0);
    answer_all(&mut page, &first);
    page.update(&cx, &first, 0.0, Fades::NONE, |_, _| {});
    let jobs: Vec<_> = std::mem::take(&mut *queue.lock().unwrap());
    assert_eq!(jobs.len(), 3, "one projection a widget");
    std::thread::spawn(move || jobs.into_iter().for_each(|job| job())).join().unwrap();
    let frame = std::thread::current().id();
    let before: std::collections::HashSet<(String, u32, u32)> = text.seen.lock().unwrap().iter().filter(|(_, at)| **at == frame).map(|(k, _)| k.clone()).collect();
    page.update(&cx, &first, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!((0..3).all(|at| page.hosted(at).shown() == Some(dashboard_engine::Shown::Hour(700))), "the landed projections are installed in the next frame");
    let mut new: Vec<String> = text.seen.lock().unwrap().iter().filter(|(k, at)| **at == frame && !before.contains(*k)).map(|(k, _)| k.0.clone()).collect();
    new.sort();
    new
}

fn second_revision_install(rebound: bool) -> Vec<String> {
    type Queue = Arc<std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
    let kit = Kit::new();
    let text = Arc::new(FirstMeasured { inner: kit.text, seen: std::sync::Mutex::default() });
    let queue: Queue = Arc::default();
    let held = Arc::clone(&queue);
    let mut page = counted_page(3, 0);
    page.set_spawn(Some(Arc::new(move |job| held.lock().unwrap().push(job))));
    let (tokens0, styles0, shared0) = (kit.tokens.clone(), kit.styles, Arc::clone(&text));
    page.set_measure(Some(Arc::new(move |f: &mut dyn FnMut(&Ctx<'_>)| f(&Ctx::new(&tokens0, &styles0, &*shared0, 0)))));
    let cx0 = Ctx::new(&kit.tokens, &kit.styles, &*text, 0);
    let first = clock(700.0, 0.0, false, 0);
    answer_all(&mut page, &first);
    page.update(&cx0, &first, 0.0, Fades::NONE, |_, _| {});
    let jobs: Vec<_> = std::mem::take(&mut *queue.lock().unwrap());
    std::thread::spawn(move || jobs.into_iter().for_each(|job| job())).join().unwrap();
    page.update(&cx0, &first, 1.0 / 60.0, Fades::NONE, |_, _| {});

    let scale1 = Scale::new(1.5).unwrap();
    let tokens1 = Tokens::resolve(Theme::built_in(Mode::Dark), scale1);
    let styles1 = FamilyStyles::at(scale1);
    if rebound {
        let (tokens1, styles1, shared1) = (tokens1.clone(), styles1, Arc::clone(&text));
        page.set_measure(Some(Arc::new(move |f: &mut dyn FnMut(&Ctx<'_>)| f(&Ctx::new(&tokens1, &styles1, &*shared1, 1)))));
    }
    let cx1 = Ctx::new(&tokens1, &styles1, &*text, 1);
    page.set_budget(0);
    let second = clock(800.0, 0.0, false, 0);
    for request in page.requests(&second) {
        page.deliver(Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(army_parts(800)) } });
    }
    for _ in 0..3 {
        page.update(&cx1, &second, 1.0 / 60.0, Fades::NONE, |_, _| {});
    }
    let jobs: Vec<_> = std::mem::take(&mut *queue.lock().unwrap());
    assert_eq!(jobs.len(), 3, "one second-revision projection per widget");
    std::thread::spawn(move || jobs.into_iter().for_each(|job| job())).join().unwrap();
    let frame = std::thread::current().id();
    let before: std::collections::HashSet<(String, u32, u32)> = text.seen.lock().unwrap().iter().filter(|(_, at)| **at == frame).map(|(k, _)| k.clone()).collect();
    page.set_budget(u64::MAX);
    page.update(&cx1, &second, 1.0 / 60.0, Fades::NONE, |_, _| {});
    assert!((0..3).all(|at| page.hosted(at).shown() == Some(dashboard_engine::Shown::Hour(800))), "all widgets install hour 800 at the new scale");
    let mut new: Vec<String> = text.seen.lock().unwrap().iter().filter(|(k, at)| **at == frame && !before.contains(*k)).map(|(k, _)| k.0.clone()).collect();
    new.sort();
    new
}

#[test]
fn a_table_s_first_build_after_its_projection_lands_measures_no_text_on_the_frame_thread() {
    crate::install();
    widget_frame::install();
    let unmeasured = first_install(false);
    let measured = first_install(true);
    let frame = ["Army Size", "Live"];
    assert!(unmeasured.iter().any(|t| !frame.contains(&t.as_str())), "without a measuring context the body's text is measured on the frame thread: {unmeasured:?}");
    assert!(measured.iter().all(|t| frame.contains(&t.as_str())), "the projection's job measured every text the body lays out and draws, so the frame thread measures only the frame's own title and time: {measured:?}");

    let stale = second_revision_install(false);
    let rebound = second_revision_install(true);
    assert!(stale.iter().any(|t| !frame.contains(&t.as_str())), "without rebinding the measurement closure to the new scale, body text at the new scale falls back to the frame thread: {stale:?}");
    assert!(rebound.iter().all(|t| frame.contains(&t.as_str())), "after rebinding measurement to the new scale, the detached projection premeasures all body text: {rebound:?}");
}

struct Swatch;

impl widget_core::Family for Swatch {
    type Model = ();
    type State = ();
    type Layout = Rect;
    type Target = u8;
    type Hover = ();

    fn layout(_: &(), _: Option<&()>, _: &(), body: Rect, _: &Ctx<'_>) -> Rect {
        body
    }

    fn marks(_: &(), body: &Rect, _: &(), cx: &Ctx<'_>, out: &mut widget_core::Out<u8>) {
        out.b.rect(scene_marks::Key::of("accent"), Rect::new(body.x0, body.y0, body.x0 + 40.0, body.y0 + 10.0), &scene_marks::RectStyle::fill(cx.ink(scene_style::ColourRole::Accent)));
    }

    fn reduce(_: &(), _: &Rect, state: &(), _: &widget_core::Input<u8>, _: &Ctx<'_>) -> ((), Vec<widget_core::Intent>) {
        (*state, Vec::new())
    }

    fn pointed(_: &(), _: &(), _: &Rect) -> Option<u8> {
        None
    }

    fn tooltip(_: &(), _: &Rect, _: &u8, _: Option<Rect>) -> Option<widget_core::Tooltip> {
        None
    }

    fn drawn(_: &(), _: &Rect) -> Vec<widget_core::Drawn> {
        Vec::new()
    }
}

#[test]
fn a_colour_probe_reads_the_repainted_marks_and_leaves_the_scene_and_its_motion_as_they_were() {
    widget_frame::install();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
    let probe_tokens = tokens.probing(&[scene_style::ColourRole::Accent], &[]);
    let styles = FamilyStyles::at(Scale::ONE);
    let text = MonoMeasure { em: 0.5 };
    let (live, probe) = (Ctx::new(&tokens, &styles, &text, 1), Ctx::new(&probe_tokens, &styles, &text, 2));
    let fading = Fades { enter: 0.3, exit: 0.3 };
    let made = || {
        let subject = widget_core::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
        let mut panel: widget_core::Panel<Swatch> = widget_core::Panel::new(widget_core::FrameContent::default(), subject, (200.0, 100.0));
        panel.set_body(Body::Picture);
        panel.set_model(widget_core::model::Valid::new(()).unwrap(), None);
        panel.rebuild(&live, fading);
        panel
    };
    let (mut probed, mut untouched) = (made(), made());
    let before = probed.scene().painted();
    let after = probed.probe(&probe, &live);
    assert_eq!(scene_marks::repainted(&before, &after), vec![scene_marks::Key::of("accent")], "the probe sees the mark painted in the swapped colour");
    assert_eq!(probed.scene().painted(), before, "the live scene comes back");
    assert!(probed.patch() == untouched.patch(), "and nothing it was easing jumps: the pending patch is the one an unprobed panel sends");
    probed.set_model(widget_core::model::Valid::new(()).unwrap(), None);
    assert!(probed.rebuild(&live, fading), "the next update after a probe rebuilds the scene that came back");
    assert_eq!(probed.scene().painted(), before, "and paints it as before");
}

#[test]
fn show_batch_matches_sequential_show_and_quiets_hidden_sources() {
    crate::install();
    widget_frame::install();
    let extent = timeline::Span::new(0, 24).unwrap();
    let host_opts = views::Options::defaults(views::army_size::TABLE.options);
    let owner_opts = views::Options::of(views::army_size::TABLE.options, [("countFor".to_owned(), views::OptionValue::Choice("owner".into()))]).unwrap();
    let placements = || {
        vec![
            Placement { key: 1, view: &views::army_size::TABLE, options: host_opts.clone(), rect: Rect::new(0.0, 0.0, 400.0, 300.0) },
            Placement { key: 2, view: &views::army_size::TABLE, options: owner_opts.clone(), rect: Rect::new(0.0, 320.0, 400.0, 620.0) },
            Placement { key: 3, view: &views::army_size::TABLE, options: host_opts.clone(), rect: Rect::new(0.0, 640.0, 400.0, 940.0) },
        ]
    };
    let c = clock(0.0, 0.0, false, 0);
    let sides = views::army_size::TABLE.reads.len() - 1;

    let mut batched = Page::new(placements(), extent).unwrap();
    let mut sequential = Page::new(placements(), extent).unwrap();
    batched.show_batch([(0, false), (1, false), (2, true)]);
    sequential.show(0, false);
    sequential.show(1, false);
    sequential.show(2, true);
    let reqs = batched.frame(&c).requests;
    assert_eq!(reqs.len(), 1 + sides);
    assert_eq!(reqs, sequential.frame(&c).requests);

    batched.show_batch([(2, false)]);
    sequential.show(2, false);
    let reqs = batched.frame(&c).requests;
    assert!(reqs.is_empty());
    assert_eq!(reqs, sequential.frame(&c).requests);

    batched.show_batch([(0, true), (1, true)]);
    sequential.show(0, true);
    sequential.show(1, true);
    let reqs = batched.frame(&c).requests;
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs, sequential.frame(&c).requests);

    let c1 = clock(1.0, 0.0, false, 1);
    let reqs = batched.frame(&c1).requests;
    assert_eq!(reqs.len(), 2 + sides);
    assert_eq!(reqs, sequential.frame(&c1).requests);
}

#[test]
fn updating_analytics_shows_progress_and_retries_stale_widgets_without_reopen() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let mut page = Page::new(vec![placement("army-size", "race", rect)], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);

    page.set_analytics_updating(Some((None, "Updating analytics".into())));
    for request in page.requests(&paused) {
        page.deliver(Delivery { request, found: Found::NotUpToDate("stale form".into()) });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*page.panel(0).body(), Body::UpdatingAnalytics { progress: None, reason: "Updating analytics".into(), quiet: false });
    assert_eq!(page.panel(0).frame().time, Some(TimeChip::Live { playing: false }));
    assert!(page.panel(0).frame().busy);

    page.set_analytics_updating(Some((Some("12 Of 100 Hours".into()), "Updating analytics".into())));
    assert_eq!(*page.panel(0).body(), Body::UpdatingAnalytics { progress: Some("12 Of 100 Hours".into()), reason: "Updating analytics".into(), quiet: false });

    page.quiet(0, true);
    assert_eq!(*page.panel(0).body(), Body::UpdatingAnalytics { progress: Some("12 Of 100 Hours".into()), reason: "Updating analytics".into(), quiet: true });
    page.quiet(0, false);
    assert_eq!(*page.panel(0).body(), Body::UpdatingAnalytics { progress: Some("12 Of 100 Hours".into()), reason: "Updating analytics".into(), quiet: false });

    page.set_analytics_updating(None);
    assert_eq!(*page.panel(0).body(), Body::NotUpToDate { reason: "stale form".into() });
    assert!(!page.panel(0).frame().busy);
    assert!(page.requests(&paused).is_empty());

    assert!(page.retry_not_up_to_date());
    assert!(!exact_everywhere(&mut page, &paused).is_empty());
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*page.panel(0).body(), Body::Picture);
}

#[test]
fn a_widget_whose_names_are_still_updating_waits_for_them_rather_than_drawing_its_rows_unnamed() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let view = &views::army_size::TABLE;
    let placement = Placement { key: 1, view, options: views::Options::defaults(view.options), rect: Rect::new(0.0, 0.0, 480.0, 300.0) };
    let mut page = Page::new(vec![placement], timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let paused = clock(700.0, 0.0, false, 0);
    let names = view.reads[1].dataset.name;
    let updating: Vec<SourceId> = page.sources().filter(|(_, instance)| instance.descriptor.name == names).map(|(source, _)| source).collect();
    assert!(!updating.is_empty(), "the table reads its names beside its rows");

    page.set_analytics_updating(Some((None, "Updating analytics".into())));
    for request in page.requests(&paused) {
        let stale = updating.contains(&request.source);
        page.deliver(if stale { Delivery { request, found: Found::NotUpToDate("stale names".into()) } } else { exact(&request) });
    }
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*page.panel_of::<widget_table::TableFamily>(0).expect("a table").body(), Body::UpdatingAnalytics { progress: None, reason: "Updating analytics".into(), quiet: false }, "rows whose names are being rebuilt wait with the rest of the page, never drawn with every name missing");

    page.set_analytics_updating(None);
    assert!(page.retry_not_up_to_date());
    assert!(!exact_everywhere(&mut page, &paused).is_empty());
    page.update(&kit.cx(), &paused, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*page.panel_of::<widget_table::TableFamily>(0).expect("a table").body(), Body::Picture, "and once its names are read, the table draws");
}

#[test]
fn a_widget_whose_projection_is_slower_than_the_hours_keeps_drawing_the_newest_one_landed_while_playing_and_after_a_pause() {
    crate::install();
    widget_frame::install();
    type Queue = Arc<std::sync::Mutex<Vec<Box<dyn FnOnce() + Send>>>>;
    let kit = Kit::new();
    let queue: Queue = Arc::default();
    let held = Arc::clone(&queue);
    let mut page = counted_page(3, 0);
    page.set_spawn(Some(Arc::new(move |job| held.lock().unwrap().push(job))));
    page.set_budget(0);
    let run_all = |queue: &Queue| {
        let jobs: Vec<_> = std::mem::take(&mut *queue.lock().unwrap());
        for job in jobs {
            job();
        }
    };
    let mut frames = 0u64;
    let mut frame = |page: &mut Page, at: &Clock| {
        for request in page.requests(at) {
            page.deliver(Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(army_parts(request.hour)) } });
        }
        page.update(&kit.cx(), at, 1.0 / 60.0, Fades::NONE, |_, _| {});
        frames += 1;
        if frames % 6 == 0 {
            run_all(&queue);
        }
    };
    let speed = 24.0;
    let mut position = 700.0;
    let shown = |page: &Page| (0..3).map(|at| match page.hosted(at).shown() { Some(dashboard_engine::Shown::Hour(hour)) => hour, _ => i32::MIN }).collect::<Vec<_>>();
    let mut play = |page: &mut Page, position: &mut f64, count: usize, playing: bool| {
        let mut seen: Vec<Vec<i32>> = Vec::new();
        for _ in 0..count {
            frame(page, &clock(*position, if playing { speed } else { 0.0 }, playing, 0));
            if playing {
                *position += speed / 60.0;
            }
            seen.push(shown(page));
        }
        seen
    };
    let warm = play(&mut page, &mut position, 60, true);
    let playing = play(&mut page, &mut position, 120, true);
    for at in 0..3 {
        let first = playing.first().map_or(i32::MIN, |s| s[at]);
        let last = playing.last().map_or(i32::MIN, |s| s[at]);
        assert!(last - first >= 24, "widget {at} keeps drawing newer hours while its projections land six frames late: {first} to {last} over two seconds at {speed} h/s (warm {:?})", warm.last());
        assert!(playing.iter().all(|s| page.hosted(at).body() == &Body::Picture && s[at] != i32::MIN), "widget {at} never leaves its picture while playing, now {:?}", page.hosted(at).body());
    }
    play(&mut page, &mut position, 30, false);
    let resumed = play(&mut page, &mut position, 120, true);
    for at in 0..3 {
        let (first, last) = (resumed[0][at], resumed[resumed.len() - 1][at]);
        assert!(last - first >= 24, "widget {at} follows the hour after playing on: {first} to {last}");
        assert_eq!(page.hosted(at).body(), &Body::Picture, "widget {at} shows a picture after playing on, never held");
    }
}

#[test]
fn deferred_widgets_restore_their_retained_picture_after_gpu_reset_during_playback() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let placements: Vec<_> = (0..20)
        .map(|i| {
            let mut p = placement("army-size", "race", rect);
            p.key = 100 + i as u64;
            p
        })
        .collect();
    let mut page = Page::new(placements, timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let pool = dashboard_engine::Pool { text: &kit.text, art: &widget_core::NoArt };

    let start = clock(100.0, 24.0, true, 1);
    for request in page.requests(&start) {
        let shows = request.hour;
        page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
    }
    page.update_on(&kit.cx(), pool, &start, 1.0 / 60.0, Fades::NONE, |_| true, |_, _| {});
    assert!((0..20).all(|i| !page.hosted(i).scene().is_unsent() && page.hosted(i).scene().mark_count() > 0));

    page.reset_gpu();
    assert!((0..20).all(|i| page.hosted(i).scene().is_unsent()));

    let next = clock(101.0, 24.0, true, 1);
    for request in page.requests(&next) {
        let shows = request.hour;
        page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
    }
    page.set_budget(0);
    let mut patched = vec![0usize; 20];
    let stats = page.update_on(&kit.cx(), pool, &next, 1.0 / 60.0, Fades::NONE, |_| true, |i, patch| {
        patched[i] += patch.bytes();
    });
    assert!(stats.deferred > 0, "zero budget defers heavy playback updates");
    assert!(patched.iter().all(|&bytes| bytes > 0), "every previously visible widget restores its scene on GPU replacement: {patched:?}");
    assert!((0..20).all(|i| !page.hosted(i).scene().is_unsent()), "every restored widget clears its unsent flag");

    let light_tokens = Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE);
    let light_cx = Ctx::new(&light_tokens, &kit.styles, &kit.text, 1);
    let restyle = clock(102.0, 24.0, true, 1);
    for request in page.requests(&restyle) {
        let shows = request.hour;
        page.deliver(Delivery { request, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(swapping(shows)) } });
    }
    let mut restyle_patched = vec![0usize; 20];
    let stats = page.update_on(&light_cx, pool, &restyle, 1.0 / 60.0, Fades::NONE, |_| true, |i, patch| {
        restyle_patched[i] += patch.bytes();
    });
    assert_eq!(stats.admitted, 1, "restyle respects the finite playback budget instead of admitting every heavy widget");
    assert_eq!(stats.deferred, 19, "remaining heavy widgets stay deferred for their data turn");
    assert!(restyle_patched.iter().all(|&bytes| bytes > 0), "every deferred widget repaints its held model in the new style: {restyle_patched:?}");

    let mut follow_patched = vec![0usize; 20];
    let follow = page.update_on(&light_cx, pool, &restyle, 1.0 / 60.0, Fades::NONE, |_| true, |i, patch| {
        follow_patched[i] += patch.bytes();
    });
    assert_eq!(follow.admitted, 1);
    assert_eq!(follow.deferred, 18);
    assert_eq!(follow_patched.iter().filter(|&&bytes| bytes == 0).count(), 18, "already-restyled deferred widgets stay quiet on the following frame: {follow_patched:?}");
}

#[test]
fn quiet_playback_hours_trigger_zero_widget_rebuilds_or_patch_bytes() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let rect = Rect::new(0.0, 0.0, 480.0, 300.0);
    let placements: Vec<_> = (0..6)
        .map(|i| {
            let mut p = placement("army-size", "race", rect);
            p.key = 700 + i as u64;
            p
        })
        .collect();
    let mut page = Page::new(placements, timeline::Span::new(0, 5_000).unwrap()).unwrap();
    let pool = dashboard_engine::Pool { text: &kit.text, art: &widget_core::NoArt };

    let shared = state(100);
    let deliver_shared = |page: &mut Page, at: &Clock| {
        for request in page.requests(at) {
            let shows = request.hour;
            page.deliver(Delivery {
                request,
                found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(Arc::clone(&shared)) },
            });
        }
    };

    let c0 = clock(100.0, 24.0, true, 1);
    deliver_shared(&mut page, &c0);
    let init = page.update_on(&kit.cx(), pool, &c0, 1.0 / 60.0, Fades::NONE, |_| true, |_, _| {});
    assert_eq!(init.models, 6, "initial frame builds every widget once");

    for step in 1..=6 {
        let c = clock(100.0 + f64::from(step), 24.0, true, 1);
        deliver_shared(&mut page, &c);
        let mut patched_bytes = 0usize;
        let stats = page.update_on(&kit.cx(), pool, &c, 1.0 / 60.0, Fades::NONE, |_| true, |_, patch| {
            patched_bytes += patch.bytes();
        });
        assert_eq!(stats.rebuilt, 0, "quiet hour +{step}: zero widget scene rebuilds");
        assert_eq!(stats.models, 0, "quiet hour +{step}: zero models built");
        assert_eq!(stats.projections, 0, "quiet hour +{step}: zero projections");
        assert_eq!(stats.rows_projected, 0, "quiet hour +{step}: zero rows projected");
        assert_eq!(patched_bytes, 0, "quiet hour +{step}: zero patch bytes emitted");
    }
}

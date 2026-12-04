use std::sync::Arc;

use dataset::{Instance, State, catalogue};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::{Quality, Span};
use views::OptionValue;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Fixed, Reason, TextValue, Value};

use crate::cadence::Clock;
use crate::core::{Content, Delivery, Engine, Found, Progress, Request};
use crate::page::{Page, Placement};
use crate::store::{Read, Store};

fn clock(position: f64, speed: f64, playing: bool, generation: u64) -> Clock {
    Clock { position, speed, frame_rate: 60.0, playing, generation }
}

fn army() -> Instance {
    catalogue::ARMY.instance(catalogue::ARMY.defaults())
}

fn state(hour: i32) -> Arc<State> {
    let mut table = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("manpower", "Fielded manpower")]);
    for (i, tag) in ["AAA", "BBB"].into_iter().enumerate() {
        let value = Value::known(Fixed::from(i64::from(hour % 97) + i as i64 * 10));
        let name = TextValue::from_option(Some(tag), Reason::new("no name").unwrap());
        table.push(RowKey::from(tag), vec![Cell::Text(name), Cell::Paint(Paint::Series(i as u8)), Cell::Empty, Cell::Value(value.clone()), Cell::Value(value)]).unwrap();
    }
    Arc::new(State::new(table))
}

fn exact(request: &Request) -> Delivery {
    Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(state(request.hour)) } }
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

fn race_page() -> Page {
    let race = ::catalogue::view("army-size", "race").unwrap();
    Page::new(vec![Placement { key: 0, view: race, options: race.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 480.0, 300.0) }], timeline::Span::new(0, 1_000_000).unwrap()).unwrap()
}

struct Scripted<F: FnMut(&Request) -> Found> {
    answer: F,
    reads: usize,
}

impl<F: FnMut(&Request) -> Found> Read for Scripted<F> {
    fn read(&mut self, _: &Instance, request: &Request) -> Delivery {
        self.reads += 1;
        Delivery { request: request.clone(), found: (self.answer)(request) }
    }

    fn progress(&mut self, _: &Instance) -> Progress {
        Progress::default()
    }
}

#[test]
fn item_1_a_reading_frame_asks_for_the_clock_hour_and_frames_between_keep_its_picture() {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let requests = engine.frame(&clock(120.5, 240.0, true, 0)).requests;
    assert_eq!(requests.iter().map(|r| r.hour).collect::<Vec<_>>(), [120], "the stride decides when to read, not which hour");
    engine.deliver(exact(&requests[0]));
    let shown = engine.decide(source, true);
    assert_eq!((shown.body, shown.hour), (Body::Picture, 120));
    assert!(engine.frame(&clock(121.5, 240.0, true, 0)).requests.is_empty(), "a frame inside the same stride reads nothing");
    let between = engine.decide(source, true);
    assert_eq!((between.body, between.hour), (Body::Picture, 120), "the stride's reading is its picture until the next stride");
    let first = engine.frame(&clock(61_000_011.2, 240.0, true, 1)).requests;
    assert_eq!(first.iter().map(|r| r.hour).collect::<Vec<_>>(), [61_000_011], "never an hour before the clock, so never before the branch");
}

#[test]
fn item_2_a_slow_clock_reads_each_new_hour_once_and_promotes_the_next_reading() {
    let mut engine = Engine::new();
    engine.source(army(), None);
    let mut requests = 0;
    for position in [100.0, 100.5, 101.0, 101.5, 102.0, 102.5] {
        let asked = engine.frame(&clock(position, 30.0, true, 0)).requests;
        requests += asked.len();
        for r in &asked {
            engine.deliver(exact(r));
        }
    }
    assert_eq!(requests, 4, "hours 100, 101 and 102 plus the first next reading");
}

#[test]
fn item_3_a_paused_widget_reads_again_when_the_store_reports_new_coverage() {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let paused = clock(500.0, 0.0, false, 0);
    let first = engine.frame(&paused).requests.remove(0);
    engine.deliver(Delivery { request: first, found: Found::Nothing });
    engine.set_progress(&engine.instance(source).clone(), Progress { hours_baked: 0, hours: 10, days_baked: 5, days: 10, revision: 0 });
    let again = engine.frame(&paused).requests;
    assert_eq!(again.len(), 1, "a waiting widget asks again once coverage grows");
    engine.deliver(Delivery { request: again[0].clone(), found: Found::Reading { shows: 479, quality: Quality::Coarse, content: Content::Table(state(479)) } });
    engine.set_progress(&engine.instance(source).clone(), Progress { hours_baked: 10, hours: 10, days_baked: 10, days: 10, revision: 0 });
    let exact_now = engine.frame(&paused).requests;
    assert_eq!(exact_now.len(), 1, "a coarse reading is not final either");
    engine.deliver(exact(&exact_now[0]));
    engine.set_progress(&engine.instance(source).clone(), Progress { hours_baked: 10, hours: 10, days_baked: 10, days: 10, revision: 0 });
    assert!(engine.frame(&paused).requests.is_empty(), "unchanged progress does not ask again");
    engine.set_progress(&engine.instance(source).clone(), Progress { hours_baked: 9, hours: 10, days_baked: 10, days: 10, revision: 0 });
    assert_eq!(engine.frame(&paused).requests.len(), 1, "a changed revision asks again even after an exact reading");
}

#[test]
fn item_4_after_a_seek_the_old_picture_is_held_with_its_hour_never_drawn_as_current() {
    let kit = Kit::new();
    let mut page = race_page();
    let mut store = Scripted { answer: |r: &Request| if r.hour == 700 { Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(state(700)) } } else { Found::Nothing }, reads: 0 };
    let shown = clock(700.0, 0.0, false, 0);
    page.read(&mut store, &shown);
    page.update(&kit.cx(), &shown, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*page.panel(0).body(), Body::Picture);
    let sought = clock(100.0, 0.0, false, 1);
    page.read(&mut store, &sought);
    page.update(&kit.cx(), &sought, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*page.panel(0).body(), Body::Held { since: 700 }, "the old picture is labelled with its own hour");
    let mut fresh = race_page();
    fresh.read(&mut store, &sought);
    fresh.update(&kit.cx(), &sought, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*fresh.panel(0).body(), Body::Waiting);
    assert!(fresh.panel(0).model().is_none(), "nothing to hold: waiting with no picture");
}

#[test]
fn item_5_not_recorded_is_said_only_of_an_exact_reading_for_the_asked_hour() {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let request = engine.frame(&clock(48.0, 0.0, false, 0)).requests.remove(0);
    let refused = Arc::new(State::with_missing(Table::default(), "not recorded at hour 47"));
    engine.deliver(Delivery { request, found: Found::Reading { shows: 47, quality: Quality::Coarse, content: Content::Table(refused) } });
    let decision = engine.decide(source, false);
    assert!(!matches!(decision.body, Body::NotRecorded { .. }), "hour 48 is not known to be unrecorded: {:?}", decision.body);
}

#[test]
fn item_6_an_hour_outside_the_branch_is_outside_the_recording() {
    let dir = std::env::temp_dir().join(format!("engine-outside-{}", std::process::id()));
    let cache = timeline::Cache::new(&dir, u64::MAX).unwrap();
    let recording = dataset::Recording { identity: vec![1, 2, 3], branch: 1, segments: vec![(1, 1_000, 4_999)], content: None };
    let mut store = Store::new(cache, recording, Span::new(1_000, 4_999).unwrap(), crate::stream_tests::registered);
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let request = engine.frame(&clock(5_000.0, 0.0, false, 0)).requests.remove(0);
    let delivery = store.read(engine.instance(source), &request);
    assert!(!matches!(delivery.found, Found::Nothing), "outside is not 'nothing baked yet'");
    engine.deliver(delivery);
    assert!(matches!(engine.decide(source, false).body, Body::OutsideRecording { .. }), "{:?}", engine.decide(source, false).body);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn item_7_a_reused_state_is_stamped_with_the_hour_it_is_shown_for() {
    let kit = Kit::new();
    let mut page = race_page();
    let shared = state(700);
    let held = Arc::clone(&shared);
    let mut store = Scripted { answer: move |r: &Request| Found::Reading { shows: r.hour, quality: Quality::Exact, content: Content::Table(Arc::clone(&held)) }, reads: 0 };
    let mut first = None;
    let mut retimes = 0;
    for hour in 700..=704 {
        let c = clock(f64::from(hour), 0.0, false, 0);
        page.read(&mut store, &c);
        let stats = page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
        retimes += stats.retimes;
        assert_eq!(stats.rebuilt, usize::from(hour == 700), "only the first hour of one reading rebuilds");
        let model = page.panel(0).model().expect("a picture");
        assert_eq!(model.hour, hour);
        let rows = first.get_or_insert_with(|| model.rows.clone());
        assert_eq!(&model.rows, rows, "a restamped model keeps the rows it was projected with");
        let list = page.panel(0).semantics().into_iter().find(|n| n.role == scene_marks::Role::List).expect("a list node");
        assert_eq!(list.hour, Some(hour), "the list node speaks the hour shown");
    }
    assert_eq!(retimes, 4, "each later hour of one reading moves only the stamp");
}

fn factories(tags: &[&str]) -> Arc<State> {
    let mut columns = vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art")];
    for g in ["military", "naval", "civilian", "all"] {
        columns.push(Column::new(format!("{g}.available"), g));
    }
    let mut table = Table::new(columns);
    for tag in tags {
        let mut cells = vec![Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap())), Cell::Paint(Paint::Series(0)), Cell::Empty];
        cells.extend((1..=4).map(|v| Cell::Value(Value::known(Fixed::from(v)))));
        table.push(RowKey::from(*tag), cells).unwrap();
    }
    Arc::new(State::new(table))
}

#[test]
fn item_8_a_projection_error_lasts_while_its_inputs_do_and_clears_the_picture() {
    let kit = Kit::new();
    let view = ::catalogue::view("factories", "country").unwrap();
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("BBB"))))]).unwrap();
    let mut page = Page::new(vec![Placement { key: 0, view, options, rect: Rect::new(0.0, 0.0, 480.0, 300.0) }], timeline::Span::new(0, 1_000_000).unwrap()).unwrap();
    let with = factories(&["AAA", "BBB"]);
    let without = factories(&["AAA"]);
    let mut answers = vec![Arc::clone(&without), Arc::clone(&without), with].into_iter();
    let mut store = Scripted { answer: move |r: &Request| Found::Reading { shows: r.hour, quality: Quality::Exact, content: Content::Table(answers.next().unwrap()) }, reads: 0 };
    let first = clock(10.0, 0.0, false, 0);
    page.read(&mut store, &first);
    page.update(&kit.cx(), &first, 0.0, Fades::NONE, |_, _| {});
    assert!(matches!(page.panel(0).body(), Body::NotRecorded { .. }));
    let second = clock(11.0, 0.0, false, 0);
    page.read(&mut store, &second);
    page.update(&kit.cx(), &second, 0.0, Fades::NONE, |_, _| {});
    assert!(matches!(page.panel(0).body(), Body::NotRecorded { .. }), "the same failing inputs still fail: {:?}", page.panel(0).body());
    assert!(page.panel(0).model().is_none());
}

#[test]
fn item_8_a_dataset_refusal_is_shown_as_itself() {
    let kit = Kit::new();
    let mut page = race_page();
    let refused = Arc::new(State::with_missing(Table::default(), "Army totals are not recorded"));
    let mut store = Scripted { answer: move |r: &Request| Found::Reading { shows: r.hour, quality: Quality::Exact, content: Content::Table(Arc::clone(&refused)) }, reads: 0 };
    let c = clock(10.0, 0.0, false, 0);
    page.read(&mut store, &c);
    page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
    assert!(matches!(&page.panel(0).body(), Body::NotRecorded { reason: Some(r), .. } if r.contains("Army totals")), "{:?}", page.panel(0).body());
}

#[test]
fn item_9_an_ordinary_frame_never_calibrates_the_bench_clock() {
    let kit = Kit::new();
    let mut page = race_page();
    let mut store = Scripted { answer: |r: &Request| Found::Reading { shows: r.hour, quality: Quality::Exact, content: Content::Table(state(r.hour)) }, reads: 0 };
    let c = clock(10.0, 0.0, false, 0);
    let before = platform::meter::thread_cpu_ns();
    page.read(&mut store, &c);
    page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
    let spent = platform::meter::thread_cpu_ns().saturating_sub(before);
    assert!(spent < 250_000_000, "an ordinary frame spent {spent} ns, as long as the bench clock's old calibration");
}

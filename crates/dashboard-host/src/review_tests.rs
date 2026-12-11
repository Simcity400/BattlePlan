use crate::tests::PageExt;
use std::sync::Arc;

use dataset::{Instance, State, catalogue};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::Quality;
use views::OptionValue;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Fixed, Reason, TextValue, Value};

use dashboard_engine::cadence::Clock;
use dashboard_engine::core::{Content, Delivery, Engine, Found, Request};
use dashboard_engine::page::{Page, Placement};
use dashboard_engine::store::Read;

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
    let race = crate::tests::view("army-size", "race");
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

}

#[test]
fn item_1_a_reading_frame_asks_for_the_clock_hour_and_frames_between_keep_its_picture() {
    crate::install();
    widget_frame::install();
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
    crate::install();
    widget_frame::install();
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
fn item_4_after_a_seek_the_old_picture_is_held_with_its_hour_never_drawn_as_current() {
    crate::install();
    widget_frame::install();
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
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let request = engine.frame(&clock(48.0, 0.0, false, 0)).requests.remove(0);
    let refused = Arc::new(State::with_missing(Table::default(), "not recorded at hour 47"));
    engine.deliver(Delivery { request, found: Found::Reading { shows: 47, quality: Quality::Coarse, content: Content::Table(refused) } });
    let decision = engine.decide(source, false);
    assert!(!matches!(decision.body, Body::NotRecorded { .. }), "hour 48 is not known to be unrecorded: {:?}", decision.body);
}

#[test]
fn item_7_a_reused_state_is_stamped_with_the_hour_it_is_shown_for() {
    crate::install();
    widget_frame::install();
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
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let view = crate::tests::view("factories", "country");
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
fn a_view_that_cannot_draw_says_why_in_its_own_kind_and_only_a_missing_reading_reads_not_recorded() {
    use views::{Ask, Blocked};
    use widget_core::body::{Action, BodyKind, Pick, Subject};
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let base = crate::tests::view("factories", "country");
    let cases: [(views::PerHour<widget_models::table::TableModel>, BodyKind, &str, Option<&str>); 5] = [
        (|_, _, _, _, _| Err(Blocked::Choose(Ask::titled("No Columns Chosen").offering(Action::Pick(Pick::toggle("showFactories", true, "Show Factories"))))), BodyKind::Choose, "No Columns Chosen", Some("Show Factories")),
        (|_, _, _, _, _| Err(Blocked::Gone(Ask::titled("Chosen War Not Found").because("The chosen war is not in this recording at this hour.").offering(Action::Choose("Choose A War")))), BodyKind::Gone, "Chosen War Not Found", Some("Choose A War")),
        (|_, _, _, _, _| Err(Blocked::NoMatch(Ask::titled("No Matching Battles").offering(Action::Pick(Pick::every("country", "Clear Filter"))))), BodyKind::NoMatch, "No Matching Battles", Some("Clear Filter")),
        (|_, _, _, _, _| Err(Blocked::NotHere(Ask::titled("No Faction").because("Not in a faction at this date.").offering(Action::Choose("Choose A Faction")))), BodyKind::NotHere, "No Faction", Some("Choose A Faction")),
        (|_, _, _, _, _| Err(Blocked::not_recorded("Factories were not recorded at this hour")), BodyKind::NotRecorded, "Not Recorded", None),
    ];
    let subject = Subject { subject: "factories".to_owned(), things: "factories".to_owned(), loading_label: None, pinned: false };
    for (program, kind, title, control) in cases {
        let view: &'static views::View = Box::leak(Box::new(views::View { family: views::Family::Table, program: views::Program::Table(program), ..*base }));
        let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("BBB"))))]).unwrap();
        let mut page = Page::new(vec![Placement { key: 0, view, options, rect: Rect::new(0.0, 0.0, 480.0, 300.0) }], timeline::Span::new(0, 1_000_000).unwrap()).unwrap();
        let held = factories(&["AAA", "BBB"]);
        let mut store = Scripted { answer: move |r: &Request| Found::Reading { shows: r.hour, quality: Quality::Exact, content: Content::Table(Arc::clone(&held)) }, reads: 0 };
        let c = clock(10.0, 0.0, false, 0);
        page.read(&mut store, &c);
        page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
        let body = page.hosted(0).body();
        assert_eq!(body.kind(), kind, "{body:?}");
        let said = body.text(&subject);
        assert_eq!(said.title.as_deref(), Some(title), "the state is named for what blocks it: {body:?}");
        assert_eq!(said.actions.iter().map(Action::label).collect::<Vec<_>>(), control.into_iter().collect::<Vec<_>>(), "with its one control, or none for a missing reading");
        assert_eq!(kind == BodyKind::NotRecorded, matches!(body, Body::NotRecorded { .. }), "only a reading the recording lacks is shown as Not Recorded");
    }
}

#[test]
fn item_8_a_dataset_refusal_is_shown_as_itself() {
    crate::install();
    widget_frame::install();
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
    crate::install();
    widget_frame::install();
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

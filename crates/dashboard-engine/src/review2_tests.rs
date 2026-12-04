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
use crate::store::Read;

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

fn exact(request: &Request) -> Delivery {
    Delivery { request: request.clone(), found: Found::Reading { shows: request.hour, quality: Quality::Exact, content: Content::Table(state(request.hour)) } }
}

fn coarse(request: &Request, shows: i32) -> Delivery {
    Delivery { request: request.clone(), found: Found::Reading { shows, quality: Quality::Coarse, content: Content::Table(state(shows)) } }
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

    fn fades(&self) -> Fades {
        Fades { enter: self.tokens.motion.enter.seconds(), exit: self.tokens.motion.exit.seconds() }
    }
}

struct Scripted<F: FnMut(&Request) -> Found> {
    answer: F,
}

impl<F: FnMut(&Request) -> Found> Read for Scripted<F> {
    fn read(&mut self, _: &Instance, request: &Request) -> Delivery {
        Delivery { request: request.clone(), found: (self.answer)(request) }
    }

    fn progress(&mut self, _: &Instance) -> Progress {
        Progress::default()
    }
}

fn race_page() -> Page {
    let race = ::catalogue::view("army-size", "race").unwrap();
    Page::new(vec![Placement { key: 0, view: race, options: race.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 480.0, 300.0) }], timeline::Span::new(0, 1_000_000).unwrap()).unwrap()
}

#[test]
fn item_3_coverage_that_grows_while_a_read_is_outstanding_retries_it_once() {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let paused = clock(500.0, 0.0, false, 0);
    let first = engine.frame(&paused).requests.remove(0);
    engine.set_progress(&engine.instance(source).clone(), Progress { hours_baked: 10, hours: 10, days_baked: 10, days: 10, revision: 0 });
    engine.deliver(Delivery { request: first, found: Found::Nothing });
    let again = engine.frame(&paused).requests;
    assert_eq!(again.len(), 1, "the answer predates the final coverage, so it is asked once more");
    engine.deliver(Delivery { request: again[0].clone(), found: Found::Nothing });
    assert!(engine.frame(&paused).requests.is_empty(), "the retry is once, not for ever");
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
fn item_4_a_held_state_that_cannot_be_projected_waits_instead_of_claiming_not_recorded() {
    let kit = Kit::new();
    let view = ::catalogue::view("factories", "country").unwrap();
    let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("BBB"))))]).unwrap();
    let mut page = Page::new(vec![Placement { key: 0, view, options, rect: Rect::new(0.0, 0.0, 480.0, 300.0) }], timeline::Span::new(0, 1_000_000).unwrap()).unwrap();
    let without = factories(&["AAA"]);
    let mut store = Scripted { answer: move |_: &Request| Found::Reading { shows: 47, quality: Quality::Coarse, content: Content::Table(Arc::clone(&without)) } };
    let c = clock(48.0, 0.0, false, 0);
    page.read(&mut store, &c);
    page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
    assert_eq!(*page.panel(0).body(), Body::Waiting, "hour 48 is not known to be unrecorded");
    assert!(page.panel(0).model().is_none());
}

#[test]
fn item_5_a_seek_is_a_cut_even_with_an_interactive_callers_fades() {
    let kit = Kit::new();
    let refused = Arc::new(State::with_missing(Table::default(), "Army totals are not recorded"));
    let held = Arc::clone(&refused);
    let answer = move |r: &Request| if r.hour == 700 { Found::Reading { shows: 700, quality: Quality::Exact, content: Content::Table(state(700)) } } else { Found::Reading { shows: r.hour, quality: Quality::Exact, content: Content::Table(Arc::clone(&held)) } };
    let mut page = race_page();
    let mut store = Scripted { answer: answer.clone() };
    for (hour, generation) in [(700.0, 0), (700.5, 0), (100.0, 1)] {
        let c = clock(hour, 30.0, true, generation);
        page.read(&mut store, &c);
        page.update(&kit.cx(), &c, 1.0 / 60.0, kit.fades(), |_, _| {});
    }
    let mut fresh = race_page();
    let mut other = Scripted { answer };
    let c = clock(100.0, 30.0, true, 1);
    fresh.read(&mut other, &c);
    fresh.update(&kit.cx(), &c, 1.0 / 60.0, kit.fades(), |_, _| {});
    assert!(matches!(page.panel(0).body(), Body::NotRecorded { .. }));
    assert_eq!(page.panel(0).scene().draw_list().len(), fresh.panel(0).scene().draw_list().len(), "the old rows are still fading out over the refusal");
}

#[test]
fn item_7_the_last_hour_of_a_branch_is_read_and_shown_as_current() {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    engine.set_extent(Span::new(0, 121).unwrap());
    let first = engine.frame(&clock(120.0, 240.0, true, 0)).requests;
    assert_eq!(first.iter().map(|r| r.hour).collect::<Vec<_>>(), [120]);
    engine.deliver(exact(&first[0]));
    let last = engine.frame(&clock(121.0, 240.0, true, 0)).requests;
    assert_eq!(last.iter().map(|r| r.hour).collect::<Vec<_>>(), [121], "a clock clamped at the end is stopped, so its hour is read");
    engine.deliver(exact(&last[0]));
    assert!(engine.frame(&clock(121.0, 240.0, true, 0)).requests.is_empty());
    let shown = engine.decide(source, true);
    assert_eq!((shown.body, shown.hour), (Body::Picture, 121));
}

#[test]
fn item_7_a_page_opened_on_a_branch_reads_its_last_hour_and_shows_it_as_current() {
    let kit = Kit::new();
    let race = ::catalogue::view("army-size", "race").unwrap();
    let placement = Placement { key: 0, view: race, options: race.options(Vec::new()).unwrap(), rect: Rect::new(0.0, 0.0, 480.0, 300.0) };
    let mut page = Page::new(vec![placement], Span::new(0, 121).unwrap()).unwrap();
    let mut store = Scripted { answer: |r: &Request| Found::Reading { shows: r.hour, quality: Quality::Exact, content: Content::Table(state(r.hour)) } };
    for position in [120.0, 121.0, 121.0] {
        let c = clock(position, 240.0, true, 0);
        page.read(&mut store, &c);
        page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
    }
    assert_eq!(*page.panel(0).body(), Body::Picture, "the last hour is current, not held");
    assert_eq!(page.panel(0).model().map(|m| m.hour), Some(121));
}

#[test]
fn item_8_outside_the_recording_stays_final_beside_an_older_held_reading() {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let first = engine.frame(&clock(700.0, 0.0, false, 0)).requests.remove(0);
    engine.deliver(exact(&first));
    let outside = engine.frame(&clock(9_000.0, 0.0, false, 1)).requests.remove(0);
    engine.deliver(Delivery { request: outside, found: Found::Outside });
    assert!(engine.frame(&clock(9_000.0, 0.0, false, 1)).requests.is_empty(), "unchanged progress keeps the delivered outside verdict beside the older held reading");
    engine.set_progress(&engine.instance(source).clone(), Progress { hours_baked: 5, hours: 10, days_baked: 10, days: 10, revision: 0 });
    assert_eq!(engine.frame(&clock(9_000.0, 0.0, false, 1)).requests.len(), 1, "a changed revision asks again, since no answer is final");
}

#[test]
fn item_9_a_coarse_next_reading_is_promoted_with_its_quality_not_fetched_again() {
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let asked = engine.frame(&clock(100.0, 30.0, true, 0)).requests;
    for r in &asked {
        if r.hour == 100 { engine.deliver(exact(r)); } else { engine.deliver(coarse(r, 95)); }
    }
    let at_101 = engine.frame(&clock(101.0, 30.0, true, 0)).requests;
    assert!(at_101.iter().all(|r| r.hour == 102), "{at_101:?}");
    assert_eq!(engine.decide(source, true).body, Body::Held { since: 100 }, "an older lookahead never jumps the widget back (R3-7)");
}

#[test]
fn item_9_a_pause_drops_the_prefetched_next_reading_and_resuming_asks_it_again() {
    let mut engine = Engine::new();
    engine.source(army(), None);
    for r in engine.frame(&clock(100.0, 30.0, true, 0)).requests {
        engine.deliver(exact(&r));
    }
    assert!(engine.frame(&clock(100.5, 0.0, false, 0)).requests.is_empty());
    let resumed = engine.frame(&clock(101.0, 30.0, true, 0)).requests;
    assert_eq!(resumed.iter().map(|r| r.hour).collect::<Vec<_>>(), [101, 102], "nothing ahead of a paused clock is kept");
}

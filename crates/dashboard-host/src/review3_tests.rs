use crate::tests::PageExt;
use std::sync::Arc;

use dataset::{Instance, State, catalogue};
use scene_marks::{Fades, Rect};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use timeline::{Quality, Span};
use views::{Family, OptionValue, Program, Read, View};
use widget_bars::{BarsBuilder, BarsModel, Who};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::testing::MonoMeasure;
use widget_core::{Body, Ctx, Fixed, Format, Reason, TextValue, TimeChip, Value};

use dashboard_engine::cadence::{Clock, cadence, on_grid};
use dashboard_engine::core::{Content, Delivery, Engine, Found, Request};
use dashboard_engine::page::{Page, Placement};

fn clock(position: f64, speed: f64, playing: bool, generation: u64) -> Clock {
    Clock { position, speed, frame_rate: 60.0, playing, generation }
}

fn army() -> Instance {
    catalogue::ARMY.instance(catalogue::ARMY.defaults())
}

fn hours(requests: &[Request]) -> Vec<i32> {
    requests.iter().map(|r| r.hour).collect()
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

fn refused() -> Arc<State> {
    Arc::new(State::with_missing(Table::default(), "Army totals are not recorded"))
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

    fn fades(&self) -> Fades {
        Fades { enter: self.tokens.motion.enter.seconds(), exit: self.tokens.motion.exit.seconds() }
    }
}

fn page_of(view: &'static View, options: views::Options) -> Page {
    Page::new(vec![Placement { key: 0, view, options, rect: Rect::new(0.0, 0.0, 480.0, 300.0) }], Span::new(0, 1_000_000).unwrap()).unwrap()
}

fn race_page() -> Page {
    let race = crate::tests::view("army-size", "race");
    page_of(race, race.options(Vec::new()).unwrap())
}

#[test]
fn r3_1_a_seek_into_a_late_refusal_fades_the_old_rows_out_like_playback() {
    crate::install();
    widget_frame::install();
    for playing in [true, false] {
        let kit = Kit::new();
        let speed = if playing { 30.0 } else { 0.0 };
        let dt = 1.0 / 60.0;
        let mut page = race_page();
        for position in [700.0, 700.2] {
            let c = clock(position, speed, playing, 0);
            for r in page.requests(&c) {
                page.deliver(exact(&r));
            }
            page.update(&kit.cx(), &c, dt, kit.fades(), |_, _| {});
        }
        let mut late = Vec::new();
        for position in [100.0, 100.2, 100.4] {
            let c = clock(position, speed, playing, 1);
            late.extend(page.requests(&c));
            page.update(&kit.cx(), &c, dt, kit.fades(), |_, _| {});
        }
        let c = clock(100.4, speed, playing, 1);
        for r in late {
            let shows = r.hour;
            page.deliver(Delivery { request: r, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(refused()) } });
        }
        page.update(&kit.cx(), &c, dt, kit.fades(), |_, _| {});
        let mut fresh = race_page();
        for r in fresh.requests(&c) {
            let shows = r.hour;
            fresh.deliver(Delivery { request: r, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(refused()) } });
        }
        fresh.update(&kit.cx(), &c, dt, kit.fades(), |_, _| {});
        assert!(matches!(page.panel(0).body(), Body::NotRecorded { .. }), "playing {playing}: {:?}", page.panel(0).body());
        let clean = fresh.panel(0).scene().draw_list().len();
        assert!(page.panel(0).scene().draw_list().len() > clean, "playing {playing}: a picture that knows its hour settles into the new generation, so the old rows fade over the refusal");
        let mut waited = 0.0;
        while waited <= kit.fades().exit + dt {
            page.update(&kit.cx(), &c, dt, kit.fades(), |_, _| {});
            waited += dt;
        }
        assert_eq!(page.panel(0).scene().draw_list().len(), clean, "playing {playing}: once the fade has run the refusal stands alone");
    }
}

#[test]
fn r3_2_a_lookahead_still_outstanding_is_the_current_request_when_the_clock_gets_there() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let first = engine.frame(&clock(100.0, 30.0, true, 0)).requests;
    assert_eq!(hours(&first), [100, 101]);
    engine.deliver(exact(&first[0]));
    let at_101 = engine.frame(&clock(101.0, 30.0, true, 0)).requests;
    assert!(!hours(&at_101).contains(&101), "101 is asked twice: {:?}", hours(&at_101));
    assert!(engine.deliver(exact(&first[1])).accepted(), "the lookahead's answer is dropped");
    let shown = engine.decide(source, true);
    assert_eq!((shown.body, shown.hour), (Body::Picture, 101));
}

#[test]
fn r3_3_a_request_replaced_by_a_seek_takes_nothing_from_the_one_it_replaces() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    engine.source(army(), None);
    engine.frame(&clock(500.0, 0.0, false, 0));
    let sought = engine.frame(&clock(600.0, 0.0, false, 1)).requests;
    assert_eq!(hours(&sought), [600]);
    engine.deliver(Delivery { request: sought[0].clone(), found: Found::Nothing });
    assert!(engine.frame(&clock(600.0, 0.0, false, 1)).requests.is_empty(), "coverage has not moved since 600 was asked, so it is not asked again");
}

#[test]
fn r3_5_at_fast_playback_with_slow_answers_the_engine_learns_how_late_and_asks_ahead_instead_of_freezing() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    let early = engine.frame(&clock(100.0, 1_440.0, true, 0)).requests;
    engine.presented();
    let later = engine.frame(&clock(124.0, 1_440.0, true, 0)).requests;
    engine.presented();
    assert_eq!((hours(&early), hours(&later)), (vec![100], vec![124, 143, 167]), "a request the clock outran was late by more than it waited, so the windows that lateness covers are asked ahead");
    assert!(!engine.deliver(exact(&early[0])).accepted(), "an answer for a window the clock has left is stale");
    assert!(engine.deliver(exact(&later[1])).accepted());
    engine.frame(&clock(148.0, 1_440.0, true, 0));
    let shown = engine.decide(source, true);
    assert_eq!((shown.body, shown.hour), (Body::Picture, 143));
}

#[test]
fn r3_7_an_empty_or_older_lookahead_neither_blanks_the_widget_nor_jumps_it_back() {
    crate::install();
    widget_frame::install();
    for older in [false, true] {
        let mut engine = Engine::new();
        let source = engine.source(army(), None);
        let asked = engine.frame(&clock(100.0, 30.0, true, 0)).requests;
        engine.deliver(exact(&asked[0]));
        let found = if older { Found::Reading { shows: 90, quality: Quality::Beyond, content: Content::Table(state(90)) } } else { Found::Nothing };
        engine.deliver(Delivery { request: asked[1].clone(), found });
        engine.frame(&clock(101.0, 30.0, true, 0));
        assert_eq!(engine.decide(source, true).body, Body::Held { since: 100 }, "older {older}");
    }
}

#[test]
fn r3_8_the_first_hour_of_a_branch_reached_inside_a_stride_is_read() {
    crate::install();
    widget_frame::install();
    let mut engine = Engine::new();
    let source = engine.source(army(), None);
    engine.set_extent(Span::new(100, 400).unwrap());
    let before = engine.frame(&clock(99.0, 1_440.0, true, 0)).requests;
    assert_eq!(hours(&before), [99]);
    engine.deliver(Delivery { request: before[0].clone(), found: Found::Outside });
    assert_eq!(on_grid(99, 24), on_grid(100, 24), "both samples fall in one stride");
    let first = engine.frame(&clock(100.0, 1_440.0, true, 0)).requests;
    assert_eq!(hours(&first), [100], "the branch's first hour is never read while the stride lasts");
    engine.deliver(exact(&first[0]));
    assert_eq!(engine.decide(source, true).body, Body::Picture);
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
fn r3_6_a_held_reading_that_cannot_be_drawn_keeps_what_was_drawn_and_the_chip_says_so() {
    crate::install();
    widget_frame::install();
    for drawn in [false, true] {
        let kit = Kit::new();
        let view = crate::tests::view("factories", "country");
        let options = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("AAA"))))]).unwrap();
        let mut page = page_of(view, options);
        let before = clock(23.0, 0.0, false, 0);
        for r in page.requests(&before).into_iter().filter(|_| drawn) {
            page.deliver(Delivery { request: r, found: Found::Reading { shows: 23, quality: Quality::Exact, content: Content::Table(factories(&["AAA"])) } });
        }
        page.update(&kit.cx(), &before, 0.0, Fades::NONE, |_, _| {});
        let c = clock(48.0, 0.0, false, 0);
        for r in page.requests(&c) {
            page.deliver(Delivery { request: r, found: Found::Reading { shows: 47, quality: Quality::Coarse, content: Content::Table(factories(&["BBB"])) } });
        }
        page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
        let panel = page.panel(0);
        let shown = (panel.body().clone(), panel.frame().time, panel.model().map(|m| m.hour));
        if drawn {
            assert_eq!(shown, (Body::Held { since: 23 }, Some(TimeChip::Held { hour: 23 }), Some(23)), "the hour-23 model is lost to a tentative reading");
        } else {
            assert_eq!(shown, (Body::Waiting, Some(TimeChip::Live { playing: false }), None), "the chip still says Held from hour 47 over an empty widget");
            assert!(panel.frame().busy, "the live chip keeps its place and spins while the widget reads");
            assert_eq!(panel.subject().loading_label, Some(TimeChip::Reading { hour: 48, spinner: true }.label()), "the body is told what the widget reads, in the chip's old words");
            assert_eq!(page.hosted(0).awaits(), Some(48), "a tile with nothing drawn waits on the hour its decision reads, whatever its resting chip shows");
            page.quiet(0, true);
            assert_eq!(page.panel(0).subject().loading_label, None, "a tile whose read the page names says no words of its own");
            page.quiet(0, false);
            assert_eq!(page.panel(0).subject().loading_label, Some(TimeChip::Reading { hour: 48, spinner: true }.label()), "a tile the page no longer speaks for says its own words again");
        }
    }
}

#[test]
fn r3_21_an_unbound_selection_asks_for_a_choice_instead_of_saying_not_recorded() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let view = crate::tests::view("factories", "country");
    let mut page = page_of(view, view.options(Vec::new()).unwrap());
    let c = clock(48.0, 0.0, false, 0);
    for r in page.requests(&c) {
        page.deliver(Delivery { request: r, found: Found::Reading { shows: 48, quality: Quality::Exact, content: Content::Table(factories(&["AAA"])) } });
    }
    page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
    let prompt = view.choose.expect("the view declares what it asks for").prompt;
    assert_eq!(*page.panel(0).body(), Body::Choose { choice: widget_core::body::Choice::Country { prompt: Some(prompt.to_owned()) } });
}

fn by_hour(_: &views::Options, _: &State, _: &dataset::rows::Population, _: &views::Beside<'_>, hour: i32) -> Result<widget_core::model::Valid<BarsModel>, views::Blocked> {
    let mut b = BarsBuilder::race(hour, "Hour", Format::Integer);
    b.row("AAA", Who::named("Hour", Paint::Series(0)), Value::known(Fixed::from(i64::from(hour))));
    b.build().map_err(|e| e.to_string()).map_err(views::not_recorded)
}

static BY_HOUR: View = View {
    kind: "probe",
    view: "by-hour",
    title: "Probe",
    group: "Probe",
    label: "By hour",
    family: Family::Bars,
    reads: &[Read { dataset: &dataset::catalogue::ARMY, params: &[] }],
    options: &[],
    choose: None,
    program: Program::BarsAt(by_hour),
};

#[test]
fn r3_24_a_per_hour_program_is_evaluated_at_each_hour_never_restamped() {
    crate::install();
    widget_frame::install();
    let kit = Kit::new();
    let mut page = page_of(&BY_HOUR, BY_HOUR.options(Vec::new()).unwrap());
    let shared = state(700);
    for hour in [700, 701] {
        let c = clock(f64::from(hour), 0.0, false, 0);
        for r in page.requests(&c) {
            let shows = r.hour;
            page.deliver(Delivery { request: r, found: Found::Reading { shows, quality: Quality::Exact, content: Content::Table(Arc::clone(&shared)) } });
        }
        page.update(&kit.cx(), &c, 0.0, Fades::NONE, |_, _| {});
        let model = page.panel(0).model().expect("a picture");
        let value = model.rows.cell(0, model.rows.column(widget_bars::col::VALUE).unwrap()).value().and_then(Value::measured);
        assert_eq!(value, Some(Fixed::from(i64::from(hour))), "hour {hour}: the model was restamped, not evaluated");
    }
}

#[test]
fn r3_25_grid_arithmetic_holds_at_both_ends_of_the_hour_range() {
    crate::install();
    widget_frame::install();
    for hour in [i32::MIN, i32::MIN + 1, i32::MAX - 1, i32::MAX] {
        for stride in dashboard_engine::STRIDES {
            let slot = on_grid(hour, stride);
            assert!(slot <= hour, "{hour} {stride}: {slot}");
        }
    }
    let low = cadence(&clock(f64::from(i32::MIN), 1_440.0, true, 0));
    assert!(low.slot <= low.hour);
}

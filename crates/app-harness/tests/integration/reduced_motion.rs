use std::cell::RefCell;
use std::rc::Rc;

use app_harness::family_page::{self, JAN_1936, Panels};
use app_harness::heat_page::HeatPanel;
use app_harness::{breakdown_page, card_page, flow_page, heat_page, meter_page, table_page, timeline_page};
use scene_marks::{Fades, Patch};
use scene_style::{FamilyStyles, Mode, Scale, Theme, Tokens};
use scene_text::TextSystem;
use widget_core::{Clock, Ctx, Family, Panel};

const PLAYING: Clock = Clock { dt: 1.0 / 60.0, fraction: 0.25, interval: 1.0, playing: true, reduced: false, reset: false };
const REDUCED: Clock = Clock { reduced: true, ..PLAYING };
const SIZE: (f32, f32) = (560.0, 300.0);

type Step = Box<dyn FnMut(&Ctx<'_>, f64, &Clock) -> Patch>;
type Rest = Box<dyn FnMut(&Ctx<'_>, &Clock) -> bool>;

struct Steps {
    name: String,
    step: Step,
    at_rest: Rest,
}

fn rests<F: Family>(panel: &mut Panel<F>, cx: &Ctx<'_>, clock: &Clock) -> bool {
    let _ = panel.pose(cx, clock);
    let _ = panel.pose(cx, clock);
    !panel.pose(cx, clock) && panel.scene().is_settled()
}

fn every_family() -> Vec<Steps> {
    widget_frame::install();
    let mut out: Vec<Steps> = Vec::new();
    macro_rules! family {
        ($name:expr, $live:expr, |$l:ident, $cx:ident, $clock:ident| $rest:expr) => {{
            let live = Rc::new(RefCell::new($live));
            let stepped = Rc::clone(&live);
            out.push(Steps {
                name: $name,
                step: Box::new(move |cx, hour, clock| stepped.borrow_mut().step(cx, hour, clock, Fades::NONE, clock.playing).0),
                at_rest: Box::new(move |$cx, $clock| {
                    let mut $l = live.borrow_mut();
                    $rest
                }),
            });
        }};
    }
    for shape in breakdown_page::SHAPES {
        family!(format!("breakdown {}", shape.name()), breakdown_page::BreakdownLive::new(shape, SIZE), |l, cx, clock| rests(&mut l.panel, cx, clock));
    }
    for kind in family_page::FORMS {
        family!(format!("bars {kind:?}"), family_page::Live::new(kind, SIZE), |l, cx, clock| match &mut l.panel {
            Panels::Bars(p) => rests(p, cx, clock),
            Panels::Chart(p, _) => rests(p, cx, clock),
        });
    }
    for chart in app_harness::family_charts::CHARTS {
        family!(format!("time chart {chart:?}"), family_page::Live::new(family_page::Kind::Chart(chart), SIZE), |l, cx, clock| match &mut l.panel {
            Panels::Bars(p) => rests(p, cx, clock),
            Panels::Chart(p, _) => rests(p, cx, clock),
        });
    }
    for kind in table_page::TABLES {
        family!(format!("table {kind:?}"), table_page::TableLive::new(kind, SIZE), |l, cx, clock| rests(&mut l.panel, cx, clock));
    }
    for kind in card_page::CARDS {
        family!(format!("card {kind:?}"), card_page::CardLive::new(kind, SIZE), |l, cx, clock| rests(&mut l.panel, cx, clock));
    }
    for kind in meter_page::METERS {
        family!(format!("meter {kind:?}"), meter_page::MeterLive::new(kind, SIZE), |l, cx, clock| rests(&mut l.panel, cx, clock));
    }
    for kind in timeline_page::TIMELINES {
        family!(format!("timeline {kind:?}"), timeline_page::TimelineLive::new(kind, SIZE), |l, cx, clock| rests(&mut l.panel, cx, clock));
    }
    for kind in heat_page::HEAT {
        family!(format!("heat {kind:?}"), heat_page::HeatLive::new(kind, SIZE), |l, cx, clock| match &mut l.panel {
            HeatPanel::Matrix(p, _) => rests(p, cx, clock),
            HeatPanel::Lanes(p, _) => rests(p, cx, clock),
        });
    }
    for shape in flow_page::SHAPES {
        family!(format!("flow {shape:?}"), flow_page::FlowLive::new(shape, SIZE), |l, cx, clock| rests(&mut l.panel, cx, clock));
    }
    out
}

fn after_changes(clock: &Clock) -> Vec<(String, &'static str)> {
    let text = TextSystem::bundled_only();
    let tokens = Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE);
    let styles = FamilyStyles::at(Scale::ONE);
    let cx = Ctx::new(&tokens, &styles, &text, 0).with_art(&family_page::Flags);
    let start = f64::from(JAN_1936 + 500);
    let mut moving = Vec::new();
    for mut family in every_family() {
        (family.step)(&cx, start, &PLAYING);
        let settle = Clock { dt: 1.0, ..PLAYING };
        for _ in 0..3 {
            (family.step)(&cx, start + 0.5, &settle);
        }
        for (at, why) in [(start + 1.0, "a new reading"), (start + 240.0, "a seek"), (start + 241.0, "a reading after the seek")] {
            (family.step)(&cx, at, clock);
            if !(family.at_rest)(&cx, clock) {
                moving.push((family.name.clone(), why));
            }
        }
    }
    moving
}

#[test]
fn every_widget_family_leaves_nothing_moving_under_reduced_motion_after_a_new_reading_and_a_seek() {
    let moving = after_changes(&REDUCED);
    assert!(moving.is_empty(), "every change is instant under reduced motion, spinners included: {moving:?}");
}

#[test]
fn without_reduced_motion_the_same_changes_ease() {
    let moving = after_changes(&PLAYING);
    assert!(moving.iter().any(|(n, _)| n.starts_with("breakdown")) && moving.iter().any(|(n, _)| n.starts_with("bars")), "the reduced-motion test watches real motion: {moving:?}");
}

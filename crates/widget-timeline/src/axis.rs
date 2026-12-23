use widget_core::Ctx;
use widget_core::date_axis::{self, Axis, Step, Unit};

use crate::window::{Span, hours_px};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tick {
    pub hour: i32,
    pub text: String,
    pub year: bool,
    pub labelled: bool,
}

pub(crate) fn step_for(span: Span, plot: (f32, f32), short: bool, cx: &Ctx<'_>) -> Step {
    let font = cx.ty(cx.styles.timeline.tick_font);
    let ladder = date_axis::ladder(&cx.styles.date_axis);
    date_axis::label_step(hours_px(span, plot), Unit::Day, |s| date_axis::widest(s, short, |text| cx.text.width(text, &font)), &ladder, cx.styles.date_axis.tick_gap)
}

pub fn ticks(span: Span, step: Step, plot: (f32, f32), (short, sliding): (bool, bool), cx: &Ctx<'_>) -> Vec<Tick> {
    let font = cx.ty(cx.styles.timeline.tick_font);
    let measure = |s: &str| cx.text.width(s, &font);
    let axis = Axis { from: span.start, to: span.end, width: plot.1 - plot.0, finest: Unit::Day, short, clear: &[], chip: None };
    let placed = if sliding { date_axis::sliding_ticks_at } else { date_axis::ticks_at };
    placed(axis, step, &measure, &cx.styles.date_axis).into_iter().map(|t| Tick { hour: t.hour, labelled: t.label.is_some(), text: t.label.unwrap_or_default(), year: t.major }).collect()
}

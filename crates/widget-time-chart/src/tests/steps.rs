use std::cell::Cell;

use proptest::prelude::*;
use scene_marks::{Fades, ShapedText, TextMeasure};
use scene_style::TypeStyle;
use widget_core::model::Valid;
use widget_core::testing::{KeptKit, MonoMeasure, Step, kept_matches_full};
use widget_core::{Clock, Ctx, Format, Panel, Value};

use super::{Edit, H1936, Kit, PokeSpec, Script, arb_edit, arb_g, arb_script, cases, chart_targets, known, script_steps, shared_refused_set, summary, who};
use crate::{Form, TimeChart, TimeChartBuilder, TimeChartModel};

struct Counted {
    inner: MonoMeasure,
    calls: Cell<u64>,
}

impl TextMeasure for Counted {
    fn shape(&self, text: &str, style: &TypeStyle, max_width: Option<f32>) -> ShapedText {
        self.calls.set(self.calls.get() + 1);
        self.inner.shape(text, style, max_width)
    }
}

fn held_like(full: &TimeChartModel, shift: u32, edge_hour: i32) -> TimeChartModel {
    let s = full.series();
    let origin = s.origin();
    let edge = u64::try_from(edge_hour - origin).unwrap_or(0) >> shift << shift;
    let spec = full.spec();
    let mut b = match spec.form {
        Form::Lines => TimeChartBuilder::lines(origin, full.hour(), &spec.measure, spec.format.clone()),
        Form::Stacked => TimeChartBuilder::stacked(origin, full.hour(), &spec.measure, spec.format.clone()),
        Form::Share => TimeChartBuilder::share(origin, full.hour(), &spec.measure, spec.format.clone()),
    };
    b.window(spec.span).legend(spec.legend).end_labels(spec.end_labels);
    if spec.interpolation == crate::Interpolation::Step {
        b.step();
    }
    for g in full.gap_spans() {
        b.gap(g.first, g.last, g.kind, &g.reason);
    }
    for (i, line) in s.lines().iter().enumerate() {
        let mut sums = Vec::new();
        line.history.buckets(shift, 0, usize::try_from(edge >> shift).unwrap_or(0), &mut sums);
        let enter = edge.checked_sub(1).and_then(|e| line.history.at(e)).map(|p| (s.hour_of(u64::from(p.at)), s.value(&p.reading)));
        let name = full.name(&line.key).and_then(|t| t.text()).map_or_else(String::new, |t| t.as_str().to_owned());
        let readings: Vec<(i32, Value)> = line.history.points().into_iter().filter(|p| u64::from(p.at) >= edge).map(|p| (s.hour_of(u64::from(p.at)), s.value(&p.reading))).collect();
        b.line(line.key.as_str(), who(&name, (i % 20) as u8)).window(shift, origin, sums, None, enter).readings(readings);
    }
    b.build().unwrap().into_model()
}

fn daily(e: usize, h: i32, end: i32) -> i64 {
    1_000 + 100 * i64::try_from(e).unwrap() + 10 * i64::from(((h - end) / 24).rem_euclid(7))
}

#[derive(Debug, Default, PartialEq, Eq, Clone, Copy)]
struct Work {
    records: usize,
    fresh_groups: usize,
    text: u64,
    seams: u64,
}

fn stepped_work(form: Form, length: i32, steps: usize) -> Vec<(Work, bool)> {
    let kit = Kit::new();
    let text = Counted { inner: kit.text, calls: Cell::new(0) };
    let cx = Ctx::new(&kit.tokens, &kit.styles, &text, 0);
    let lines = 5;
    let end = H1936 + length;
    let mut b = match form {
        Form::Lines => TimeChartBuilder::lines(H1936, end, "Score", Format::Integer),
        _ => TimeChartBuilder::stacked(H1936, end, "Score", Format::Integer),
    };
    b.legend(true);
    for e in 0..lines {
        b.line(&format!("C{e}"), who(&format!("Country {e}"), u8::try_from(e).unwrap())).readings((H1936..=end).step_by(24).map(|h| (h, known(daily(e, h, end)))));
    }
    let mut m = Valid::new(held_like(&b.build().unwrap().into_model(), 4, end)).unwrap();
    let subject = widget_core::body::Subject { subject: "countries".into(), things: "score".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "Score".into(), ..widget_core::FrameContent::default() };
    let mut panel: Panel<TimeChart> = Panel::new(frame, subject, (900.0, 260.0));
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(m.clone(), None);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let _ = panel.patch();
    assert_eq!(panel.layout().unwrap().shift, 4, "the chart is drawn at its held shift");
    let mut work = Vec::with_capacity(steps);
    for _ in 0..steps {
        let labels = panel.layout().unwrap().stamps.tlabels;
        let to = m.hour() + 24;
        let mut st = m.step(to).unwrap();
        for e in 0..lines {
            st.reading_at(&format!("C{e}"), to, &known(daily(e, to, end)));
        }
        m.apply(&st.finish().unwrap()).unwrap();
        let (calls, seams) = (text.calls.get(), crate::marks::SEAMS.with(Cell::get));
        panel.set_model(m.clone(), None);
        panel.rebuild(&cx, Fades::NONE);
        panel.pose(&cx, &Clock::still(0.0));
        let _ = panel.patch();
        let r = panel.scene().last_reconcile();
        let step = Work { records: r.records_built, fresh_groups: r.groups - r.groups_kept, text: text.calls.get() - calls, seams: crate::marks::SEAMS.with(Cell::get) - seams };
        work.push((step, panel.layout().unwrap().stamps.tlabels != labels));
    }
    work
}

fn total(work: &[(Work, bool)]) -> Work {
    work.iter().fold(Work::default(), |a, (w, _)| Work { records: a.records + w.records, fresh_groups: a.fresh_groups + w.fresh_groups, text: a.text + w.text, seams: a.seams + w.seams })
}

#[test]
fn a_one_day_step_does_the_same_work_at_two_window_lengths_and_measures_nothing_it_kept() {
    let steps = 8;
    for form in [Form::Lines, Form::Stacked] {
        let short = stepped_work(form, 768 * 5, steps);
        let long = stepped_work(form, 768 * 10, steps);
        let steady: Vec<(Work, Work)> = short.iter().zip(&long).filter(|((_, a), (_, b))| !a && !b).map(|((a, _), (b, _))| (*a, *b)).collect();
        assert!(steady.len() * 2 >= steps, "{form:?}: most days move no axis label: {short:?} {long:?}");
        for (a, b) in steady {
            assert_eq!(a, b, "{form:?}: a day's step costs what the day added, whatever the window's length");
        }
        let long = total(&long);
        let steps = u64::try_from(steps).unwrap();
        assert!(long.seams <= 2 * steps, "{form:?}: a step joins again only the seams its new hours touch: {long:?}");
        assert!(long.text <= 7 * steps, "{form:?}: a step measures its new readings and its date, never its legend again: {long:?}");
    }
}

fn held_steps(steps: Vec<Step<TimeChartModel>>, shift: u32) -> Vec<Step<TimeChartModel>> {
    let span = steps.iter().filter_map(|s| s.model.as_ref()).map(|(m, _)| m.hour() - m.origin()).min().unwrap_or(0);
    let edge = (span / 2) >> shift << shift;
    if edge <= 0 {
        return steps;
    }
    let held = |m: &Valid<TimeChartModel>| Valid::new(held_like(m, shift, m.origin() + edge)).unwrap();
    steps.into_iter().map(|s| Step { model: s.model.map(|(m, n)| (held(&m), n.as_ref().map(held))), ..s }).collect()
}

fn days() -> impl Strategy<Value = Vec<(Edit, Vec<PokeSpec>)>> {
    let day = (1i32..4, prop::collection::vec(prop::option::of(arb_g()), 4)).prop_map(|(k, v)| (Edit::Step(24 * k, v), Vec::new()));
    prop::collection::vec(prop_oneof![6 => day, 1 => Just((Edit::GapBegin, Vec::new())), 1 => Just((Edit::GapEnd, Vec::new())), 2 => arb_edit().prop_map(|e| (e, Vec::new()))], 1..24)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: cases(48), ..ProptestConfig::default() })]

    #[test]
    fn a_held_window_stepped_day_by_day_draws_what_a_full_rebuild_draws_at_every_step(script in arb_script(), edits in days(), with_next in any::<bool>(), shift in 1u32..6, w in 200.0f32..900.0, h in 140.0f32..520.0, seed in any::<u64>()) {
        let kit = Kit::shared();
        let script = Script { hour: script.hour.max(H1936 + 600), ..script };
        let steps = held_steps(script_steps(script, &edits, with_next, (w, h)), shift);
        let check = KeptKit::<TimeChart> {
            cx: kit.cx(),
            frame: widget_core::FrameContent { title: "Value".into(), ..widget_core::FrameContent::default() },
            subject: widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false },
            fractions: &[0.0, 0.5, 1.0],
            layout: &summary,
            targets: &chart_targets,
            acted: &widget_core::testing::acts_through_intents,
            refused: shared_refused_set(),
            seed,
        };
        let result = kept_matches_full(&check, &steps);
        prop_assert!(result.is_ok(), "{:?}", result);
    }
}


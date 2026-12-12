use super::*;
use crate::{Scale, Zoom};

fn said(kit: &Kit, m: &TimeChartModel, hover: i32) -> (Vec<String>, Option<Vec<TipRowText>>) {
    let state = ChartState { hover: Some(hover), ..ChartState::default() };
    let d = draw(kit, m, None, &state, 700.0, 300.0);
    let nodes = d.scene.semantics().into_iter().map(|n| format!("{:?} {:?} {:?}", n.role, n.name, n.value)).collect();
    let tip = crate::tooltip(m, &d.layout, &ChartTarget::Hour(hover)).map(|t| t.rows.into_iter().map(|r| (r.label, format!("{:?}", r.value), r.exact, r.hour)).collect());
    (nodes, tip)
}

type TipRowText = (String, String, Option<String>, Option<i32>);

fn with(m: &TimeChartModel, edit: impl FnOnce(&mut crate::ChartSpec)) -> TimeChartModel {
    let mut m = m.clone();
    edit(&mut m.spec.0);
    m
}

fn positive_chart() -> impl Strategy<Value = TimeChartModel> {
    (200i32..6_000, prop::collection::vec(prop::collection::vec((1i32..200, 1i64..90_000), 1..30), 1..4)).prop_map(|(span, lines)| {
        let end = H1936 + span;
        let mut b = TimeChartBuilder::lines(H1936, end, "Value", Format::Integer);
        for (i, steps) in lines.into_iter().enumerate() {
            let mut h = H1936;
            let mut pts = Vec::new();
            for (d, v) in steps {
                h += d;
                if h > end {
                    break;
                }
                pts.push((h, known(v)));
            }
            b.line(&format!("P{i}"), who(&format!("Line {i}"), i as u8)).readings(pts);
        }
        b.build().unwrap().into_model()
    })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn neither_an_axis_bound_nor_a_log_axis_changes_a_value_read_out_by_hover_or_screen_reader((m, _) in arb_chart(), at in 0i32..20_000, lo in -800i64..400, span in 1i64..4_000, log in any::<bool>()) {
        let kit = Kit::shared();
        let hover = (H1936 + at).min(m.hour());
        let plain = said(kit, &with(&m, |s| s.axis = crate::AxisRule { full: s.axis.full, ..crate::AxisRule::default() }), hover);
        let bounded = with(&m, |s| {
            s.axis.min = Some(Fixed::integer(i128::from(lo)));
            s.axis.max = Some(Fixed::integer(i128::from(lo + span)));
            s.log = log;
        });
        prop_assert_eq!(said(kit, &bounded, hover), plain);
    }

    #[test]
    fn a_log_axis_orders_points_as_the_linear_one_does(m in positive_chart(), at in 0i32..6_000) {
        let kit = Kit::shared();
        let hover = (H1936 + at).min(m.hour());
        let state = ChartState { hover: Some(hover), ..ChartState::default() };
        let linear = draw(kit, &m, None, &state, 700.0, 300.0).layout;
        let logged = draw(kit, &with(&m, |s| s.log = true), None, &state, 700.0, 300.0).layout;
        prop_assert_eq!(logged.scale, Scale::Log);
        let ys = |l: &ChartLayout| l.hover.as_ref().map(|h| h.dots.iter().map(|d| (d.key.clone(), l.y_px(d.value))).collect::<Vec<_>>()).unwrap_or_default();
        let (a, b) = (ys(&linear), ys(&logged));
        prop_assert_eq!(a.len(), b.len());
        for i in 0..a.len() {
            for j in 0..a.len() {
                prop_assert_eq!(a[i].1.total_cmp(&a[j].1), b[i].1.total_cmp(&b[j].1), "{:?} against {:?}", a, b);
            }
        }
    }
}

#[test]
fn a_log_axis_with_a_value_at_or_below_zero_leaves_it_a_gap_and_the_hover_still_reads_it() {
    let kit = Kit::new();
    let head = hour(1941, 9, 15);
    let m = with(&power(head), |s| s.log = true);
    let start = H1936 + 12;
    let d = draw(&kit, &m, None, &ChartState { hover: Some(start), ..ChartState::default() }, 800.0, 300.0);
    assert_eq!(d.layout.scale, Scale::Log, "values above zero are shown, so the axis stays log and a zero or a -10 leaves a gap");
    assert!(d.layout.log_refused.is_none(), "so there is no refusal to say");
    assert!(y_ticks(&d.layout).iter().all(|t| *t > 0.0), "the log axis has no tick at or below zero: {:?}", y_ticks(&d.layout));
    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(start)).unwrap();
    assert!(matches!(&tip.rows[0].value, TipValue::Figure(t) if t.starts_with('0')), "the zero is read out, not dropped: {:?}", tip.rows[0].value);

    let zoom = ChartState { zoom: Some(Zoom::Window(start + 540 * 24, head)), ..ChartState::default() };
    let d = draw(&kit, &m, None, &zoom, 800.0, 300.0);
    assert_eq!(d.layout.scale, Scale::Log, "a window whose every value is above zero is drawn on the log axis");
    assert!(d.layout.log_refused.is_none());
    assert!(y_ticks(&d.layout).iter().all(|t| *t > 0.0), "{:?}", y_ticks(&d.layout));
}

#[test]
fn log_ticks_fall_on_one_two_and_five_and_thin_to_decades_then_every_other_decade() {
    let st = FamilyStyles::at(scene_style::Scale::ONE).time_chart;
    let ticks = |lo, hi, whole, count| crate::axis::log_ticks(lo, hi, whole, count, &st.log_step_ratios).iter().map(|d| d.to_f64()).collect::<Vec<f64>>();
    assert_eq!(ticks(1.0, 60.0, true, 8), vec![1.0, 2.0, 5.0, 10.0, 20.0, 50.0]);
    assert_eq!(ticks(1.0, 60.0, true, 3), vec![1.0, 10.0]);
    assert_eq!(ticks(0.05, 3.0, false, 8), vec![0.05, 0.1, 0.2, 0.5, 1.0, 2.0]);
    assert_eq!(ticks(0.05, 3.0, true, 8), vec![1.0, 2.0], "a whole-number axis keeps no tick below one");
    assert_eq!(ticks(1.0, 1e6, true, 4), vec![1.0, 100.0, 10_000.0, 1_000_000.0]);
}

#[test]
fn an_axis_bound_sets_the_axis_and_the_drawn_domain_still_holds_every_recorded_value() {
    let kit = Kit::new();
    let m = power(hour(1941, 9, 15));
    let axis = |min: Option<i128>, max: Option<i128>| {
        let m = with(&m, |s| {
            s.axis.min = min.map(Fixed::integer);
            s.axis.max = max.map(Fixed::integer);
        });
        let l = draw(&kit, &m, None, &ChartState::default(), 800.0, 300.0).layout;
        (l.axis.lo, l.axis.hi, l.domain.shown_at_rest())
    };
    let (lo, hi, _) = axis(Some(-100), Some(1_000));
    assert_eq!((lo, hi), (-100.0, 1_000.0), "bounds around the data are the axis");
    let (lo, hi, (shown_lo, shown_hi)) = axis(Some(0), Some(100));
    assert_eq!((lo, hi), (0.0, 100.0), "bounds inside the data are still the axis");
    assert!(shown_lo <= -10.0 && shown_hi >= 220.0, "and the drawn domain never hides a reading: {shown_lo}..{shown_hi}");
    let (lo, ..) = axis(Some(-50), None);
    assert_eq!(lo, -50.0, "a minimum alone sets the bottom");
}

#[test]
fn a_recent_window_keeps_the_newest_hour_in_view_while_playing_and_yields_to_a_pan_until_released() {
    let kit = Kit::new();
    let start = H1936;
    let days = 14;
    let span = (days * 24) as f32;
    let a = chart(3, start, start + 24 * 200, 6, Some(days));
    let shown = |m: &TimeChartModel, s: &ChartState| draw(&kit, m, None, s, 800.0, 300.0).layout;
    let head = |m: &TimeChartModel| (m.hour() - m.series().origin()) as f32;
    let l = shown(&a, &ChartState::default());
    assert_eq!(l.window, (head(&a) - span, head(&a)), "the window is the last {days} days");

    let mut b = widget_core::model::Valid::new(a.clone()).unwrap();
    b.apply(&step_to(&a, a.hour() + 30, 6)).unwrap();
    let b = b.into_model();
    let l = shown(&b, &ChartState::default());
    assert_eq!(l.window, (head(&b) - span, head(&b)), "playing on moves the window with the newest hour");
    assert!(!l.labels.is_empty() && l.playhead.is_some(), "the newest hour is in view, with its line ends and date");

    let mid = Point::new(l.plot.centre().x, l.plot.centre().y);
    let press = Input::Press { at: mid, over: Some(widget_core::Hit { target: ChartTarget::Plot, rect: Rect::default(), local: Point::default() }), button: widget_core::Button::Primary };
    let (s, _) = TimeChart::reduce(&b, &l, &ChartState::default(), &press, &kit.cx());
    let (s, _) = TimeChart::reduce(&b, &l, &s, &Input::Move { at: Point::new(mid.x + 300.0, mid.y), over: None }, &kit.cx());
    let (s, _) = TimeChart::reduce(&b, &l, &s, &Input::Release { at: Point::new(mid.x + 300.0, mid.y), over: None, button: widget_core::Button::Primary }, &kit.cx());
    let Some(Zoom::Window(za, zz)) = s.zoom else { panic!("a drag holds a window: {:?}", s.zoom) };
    assert!(zz < b.hour(), "the pan went back in time: {za}..{zz}");

    let mut c = widget_core::model::Valid::new(b.clone()).unwrap();
    c.apply(&step_to(&b, b.hour() + 30, 6)).unwrap();
    let c = c.into_model();
    let l = shown(&c, &s);
    let s = crate::family::settle(&c, &l, &s);
    assert_eq!(s.zoom, Some(Zoom::Window(za, zz)), "while panned, playing on leaves the user's window alone");
    let l = shown(&c, &s);
    assert_eq!(l.window, ((za - c.series().origin()) as f32, (zz - c.series().origin()) as f32));

    let (s, _) = TimeChart::reduce(&c, &l, &s, &Input::Key { nav: Nav::Escape, mods: Mods::default(), time_ms: 0 }, &kit.cx());
    assert_eq!(s.zoom, None, "Escape releases the pan");
    let l = shown(&c, &s);
    assert_eq!(l.window, (head(&c) - span, head(&c)), "and the window follows the newest hour again");

    let grown = with(&c, |s| s.span = crate::Span::All);
    assert_eq!(shown(&grown, &ChartState::default()).window, (0.0, head(&c)), "Grow to now shows every hour up to the newest");
}

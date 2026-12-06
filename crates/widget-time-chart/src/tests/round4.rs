use scene_marks::{Rect, Role};
use widget_core::model::RowKey;
use widget_core::model::series::{Exact, Summary, flag};
use widget_core::{Fixed, Format, Input, Mods, Nav, Value};

use super::{H1936, Kit, draw, known, who};
use crate::layout::{ChartState, ChartTarget, Zoom};
use widget_core::Family;
use crate::{Darkness, TimeChart, TimeChartBuilder};

fn held(lo: i64, hi: i64, first: i64, last: i64) -> Summary {
    let f = |v: i64| v as f32;
    Summary { first: f(first), last: f(last), min: f(lo), max: f(hi), flags: flag::VALUE | flag::EXACT, ..Summary::EMPTY }
}

#[test]
fn a_head_with_two_lit_endpoints_does_not_glide_through_a_coverage_only_gap() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "Score", Format::Integer);
    b.line("A", who("A", 0)).reading(H1936 + 10, known(10));
    let m = b.build().unwrap().into_model();
    let mut st = m.step(H1936 + 13).unwrap();
    st.gap_begins(H1936 + 11, Darkness::Gap, "the made-up recorder was not attached").gap_ends(H1936 + 12);
    st.reading("A", &known(20));
    let mut n = m.clone();
    widget_core::model::Model::change(&mut n, &st.finish().unwrap()).unwrap();
    let l = TimeChart::layout(&m, Some(&n), &ChartState::default(), Rect::new(0.0, 0.0, 600.0, 240.0), &kit.cx());
    let h = l.lines[0].head.expect("a head at the lit playhead");
    assert_eq!(h.next, h.now, "the head holds at 10 until the next lit reading instead of travelling through the two dark hours");
}

#[test]
fn zoom_inside_a_constant_held_bucket_does_not_mark_the_plot_unrecorded() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 299, "Score", Format::Integer);
    b.line("A", who("A", 0)).window(8, H1936, vec![held(7, 7, 7, 7)], Some(Exact::new(0, vec![(7, 7)])), Some((H1936 + 255, known(7))));
    let m = b.build().unwrap().into_model();
    let state = ChartState { zoom: Some(Zoom::Window(H1936 + 96, H1936 + 159)), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    let tip = crate::family::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 120)).unwrap();
    assert!(matches!(&tip.rows[0].value, widget_core::tooltip::TipValue::Figure(t) if t == "7"), "the tooltip has the held 7: {:?}", tip.rows[0].value);
    assert!(d.layout.unread.is_none(), "and the plot is not hatched as holding no reading");
}

#[test]
fn keyboard_navigation_reaches_held_buckets_and_coverage_only_changes() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 40, "Score", Format::Integer);
    b.line("A", who("A", 0)).window(4, H1936, vec![held(3, 3, 3, 3), held(5, 5, 5, 5)], Some(Exact::new(0, vec![(3, 3), (5, 5)])), Some((H1936 + 31, known(5)))).readings([(H1936 + 32, known(6))]);
    let m = b.build().unwrap().into_model();
    let key = |nav| Input::Key { nav, mods: Mods::default(), time_ms: 0 };
    let walk = |m: &crate::TimeChartModel, start: Option<i32>, navs: &[Nav]| {
        let d = draw(&kit, m, None, &ChartState::default(), 600.0, 240.0);
        let mut state = ChartState { cursor: start, ..ChartState::default() };
        let mut seen = Vec::new();
        for nav in navs {
            state = TimeChart::reduce(m, &d.layout, &state, &key(*nav), &kit.cx()).0;
            seen.push(state.cursor.unwrap_or_default());
        }
        seen
    };
    assert_eq!(walk(&m, None, &[Nav::Home, Nav::Right, Nav::Right, Nav::Left, Nav::Left]), vec![H1936, H1936 + 16, H1936 + 32, H1936 + 16, H1936], "Home and the arrows reach both held summaries");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 20, "Score", Format::Integer);
    b.gap(H1936 + 11, Some(H1936 + 12), Darkness::Blind, "the made-up score input was blind");
    b.line("A", who("A", 0)).readings([(H1936 + 10, known(4)), (H1936 + 13, known(5))]);
    let m = b.build().unwrap().into_model();
    assert_eq!(walk(&m, Some(H1936 + 10), &[Nav::Right, Nav::Right, Nav::Left]), vec![H1936 + 11, H1936 + 13, H1936 + 11], "the change to darkness is a stop of its own");
}

#[test]
fn a_held_ranges_series_node_keeps_both_dates_and_its_legend_tip_has_no_note() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 15, "Score", Format::Integer);
    b.legend(true);
    b.line("A", who("Arvenia", 0)).window(4, H1936, vec![held(3, 9, 3, 9)], Some(Exact::new(0, vec![(3, 9)])), None);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let range = widget_core::date::format_date_range(H1936, H1936 + 15);
    let legend = crate::family::tooltip(&m, &d.layout, &ChartTarget::Legend(RowKey::from("A"))).unwrap();
    assert_eq!(legend.note, None, "the legend tip carries no note");
    let node = d.scene.semantics().into_iter().find(|n| n.role == Role::Series).and_then(|n| n.value).map(|v| v.spoken).unwrap_or_default();
    assert!(node.contains(&range), "the series node says so too: {node}");
}

#[test]
fn held_share_tooltips_mark_their_ranges_and_only_a_zero_total_is_withheld() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::share(H1936, H1936 + 31, "Factories", Format::Integer);
    b.line("A", who("A", 0)).window(4, H1936, vec![held(0, 1, 0, 1), held(0, 1, 1, 0)], Some(Exact::new(0, vec![(0, 1), (0, 1)])), None);
    b.line("B", who("B", 1)).window(4, H1936, vec![held(0, 0, 0, 0), held(0, 0, 0, 0)], Some(Exact::new(0, vec![(0, 0), (0, 0)])), None);
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    let note = |hour: i32| crate::family::tooltip(&m, &d.layout, &ChartTarget::Hour(hour)).unwrap().note;
    assert_eq!((note(H1936 + 5), note(H1936 + 20)), (Some(crate::RANGES.to_owned()), Some(crate::RANGES.to_owned())), "a column of ranges is marked as a range and carries no other note");
    let shown: Vec<_> = TimeChart::drawn(&m, &d.layout).into_iter().filter(|x| x.fact == "column").map(|x| x.shown).collect();
    assert_eq!(shown, vec![widget_core::Shown::Exact, widget_core::Shown::Withheld], "a varying column draws its end hour's shares, and a zero total is withheld");
}

#[test]
fn a_mixed_resolution_bucket_never_claims_one_carried_point_is_its_entire_range() {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 40, "Score", Format::Integer);
    b.partly(H1936 + 16, H1936 + 31);
    b.line("a", who("A", 0)).readings([(H1936 + 18, known(3)), (H1936 + 20, known(9))]);
    let built = b.build().map(|m| m.into_model().spec().partly.clone());
    assert_eq!(built, Err(crate::BuildError::HourlyInHeld { key: RowKey::from("a"), hour: H1936 + 18 }), "an hourly reading inside hours held as one summary is refused by name");
}

#[test]
fn closing_a_gap_before_the_previous_playhead_redraws_the_recovered_hours() {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 200, "Score", Format::Integer);
    b.gap(H1936 + 10, None, Darkness::Gap, "the made-up recorder was not attached");
    b.line("A", who("A", 0)).reading(H1936, Value::known(Fixed::integer(5)));
    let m = b.build().unwrap().into_model();
    let mut st = m.step(H1936 + 200).unwrap();
    st.gap_ends(H1936 + 19);
    assert_eq!(st.finish(), Err(crate::BuildError::BeforeStep { hour: H1936 + 20, shown: H1936 + 200 }), "closing the band at 19 changes hours the chart already showed, so it is not a step");
    let mut st = m.step(H1936 + 201).unwrap();
    st.gap_ends(H1936 + 200);
    assert!(st.finish().is_ok(), "closing it at the hour already shown dark adds only later hours");
}

#[test]
fn empty_chart_draws_empty_sentence_and_never_hatches_not_recorded() {
    use widget_core::model::Codec;
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 24, "Score", Format::Integer);
    b.empty("No country is above zero at this date.");
    let m = b.build().unwrap().into_model();
    assert_eq!(crate::TimeChartModel::from_bytes(&m.to_bytes()).unwrap().spec().empty.as_deref(), Some("No country is above zero at this date."));
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    assert!(d.layout.unread.is_none(), "an empty chart with no series is empty, never hatched not recorded");
    let nodes = d.scene.semantics();
    assert!(nodes.iter().any(|n| n.role == Role::Status && n.name == "No country is above zero at this date."), "empty chart states why: {nodes:?}");
    assert!(!nodes.iter().any(|n| n.role == Role::Chart), "empty chart does not draw empty axes: {nodes:?}");
}

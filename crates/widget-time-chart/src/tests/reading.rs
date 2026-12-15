use widget_core::Shown;

use super::*;

fn read(m: &TimeChartModel, l: &ChartLayout) -> Vec<(String, String, Shown)> {
    let mut v: Vec<(String, String, Shown)> = TimeChart::drawn(m, l).into_iter().map(|d| (d.subject.to_string(), d.fact, d.shown)).collect();
    v.sort();
    v.dedup();
    v
}

fn has(r: &[(String, String, Shown)], subject: &str, fact: &str, shown: Shown) -> bool {
    r.iter().any(|(s, f, x)| s == subject && f == fact && *x == shown)
}

fn at_least(v: i64) -> Value {
    Value::partial(Fixed::integer(i128::from(v)), reason("2 states unread"), Bound::AtLeast)
}

fn lines_with_a_gap() -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Manpower", Format::Integer);
    b.gap(H1936 + 70, Some(H1936 + 72), crate::Darkness::Gap, "Game not running");
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(10)), (H1936 + 20, at_least(30)), (H1936 + 40, Value::NotRecorded(reason("Country unread"))), (H1936 + 60, known(50)), (H1936 + 90, known(52))]);
    b.build().unwrap().into_model()
}

#[test]
fn the_reading_says_what_each_line_point_column_gap_and_end_label_shows() {
    let kit = Kit::new();
    let m = lines_with_a_gap();
    let d = draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 20), ..ChartState::default() }, 700.0, 300.0);
    let r = read(&m, &d.layout);
    let gap = m.gap_spans()[0].key.as_str().to_owned();
    for (s, f, x) in [("A", "history", Shown::Exact), ("A", "end label", Shown::Exact), ("A", "head", Shown::Exact), (gap.as_str(), "gap", Shown::Missing)] {
        assert!(has(&r, s, f, x), "{s} {f} {x:?} in {r:?}");
    }
    assert!(!r.iter().any(|(_, f, _)| f == "point"), "a line without parts draws no point at the hover, so the reading says none: {r:?}");
    let m = parted(false);
    let r = read(&m, &draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 10 * 24), line: Some(RowKey::from("ITA")), ..ChartState::default() }, 800.0, 320.0).layout);
    assert!(has(&r, "ITA", "point", Shown::Exact), "the point drawn on the nearest parted line is in the reading: {r:?}");

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 30, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 30, at_least(12))]);
    let m = b.build().unwrap().into_model();
    let r = read(&m, &draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0).layout);
    assert!(has(&r, "A", "end label", Shown::Exact) && has(&r, "A", "head", Shown::Exact), "{r:?}");

    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 200, "Factories", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 100, known(12))]);
    b.line("B", who("B", 1)).readings([(H1936, known(5)), (H1936 + 100, at_least(10))]);
    let m = b.build().unwrap().into_model();
    let r = read(&m, &draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0).layout);
    assert!(has(&r, "stack", "column", Shown::Exact) && !has(&r, "stack", "column", Shown::Withheld) && !has(&r, "stack", "column", Shown::Missing), "a stack with a partial part draws plain: {r:?}");

    let mut b = TimeChartBuilder::share(H1936, H1936 + 200, "Factories", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 100, known(-3))]);
    b.line("B", who("B", 1)).readings([(H1936, known(5)), (H1936 + 100, Value::NotRecorded(reason("Country unread")))]);
    let m = b.build().unwrap().into_model();
    let r = read(&m, &draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0).layout);
    assert!(has(&r, "stack", "column", Shown::Exact) && has(&r, "stack", "column", Shown::Missing), "{r:?}");
    let mut b = TimeChartBuilder::share(H1936, H1936 + 200, "Factories", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 100, known(-3))]);
    b.line("B", who("B", 1)).readings([(H1936, known(5))]);
    let m = b.build().unwrap().into_model();
    let r = read(&m, &draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0).layout);
    assert!(has(&r, "stack", "column", Shown::Withheld), "a negative share is withheld: {r:?}");
}

fn words(d: &Drawn) -> Vec<u32> {
    widget_core::testing::draw_words(d.scene.draw_list(), false)
}

#[test]
fn every_missing_state_the_reading_reports_changes_the_scene_and_a_partial_head_draws_plain() {
    let kit = Kit::new();
    let head = |v: Value| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 30, "V", Format::Integer);
        b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 30, v)]);
        b.build().unwrap().into_model()
    };
    let hover = ChartState { hover: Some(H1936 + 30), ..ChartState::default() };
    let exact = head(known(12));
    let base = draw(&kit, &exact, None, &hover, 600.0, 240.0);
    for (v, plain) in [(Value::partial(Fixed::integer(12), reason("2 states unread"), Bound::Partial), true), (at_least(12), false)] {
        let m = head(v);
        let d = draw(&kit, &m, None, &hover, 600.0, 240.0);
        let r = read(&m, &d.layout);
        for fact in ["end label", "head"] {
            assert!(has(&r, "A", fact, Shown::Exact), "{fact} in {r:?}");
        }
        assert_eq!(words(&d) == words(&base), plain, "a partial head draws as the exact one; a lower bound draws its plus");
    }

    let gapped = |gap: bool| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
        if gap {
            b.gap(H1936 + 40, Some(H1936 + 45), crate::Darkness::Gap, "Game not running");
        }
        b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 60, known(12))]);
        b.build().unwrap().into_model()
    };
    let (m, plain) = (gapped(true), gapped(false));
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    assert!(read(&m, &d.layout).iter().any(|x| x.1 == "gap" && x.2 == Shown::Missing));
    assert_ne!(words(&d), words(&draw(&kit, &plain, None, &ChartState::default(), 600.0, 240.0)), "a missing stretch is drawn");

    let share = |b_value: i64| {
        let mut b = TimeChartBuilder::share(H1936, H1936 + 100, "F", Format::Integer);
        b.line("A", who("A", 0)).readings([(H1936, known(10))]);
        b.line("B", who("B", 1)).readings([(H1936, known(b_value))]);
        b.build().unwrap().into_model()
    };
    let (m, plain) = (share(-4), share(4));
    let d = draw(&kit, &m, None, &ChartState::default(), 600.0, 240.0);
    assert!(has(&read(&m, &d.layout), "stack", "column", Shown::Withheld));
    assert_ne!(words(&d), words(&draw(&kit, &plain, None, &ChartState::default(), 600.0, 240.0)), "a withheld share column is drawn apart");
}

pub(super) fn kit_of(kit: &Kit) -> widget_core::testing::KeptKit<'_, TimeChart> {
    widget_core::testing::KeptKit {
        cx: kit.cx(),
        frame: widget_core::FrameContent::default(),
        subject: widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false },
        fractions: &[0.0, 1.0],
        layout: &summary,
        targets: &chart_targets,
        acted: &widget_core::testing::acts_through_intents,
        refused: &[],
        seed: 0,
    }
}

fn step(m: TimeChartModel) -> widget_core::testing::Step<TimeChartModel> {
    widget_core::testing::Step { model: Some((widget_core::model::Valid::new(m).unwrap(), None)), revision: 1, size: (700.0, 300.0), pokes: Vec::new() }
}

#[test]
fn the_kit_holds_facts_two_identical_panels_could_both_get_wrong() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 100, known(12))]);
    b.line("B", who("B", 1)).readings([(H1936, known(20)), (H1936 + 100, known(22))]);
    let m0 = b.build().unwrap().into_model();
    let after = |f: &dyn Fn(&mut crate::ChartStep<'_>)| {
        let mut st = m0.step(H1936 + 101).unwrap();
        f(&mut st);
        let mut m = widget_core::model::Valid::new(m0.clone()).unwrap();
        m.apply(&st.finish().unwrap()).unwrap();
        m.into_model()
    };
    let partial = after(&|st| {
        st.reading("A", &at_least(13));
    });
    let gap = after(&|st| {
        st.gap_begins(H1936 + 101, crate::Darkness::Gap, "Game not running");
    });
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 100, known(12))]);
    let without_b = b.build().unwrap().into_model();
    let drawn = |p: &widget_core::Panel<TimeChart>| p.drawn().into_iter().map(|d| (d.subject.to_string(), d.fact, d.shown)).collect::<Vec<_>>();
    let partial_head = |p: &widget_core::Panel<TimeChart>| if has(&drawn(p), "A", "end label", Shown::Exact) { Ok(()) } else { Err(format!("{:?}", drawn(p))) };
    let gap_missing = |p: &widget_core::Panel<TimeChart>| if drawn(p).iter().any(|x| x.1 == "gap" && x.2 == Shown::Missing) { Ok(()) } else { Err(format!("{:?}", drawn(p))) };
    let no_b = |p: &widget_core::Panel<TimeChart>| if drawn(p).iter().any(|x| x.0 == "B") || !drawn(p).iter().any(|x| x.0 == "A") { Err(format!("{:?}", drawn(p))) } else { Ok(()) };
    let facts: Vec<widget_core::testing::Expected<'_, TimeChart>> = vec![
        widget_core::testing::Expected {
            name: "a step that makes the head partial draws its end label plain",
            steps: vec![step(m0.clone()), step(partial)],
            holds: &partial_head,
        },
        widget_core::testing::Expected {
            name: "a gap begun in a step is drawn missing",
            steps: vec![step(m0.clone()), step(gap)],
            holds: &gap_missing,
        },
        widget_core::testing::Expected {
            name: "a removed line reports nothing",
            steps: vec![step(m0.clone()), step(without_b)],
            holds: &no_b,
        },
    ];
    let held = widget_core::testing::expected_facts_hold(&kit_of(&kit), &facts);
    assert!(held.is_ok(), "{held:?}");
}

struct Placeholder;

impl widget_core::ArtAtlas for Placeholder {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        Some(scene_marks::ArtId(1))
    }

    fn placeholder(&self, sprite: scene_marks::ArtId) -> bool {
        sprite == scene_marks::ArtId(1)
    }
}

pub(super) struct Placed;

impl widget_core::ArtAtlas for Placed {
    fn sprite(&self, _: &str, _: scene_marks::ArtSize) -> Option<scene_marks::ArtId> {
        Some(scene_marks::ArtId(2))
    }
}

#[test]
fn art_that_is_not_shown_is_a_placeholder_and_never_a_sentence() {
    let kit = Kit::new();
    let m = crowded();
    let body = Rect::new(0.0, 0.0, 800.0, 260.0);
    let named = |cx: &Ctx<'_>| {
        let l = TimeChart::layout(&m, None, &ChartState::default(), body, cx);
        let mut out = Out::new();
        TimeChart::marks(&m, &l, &ChartState::default(), cx, &mut out);
        let (build, _) = out.finish();
        let mut scene = Scene::new();
        scene.reconcile(build, Fades::NONE);
        let r = read(&m, &l);
        let series = scene.semantics().into_iter().find(|n| n.role == Role::Series && n.name == "German Reich").and_then(|n| n.value).map(|v| v.spoken).unwrap_or_default();
        let picture = |t: ChartTarget| TimeChart::tooltip(&m, &l, &t, None).map(|tip| tip.rows.iter().any(|r| r.label == "Picture" && matches!(&r.value, TipValue::NotRecorded))).unwrap_or(false);
        (has(&r, "GER", "flag", Shown::Missing), series.contains("GER picture not available"), picture(ChartTarget::Label(RowKey::from("GER"))), has(&r, "m1", "icon", Shown::Missing), picture(ChartTarget::Marker(RowKey::from("m1"))))
    };
    assert_eq!(named(&kit.cx()), (true, false, false, true, false), "art with no picture is reported in the reading and never said in the series node or a tooltip");
    assert_eq!(named(&kit.cx().with_art(&Placeholder)), (true, false, false, true, false), "art held only as a placeholder is reported the same way");
    assert_eq!(named(&kit.cx().with_art(&Placed)), (false, false, false, false, false), "placed art needs no name");
}

#[test]
fn the_overflow_legend_entry_counts_the_series_it_hides_as_a_fact() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Factories", Format::Integer);
    b.legend(true);
    for e in 0..40 {
        b.line(&format!("C{e:02}"), who(&format!("A country with a long name, number {e}"), (e % 20) as u8)).reading(H1936, known(10));
    }
    let m = b.build().unwrap().into_model();
    let d = draw(&kit, &m, None, &ChartState::default(), 420.0, 300.0);
    let (_, entries, hits) = d.layout.legend.clone().unwrap();
    let shown = hits.iter().filter(|(t, _)| matches!(t, ChartTarget::Legend(_))).count();
    let more = entries.last().unwrap();
    assert_eq!(more.label, format!("+{} More", 40 - shown), "the entry counts exactly the series the folded legend does not show");
    assert!(has(&read(&m, &d.layout), "legend", "more", Shown::Exact), "{:?}", read(&m, &d.layout));
    let one_folded = (2..40).find_map(|n| {
        let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Factories", Format::Integer);
        b.legend(true);
        for e in 0..n {
            b.line(&format!("C{e:02}"), who(&format!("A country with a long name, number {e}"), (e % 20) as u8)).reading(H1936, known(10));
        }
        let m = b.build().unwrap().into_model();
        let (_, entries, hits) = draw(&kit, &m, None, &ChartState::default(), 420.0, 300.0).layout.legend?;
        (entries.last()?.label == "+1 More").then_some((n, hits))
    });
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Stockpile", Format::Integer);
    b.legend(true);
    b.line("U", Who::new(widget_core::TextValue::NotRecorded(reason("No name for this equipment")), Paint::Series(0))).reading(H1936, known(3));
    b.line("T", who("Trucks", 1)).reading(H1936, known(2));
    let m = b.build().unwrap().into_model();
    let (_, entries, _) = draw(&kit, &m, None, &ChartState::default(), 800.0, 300.0).layout.legend.unwrap();
    assert_eq!(entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>(), [widget_core::missing::BLANK_VALUE, "Trucks"], "a series the recording does not name keeps its key, drawn as a dash");
    let (n, hits) = one_folded.expect("some series count folds exactly one series");
    assert!(hits.iter().any(|(t, _)| matches!(t, ChartTarget::LegendMore)), "a legend folding a single series still offers +1 More");
    assert_eq!(hits.iter().filter(|(t, _)| matches!(t, ChartTarget::Legend(_))).count(), n - 1, "and lists every other series");
}

#[test]
fn a_withheld_share_column_is_marked_not_left_blank() {
    let kit = Kit::new();
    let share = |a: Value| {
        let mut b = TimeChartBuilder::share(H1936, H1936 + 100, "F", Format::Integer);
        b.line("A", who("A", 0)).readings([(H1936, known(10)), (H1936 + 50, a)]);
        b.line("B", who("B", 1)).readings([(H1936, known(5)), (H1936 + 50, Value::NotApplicable(reason("No navy")))]);
        b.build().unwrap().into_model()
    };
    let (withheld, empty) = (share(known(-3)), share(Value::NotApplicable(reason("No navy"))));
    let d = draw(&kit, &withheld, None, &ChartState::default(), 700.0, 300.0);
    assert!(has(&read(&withheld, &d.layout), "stack", "column", Shown::Withheld));
    let covers = |d: &Drawn| hatches_in_data_hours(d).iter().any(|(a, z)| *a <= 70.0 + 1e-3 && *z >= 80.0 - 1e-3);
    let blank = draw(&kit, &empty, None, &ChartState::default(), 700.0, 300.0);
    assert!(!covers(&blank), "the twin draws nothing over hours 70 to 80");
    assert!(covers(&d), "a withheld column carries the mark for a value known to be withheld: {:?}", hatches_in_data_hours(&d));
    let zero = share(known(0));
    let z = draw(&kit, &zero, None, &ChartState::default(), 700.0, 300.0);
    assert!(has(&read(&zero, &z.layout), "stack", "column", Shown::Withheld), "a zero total has no shares to show: {:?}", read(&zero, &z.layout));
    assert!(covers(&z), "and is marked, not left blank: {:?}", hatches_in_data_hours(&z));
}

fn facts_of(rows: &[widget_core::tooltip::TipRow]) -> Vec<(String, TipValue, bool)> {
    rows.iter().map(|r| (r.label.clone(), r.value.clone(), r.indent)).collect()
}

#[test]
fn an_hour_hover_gives_each_drawn_points_facts_and_the_hover_only_lines_at_that_hour() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Occupied", Format::Integer);
    b.gap(H1936 + 70, Some(H1936 + 72), crate::Darkness::Gap, "Game not running");
    b.line("A", who("Arvenia", 0)).readings([(H1936, known(10)), (H1936 + 50, known(20))]).fact("States held", Format::Integer, [(H1936, known(3)), (H1936 + 50, known(5))]);
    b.line("B", who("Belmark", 1)).readings([(H1936, known(7))]).fact("States held", Format::Integer, [(H1936, Value::NotRecorded(reason("States unread")))]);
    b.line("C", who("Corvo", 2)).readings([(H1936, known(4))]);
    b.line_fact("C", "States held", Format::Integer, [(H1936, Value::NotApplicable(reason("Occupies nothing")))]);
    b.fact("Uncapped sum", Format::Integer, [(H1936, known(21)), (H1936 + 50, known(31))]);
    let m = b.build().unwrap().into_model();
    assert_eq!(TimeChartModel::from_bytes(&m.to_bytes()).unwrap(), m, "the facts round-trip through bytes");

    crate::model::FACT_READS.with(|c| c.set(0));
    let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
    let _ = draw(&kit, &m, None, &ChartState { hover: Some(H1936 + 60), ..ChartState::default() }, 700.0, 300.0);
    assert_eq!(crate::model::FACT_READS.with(std::cell::Cell::get), 0, "drawing, hovered or not, reads no fact");

    let tip = crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 60)).unwrap();
    assert_eq!(crate::model::FACT_READS.with(std::cell::Cell::get), 3 * 2 + 2, "one look-up per drawn line and fact label, and per label for the hover-only lines, at the hovered hour only");
    let rows = facts_of(&tip.rows);
    let fact = |line: usize| rows.iter().filter(|r| !r.2).nth(line).map(|r| r.0.clone());
    assert_eq!(fact(0).as_deref(), Some("Arvenia"));
    assert_eq!(rows[1], ("States held".to_owned(), TipValue::Figure("5".into()), true), "a point's fact follows it, indented: {rows:?}");
    assert_eq!(rows[2].0, "Belmark");
    assert!(rows[3].0 == "States held" && matches!(rows[3].1, TipValue::NotRecorded) && rows[3].2, "an unread fact is a dash: {rows:?}");
    assert_eq!(rows[4].0, "Corvo");
    assert_eq!(rows.len(), 6, "a fact that does not apply at the hour is no line: {rows:?}");
    assert_eq!(rows.last(), Some(&("Uncapped sum".to_owned(), TipValue::Figure("31".into()), false)), "a hover-only line closes the hover: {rows:?}");

    let early = facts_of(&crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 10)).unwrap().rows);
    assert!(early.contains(&("States held".to_owned(), TipValue::Figure("3".into()), true)), "each fact is read at the hovered hour: {early:?}");
    let dark = facts_of(&crate::tooltip(&m, &d.layout, &ChartTarget::Hour(H1936 + 71)).unwrap().rows);
    assert!(!dark.iter().any(|r| r.0 == "States held" || r.0 == "Uncapped sum"), "inside a recording gap no fact is carried over: {dark:?}");

    let mut step = m.step(H1936 + 101).unwrap();
    step.reading("A", &known(21)).fact("A", "States held", &known(6)).fact("", "Uncapped sum", &known(33)).fact("C", "Divisions", &known(9));
    let mut next = m.clone();
    next.change(&step.finish().unwrap()).unwrap();
    let rows = facts_of(&crate::tooltip(&next, &d.layout, &ChartTarget::Hour(H1936 + 101)).unwrap().rows);
    assert!(rows.contains(&("States held".to_owned(), TipValue::Figure("6".into()), true)), "a step adds a point's fact: {rows:?}");
    assert!(rows.contains(&("Divisions".to_owned(), TipValue::Figure("9".into()), true)), "a step may bring a new fact label: {rows:?}");
    assert_eq!(rows.last(), Some(&("Uncapped sum".to_owned(), TipValue::Figure("33".into()), false)), "{rows:?}");
    assert_eq!(TimeChartDelta::from_bytes(&m.diff(&next).to_bytes()).unwrap(), m.diff(&next), "the facts' delta round-trips");
}

#[test]
fn an_hour_hover_gives_a_lines_facts_from_the_exact_read_when_the_window_is_summarised() {
    let kit = Kit::new();
    let line = |facts: bool| {
        let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "Produced", Format::Integer);
        b.line("A", who("Arvenia", 0)).readings([(H1936, known(10)), (H1936 + 50, known(20))]);
        if facts {
            b.line_fact("A", "Zq-3", Format::Integer, [(H1936, known(4)), (H1936 + 50, known(6))]);
        }
        b.build().unwrap().into_model()
    };
    let (summarised, exact) = (line(false), line(true));
    let state = ChartState { hover: Some(H1936 + 60), ..ChartState::default() }.read(H1936 + 60, Ok(exact));
    let d = draw(&kit, &summarised, None, &state, 700.0, 300.0);
    let rows = facts_of(&crate::tooltip(&summarised, &d.layout, &ChartTarget::Hour(H1936 + 60)).unwrap().rows);
    assert!(rows.contains(&("Zq-3".to_owned(), TipValue::Figure("6".into()), true)), "a line's facts come from the exact read of the hovered hour, which a summarised window no longer holds: {rows:?}");
}

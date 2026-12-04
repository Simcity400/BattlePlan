use super::interaction::shown_panel;
use super::*;

fn at(year: i32, month: u8, day: u8, h: u8) -> i32 {
    engine_hour(GameDate { year, month, day, hour: h }).unwrap()
}

fn losses(origin: i32, head: i32, fold: bool, edit: impl FnOnce(&mut TimeChartBuilder)) -> TimeChartModel {
    let mut b = TimeChartBuilder::stacked(origin, head, "Manpower lost", Format::Integer);
    b.months(fold);
    edit(&mut b);
    b.build().unwrap().into_model()
}

fn spring_1940(edit: impl FnOnce(&mut TimeChartBuilder)) -> TimeChartModel {
    losses(at(1940, 1, 10, 1), at(1940, 4, 14, 9), true, |b| {
        b.line("G", who("Ground", 0)).readings([
            (at(1940, 1, 10, 1), known(40)),
            (at(1940, 1, 31, 24), known(120)),
            (at(1940, 2, 1, 1), known(0)),
            (at(1940, 2, 28, 24), known(500)),
            (at(1940, 3, 1, 1), known(0)),
            (at(1940, 3, 20, 5), known(75)),
            (at(1940, 4, 1, 1), known(0)),
            (at(1940, 4, 12, 3), known(30)),
        ]);
        b.line("A", who("Air", 1)).readings([(at(1940, 1, 10, 1), known(5)), (at(1940, 2, 1, 1), known(9)), (at(1940, 3, 1, 1), known(0)), (at(1940, 4, 1, 1), known(2))]);
        edit(b);
    })
}

fn labels(l: &ChartLayout) -> Vec<String> {
    l.months.as_ref().unwrap().slots.iter().filter_map(|s| s.label.as_ref().map(|x| x.text.clone())).collect()
}

fn bar(l: &ChartLayout, month: u8) -> Vec<(String, i64)> {
    let m = l.months.as_ref().unwrap();
    let col = m.cols.iter().find(|c| game_base::calendar::month_year(c.month).1 == month).unwrap();
    col.parts.iter().map(|p| (p.key.as_str().to_owned(), i64::try_from(p.value.trunc()).unwrap_or_default())).collect()
}

#[test]
fn month_bars_draw_each_calendar_months_closing_reading_on_a_month_axis_and_a_click_dates_the_month() {
    let kit = Kit::new();
    let m = spring_1940(|_| {});
    let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
    let l = &d.layout;
    let months = l.months.as_ref().expect("a month chart lays out months");
    assert_eq!(months.cols.iter().map(|c| game_base::calendar::month_year(c.month)).collect::<Vec<_>>(), [(1940, 1), (1940, 2), (1940, 3), (1940, 4)], "one bar per calendar month the chart shows");
    let feb = &months.cols[1];
    assert_eq!((feb.hour, feb.open), (at(1940, 2, 28, 24), false), "February closes on the 28th in the game's calendar, never the 29th");
    assert_eq!(bar(l, 2), [("G".to_owned(), 500), ("A".to_owned(), 9)], "a month's bar is each line's reading at the month's last hour");
    assert_eq!(bar(l, 3), [("G".to_owned(), 75), ("A".to_owned(), 0)]);
    assert!(months.cols[2].read && months.cols[2].parts[1].lo == months.cols[2].parts[1].hi, "a zero reading is read and stacks no height");
    let april = &months.cols[3];
    assert_eq!((april.open, april.hour, bar(l, 4)), (true, m.hour(), vec![("G".to_owned(), 30), ("A".to_owned(), 2)]), "the unfinished month shows its reading at the chart's hour");
    assert_eq!(labels(l), ["1940", "Feb", "Mar", "Apr"], "January is its year; the other months are named");
    assert!(months.slots.windows(2).all(|w| w[0].x1 == w[1].x0) && months.slots.iter().all(|s| s.bar.0 > s.x0 && s.bar.1 < s.x1), "months share the plot evenly, each bar inside its slot");
    assert!(l.labels.is_empty() && l.time_ticks.is_empty() && l.playhead.is_none() && l.stamps.chunks.is_empty(), "the hour axis, line ends and history chunks give way to the month axis");
    assert_eq!(l.axis.lo, 0.0);
    assert!(l.axis.hi >= 509.0, "the value axis holds the tallest stack: {}", l.axis.hi);
    let reading = TimeChart::drawn(&m, l);
    assert!(reading.iter().any(|x| &*x.subject == "G" && x.fact == "month" && x.shown == widget_core::Shown::Exact), "{reading:?}");

    let tip = crate::tooltip(&m, l, &ChartTarget::Hour(at(1940, 2, 10, 1))).expect("a month has a hover");
    assert_eq!(tip.title, "February 1940");
    let rows: Vec<(String, String)> = tip.rows.iter().map(|r| (r.label.clone(), format!("{:?}", r.value))).collect();
    assert!(rows.iter().any(|(label, v)| label == "Ground" && v.contains("500")) && rows.iter().any(|(label, v)| label == "Air" && v.contains('9')), "{rows:?}");
    assert!(rows.last().is_some_and(|(label, v)| label == crate::family::TOTAL && v.contains("509")), "the hover totals the month: {rows:?}");
    assert_eq!(crate::tooltip(&m, l, &ChartTarget::Hour(m.hour())).unwrap().title, "April 1940, to 14 April", "the unfinished month says how far it runs");

    let mut panel = shown_panel(&kit, m.clone(), (700.0, 300.0));
    let pl = panel.layout().unwrap().clone();
    let slot = pl.months.as_ref().unwrap().slots[1].clone();
    let inside = Point::new(f32::midpoint(slot.x0, slot.x1), pl.plot.centre().y);
    let _ = panel.pointer_move(&kit.cx(), inside);
    panel.rebuild(&kit.cx(), Fades::NONE);
    assert_eq!(panel.tooltip().map(|t| t.title), Some("February 1940".to_owned()), "hovering a month gives that month");
    let cx = kit.cx();
    let _ = panel.press(&cx, inside, widget_core::Button::Primary);
    let _ = panel.release(&cx, inside, widget_core::Button::Primary);
    panel.rebuild(&cx, Fades::NONE);
    let pinned = panel.tooltip().expect("the click pins the month");
    assert!(pinned.pinned && pinned.title == "February 1940" && pinned.hour == Some(at(1940, 2, 28, 24)), "a click is a dated activation of the month, at its last hour: {pinned:?}");
    let mut keyed = shown_panel(&kit, m, (700.0, 300.0));
    for (nav, title) in [(Nav::Home, "January 1940"), (Nav::Right, "February 1940"), (Nav::Right, "March 1940"), (Nav::Left, "February 1940")] {
        let _ = keyed.key(&cx, nav, Mods::default(), 0);
        keyed.rebuild(&cx, Fades::NONE);
        assert_eq!(keyed.tooltip().map(|t| t.title), Some(title.to_owned()), "the keys step month by month");
    }
}

#[test]
fn month_bars_take_the_chart_options_that_mean_something_on_months_and_refuse_the_rest_by_name() {
    let kit = Kit::new();
    let bounded = spring_1940(|b| {
        b.max(Fixed::integer(2_000)).log(true).end_labels(true);
    });
    let l = draw(&kit, &bounded, None, &ChartState::default(), 700.0, 300.0).layout;
    assert!(l.axis.hi >= 2_000.0, "an axis bound is the value axis: {}", l.axis.hi);
    assert!(l.scale == crate::Scale::Linear && l.log_refused.is_none(), "bars stand on zero, so the axis stays linear and says nothing");
    assert!(l.labels.is_empty(), "bars have no line ends");
    let recent = spring_1940(|b| {
        b.trailing_days(30);
    });
    let l = draw(&kit, &recent, None, &ChartState::default(), 700.0, 300.0).layout;
    assert_eq!(l.months.as_ref().unwrap().cols.iter().map(|c| game_base::calendar::month_year(c.month).1).collect::<Vec<_>>(), [3, 4], "a recent window shows the months it touches");
    let zoomed = ChartState { zoom: Some(crate::Zoom::Window(at(1940, 2, 3, 1), at(1940, 3, 2, 1))), ..ChartState::default() };
    let l = draw(&kit, &spring_1940(|_| {}), None, &zoomed, 700.0, 300.0).layout;
    assert_eq!(l.months.as_ref().unwrap().cols.iter().map(|c| game_base::calendar::month_year(c.month).1).collect::<Vec<_>>(), [2, 3], "a zoom shows the months it touches");

    let mut lines = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    lines.months(true);
    lines.line("A", who("A", 0)).readings([(H1936, known(1))]);
    assert!(matches!(lines.build(), Err(crate::BuildError::Refused(r)) if r.to_string().contains(crate::MONTH_FORM)), "month bars stack");
    let mut marked = TimeChartBuilder::stacked(H1936, H1936 + 100, "V", Format::Integer);
    marked.months(true);
    marked.line("A", who("A", 0)).readings([(H1936, known(1))]);
    marked.marker("m", H1936 + 50, "Event");
    assert!(matches!(marked.build(), Err(crate::BuildError::Refused(r)) if r.to_string().contains(crate::MONTH_MARKERS)), "month bars carry no markers");
    let m = spring_1940(|_| {});
    assert_eq!(TimeChartModel::from_bytes(&m.to_bytes()).unwrap(), m, "the month mode round-trips through bytes");
}

#[test]
fn month_bars_fold_long_unrecorded_runs_in_true_time_order_and_hatch_a_month_closing_in_a_gap() {
    let kit = Kit::new();
    let build = |fold: bool| {
        losses(at(1937, 1, 1, 1), at(1938, 3, 10, 1), fold, |b| {
            b.gap(at(1937, 3, 30, 1), Some(at(1937, 4, 2, 1)), crate::Darkness::Gap, "Game not running");
            b.line("G", who("Ground", 0)).readings([
                (at(1937, 1, 1, 1), known(10)),
                (at(1937, 2, 1, 1), known(20)),
                (at(1937, 4, 2, 2), known(30)),
                (at(1937, 5, 1, 1), Value::NotRecorded(reason("Combat log unread"))),
                (at(1938, 1, 1, 1), known(7)),
            ]);
        })
    };
    let folded = draw(&kit, &build(true), None, &ChartState::default(), 700.0, 300.0).layout;
    let m = folded.months.as_ref().unwrap();
    let march = m.slots.iter().find(|s| s.months.0 == game_base::calendar::month_index(at(1937, 3, 5, 1))).unwrap();
    assert!(m.cols[march.cols.0].dark.is_some(), "a month whose last hour is in a recording gap is hatched as the gap");
    let gap = m.cols[march.cols.0].dark.clone().unwrap();
    let tip = crate::tooltip(&build(true), &folded, &ChartTarget::Gap(gap)).unwrap();
    assert!(tip.title.starts_with(widget_core::missing::RECORDING_GAP) && tip.note.is_none(), "the gap says Recording gap with its dates and no reason: {tip:?}");
    let fold = m.slots.iter().find(|s| s.folded()).expect("eight unrecorded months fold into one slot");
    assert_eq!((game_base::calendar::month_year(fold.months.0), game_base::calendar::month_year(fold.months.1)), ((1937, 5), (1937, 12)));
    assert!(fold.x1 - fold.x0 < m.slots[0].x1 - m.slots[0].x0, "a fold is narrower than a month");
    assert!(labels(&folded).contains(&"1937".to_owned()) && labels(&folded).contains(&"1938".to_owned()), "{:?}", labels(&folded));
    let tip = crate::tooltip(&build(true), &folded, &ChartTarget::Hour(at(1937, 8, 1, 1))).unwrap();
    assert_eq!(tip.title, "May 1937 \u{2013} Dec 1937", "the fold's hover names its months");
    let reading = TimeChart::drawn(&build(true), &folded);
    assert!(reading.iter().any(|x| x.fact == "column" && x.shown == widget_core::Shown::Missing) && reading.iter().any(|x| x.fact == "gap"), "{reading:?}");

    let true_time = draw(&kit, &build(false), None, &ChartState::default(), 700.0, 300.0).layout;
    let t = true_time.months.as_ref().unwrap();
    assert!(t.slots.iter().all(|s| !s.folded()) && t.slots.len() == t.cols.len(), "true time keeps every month at full width");
    assert!(t.slots.windows(2).all(|w| (w[0].x1 - w[0].x0 - (w[1].x1 - w[1].x0)).abs() < 0.01));
}

#[test]
fn an_unchanged_month_frame_builds_nothing_and_a_step_at_1500_lines_rebuilds_only_the_open_month() {
    let kit = Kit::new();
    let cx = kit.cx();
    let (origin, head) = (at(1938, 1, 1, 1), at(1939, 12, 20, 1));
    let mut b = TimeChartBuilder::stacked(origin, head, "Manpower lost", Format::Integer);
    b.months(true);
    for i in 0..1_500usize {
        let key = format!("K{i:04}");
        let readings: Vec<(i32, Value)> = (0..24).map(|k| (game_base::calendar::month_first_hour(game_base::calendar::month_index(origin) + k), known(1 + (i as i64 + i64::from(k)) % 7))).collect();
        b.line(&key, who(&key, (i % 20) as u8)).readings(readings);
    }
    let m = b.build().unwrap();
    let subject = widget_core::body::Subject { subject: "countries".into(), things: "losses".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "Losses".into(), ..widget_core::FrameContent::default() };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, (720.0, 360.0));
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(m.clone(), None);
    panel.rebuild(&cx, Fades::NONE);
    let _ = panel.patch();
    panel.set_model(m.clone(), None);
    panel.rebuild(&cx, Fades::NONE);
    let r = panel.scene().last_reconcile();
    assert_eq!((r.groups_kept, r.records_built), (r.groups, 0), "an unchanged month frame builds nothing: {r:?}");
    let _ = panel.patch();
    let stamps = |p: &widget_core::Panel<TimeChart>| p.layout().unwrap().months.as_ref().unwrap().slots.iter().map(|s| s.stamp).collect::<Vec<_>>();
    let before = stamps(&panel);
    let mut stepped = m;
    let mut st = stepped.step(head + 1).unwrap();
    st.reading("K0007", &known(4));
    stepped.apply(&st.finish().unwrap()).unwrap();
    panel.set_model(stepped.clone(), None);
    panel.rebuild(&cx, Fades::NONE);
    let after = stamps(&panel);
    assert_eq!(after.len(), before.len());
    assert!(after[..after.len() - 1] == before[..before.len() - 1] && after.last() != before.last(), "a step that changes the open month redraws that month alone");
    let _ = panel.patch();
    let mut quiet = stepped.clone();
    let st = quiet.step(head + 2).unwrap();
    quiet.apply(&st.finish().unwrap()).unwrap();
    panel.set_model(quiet, None);
    panel.rebuild(&cx, Fades::NONE);
    let r = panel.scene().last_reconcile();
    assert_eq!(stamps(&panel), after, "a quiet hour keeps every month");
    assert!(r.records_built <= 64, "a quiet hour at 1,500 lines builds almost nothing: {r:?}");
}

#[test]
fn worked_example_a_view_gives_each_month_its_closing_and_steps_the_open_month_across_a_month_end() {
    use game_base::calendar::{month_index, month_last_hour};
    let kit = Kit::new();
    let start = at(1939, 9, 1, 1);
    let first = month_index(start);
    let closings: [(i32, [i64; 3]); 3] = [(first, [120, 4, 0]), (first + 1, [950, 10, 3]), (first + 2, [300, 0, 1])];
    let head = at(1939, 11, 18, 6);
    let mut b = TimeChartBuilder::stacked(start, head, "Manpower lost", Format::Integer);
    b.months(true);
    for (part, name) in ["Ground", "Air", "Navy"].into_iter().enumerate() {
        b.line(name, who(name, part as u8)).readings(closings.iter().map(|(month, values)| (month_last_hour(*month).min(head), known(values[part]))));
    }
    let mut m = b.build().unwrap();
    let mut st = m.step(head + 1).unwrap();
    st.reading("Ground", &known(340));
    m.apply(&st.finish().unwrap()).unwrap();
    let close = month_last_hour(first + 2);
    let mut st = m.step(close + 1).unwrap();
    st.reading_at("Ground", close, &known(410));
    for (name, value) in [("Ground", 6), ("Air", 0), ("Navy", 0)] {
        st.reading_at(name, close + 1, &known(value));
    }
    m.apply(&st.finish().unwrap()).unwrap();
    let l = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0).layout;
    let months = l.months.as_ref().unwrap();
    let totals: Vec<(u8, Vec<i64>, bool)> = months.cols.iter().map(|c| (game_base::calendar::month_year(c.month).1, c.parts.iter().map(|p| i64::try_from(p.value.trunc()).unwrap_or_default()).collect(), c.open)).collect();
    assert_eq!(totals, [(9, vec![120, 4, 0], false), (10, vec![950, 10, 3], false), (11, vec![410, 0, 1], false), (12, vec![6, 0, 0], true)], "each month shows the reading in force at its last hour; the new month opens with its own readings");
}

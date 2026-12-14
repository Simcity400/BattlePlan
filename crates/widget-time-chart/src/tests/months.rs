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
    l.months.as_ref().unwrap().slots.iter().flat_map(|s| s.labels.iter().map(|x| x.text.clone())).collect()
}

fn bar(l: &ChartLayout, month: u8) -> Vec<(String, i64)> {
    let m = l.months.as_ref().unwrap();
    let col = m.cols.iter().find(|c| game_base::calendar::month_year(c.month).1 == month).unwrap();
    col.parts.iter().map(|p| (p.key.as_str().to_owned(), i64::try_from(p.value.measured().unwrap().trunc()).unwrap_or_default())).collect()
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
    assert_eq!(labels(l), ["Jan", "1940", "Feb", "Mar", "Apr"], "every month is named, its year under January");
    assert!(months.slots.windows(2).all(|w| w[0].x1 == w[1].x0) && months.slots.iter().all(|s| s.bar.0 > s.x0 && s.bar.1 < s.x1), "months share the plot evenly, each bar inside its slot");
    assert!(l.labels.is_empty() && l.time_ticks.is_empty() && l.playhead.is_none() && l.stamps.chunks.is_empty(), "the hour axis, line ends and history chunks give way to the month axis");
    assert_eq!(l.axis.lo, 0.0);
    assert!(l.axis.hi >= 509.0, "the value axis holds the tallest stack: {}", l.axis.hi);
    let reading = TimeChart::drawn(&m, l);
    assert!(reading.iter().any(|x| &*x.subject == "G" && x.fact == "month" && x.shown == widget_core::Shown::Exact), "{reading:?}");

    let tip = crate::tooltip(&m, l, &ChartTarget::Hour(at(1940, 2, 10, 1))).expect("a month has a hover");
    assert_eq!(tip.title, "February 1940");
    assert!(tip.hour.is_none() && tip.rows.iter().all(|r| r.hour.is_none()), "the month names its card; no row or heading is dated to the hour it closes on: {tip:?}");
    let rows: Vec<(String, String)> = tip.rows.iter().map(|r| (r.label.clone(), format!("{:?}", r.value))).collect();
    assert!(rows.iter().any(|(label, v)| label == "Ground" && v.contains("500")) && rows.iter().any(|(label, v)| label == "Air" && v.contains('9')), "{rows:?}");
    assert!(rows.first().is_some_and(|(label, v)| label == crate::family::TOTAL && v.contains("509")), "the hover leads with the month's total: {rows:?}");
    assert_eq!(crate::tooltip(&m, l, &ChartTarget::Hour(m.hour())).unwrap().title, "April 1940 \u{b7} So Far", "the unfinished month says So Far");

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
    assert_eq!(panel.tooltip(), None, "a click hides the card until the pointer reaches another target");
    let _ = panel.pointer_move(&cx, Point::new(inside.x, pl.plot.y1 + 400.0));
    let _ = panel.pointer_move(&cx, inside);
    panel.rebuild(&cx, Fades::NONE);
    assert!(panel.tooltip().is_some_and(|tip| tip.title == "February 1940"), "a click on a month with no year to open pins nothing: back on it, its card is as before");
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
fn a_month_with_no_reading_of_its_own_draws_nothing_and_never_repeats_an_earlier_months_figure() {
    use game_base::calendar::{month_index, month_last_hour};
    let kit = Kit::new();
    let (origin, head) = (at(1936, 9, 1, 1), at(1941, 1, 1, 1));
    let build = |yearly: bool| {
        losses(origin, head, true, |b| {
            b.by_year(yearly);
            let (sep, oct) = (month_index(origin), month_index(origin) + 1);
            b.line("G", who("Ground", 0)).readings([(month_last_hour(sep), known(323)), (month_last_hour(oct), known(113))]);
            b.line("A", who("Air", 1)).readings([(month_last_hour(sep), known(0)), (month_last_hour(oct), Value::NotRecorded(reason("Combat log unread")))]);
        })
    };
    let l = draw(&kit, &build(false), None, &ChartState::default(), 900.0, 300.0).layout;
    let months = l.months.as_ref().unwrap();
    assert_eq!(bar(&l, 10)[..1], [("G".to_owned(), 113)], "October draws its own reading");
    let later: Vec<_> = months.cols.iter().filter(|c| c.month > month_index(origin) + 1).collect();
    assert!(!later.is_empty() && later.iter().all(|c| !c.read && c.parts.is_empty() && c.missing.is_empty()), "a month the chart holds no reading for draws nothing, never October's 113 again");
    assert!(months.slots.iter().any(|s| s.folded() && s.months.1 == month_index(head)), "the unrecorded run folds to the chart's hour");
    let tip = crate::tooltip(&build(false), &l, &ChartTarget::Hour(at(1939, 6, 1, 1))).unwrap();
    assert_eq!(tip_rows(&tip), [("Total", "Not Recorded"), ("Ground", "Not Recorded"), ("Air", "Not Recorded")].map(|(a, b)| (a.to_owned(), b.to_owned())), "the hover never repeats October's figure either");

    let l = draw(&kit, &build(true), None, &ChartState::default(), 900.0, 300.0).layout;
    let years = &l.months.as_ref().unwrap().cols;
    assert_eq!(years.iter().map(|c| (c.year(), c.read)).collect::<Vec<_>>(), [(1936, true), (1937, false), (1938, false), (1939, false), (1940, false), (1941, false)], "a year with no month of its own is not drawn");
    assert_eq!(bar(&l, 9), [("G".to_owned(), 436)], "1936 sums September and October once each; Air's unread October leaves its year not recorded");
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
    let totals: Vec<(u8, Vec<i64>, bool)> = months.cols.iter().map(|c| (game_base::calendar::month_year(c.month).1, c.parts.iter().map(|p| i64::try_from(p.value.measured().unwrap().trunc()).unwrap_or_default()).collect(), c.open)).collect();
    assert_eq!(totals, [(9, vec![120, 4, 0], false), (10, vec![950, 10, 3], false), (11, vec![410, 0, 1], false), (12, vec![6, 0, 0], true)], "each month shows the reading in force at its last hour; the new month opens with its own readings");
}

fn war_years(yearly: bool, head: i32) -> TimeChartModel {
    use game_base::calendar::{month_index, month_last_hour};
    let start = at(1940, 1, 1, 1);
    losses(start, head, true, |b| {
        b.by_year(yearly);
        let months: Vec<i32> = (month_index(start)..=month_index(head)).collect();
        let close = |m: i32| month_last_hour(m).min(head);
        b.line("G", who("Ground", 0)).readings(months.iter().map(|&m| (close(m), known(100))));
        b.line("A", who("Air", 1)).readings(months.iter().map(|&m| {
            let unread = game_base::calendar::month_year(m) == (1941, 3);
            (close(m), if unread { Value::NotRecorded(reason("Combat log unread")) } else { known(10) })
        }));
        b.line("N", who("Navy", 2)).readings(months.iter().map(|&m| (close(m), known(if game_base::calendar::month_year(m).0 == 1942 { 5 } else { 0 }))));
        b.line("T", who("Tactical", 3)).readings(months.iter().map(|&m| (close(m), known(0))));
    })
}

fn tip_rows(tip: &widget_core::tooltip::Tooltip) -> Vec<(String, String)> {
    tip.rows
        .iter()
        .map(|r| {
            let v = match &r.value {
                TipValue::Figure(f) | TipValue::Partial { figure: f, .. } => f.clone(),
                TipValue::NotRecorded(_) => "Not Recorded".to_owned(),
                other => format!("{other:?}"),
            };
            (r.label.clone(), v)
        })
        .collect()
}

#[test]
fn yearly_columns_sum_each_parts_months_and_a_part_with_any_unrecorded_month_is_not_recorded_for_its_year() {
    let kit = Kit::new();
    let head = at(1942, 4, 14, 9);
    let m = war_years(true, head);
    let l = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0).layout;
    let months = l.months.as_ref().expect("a yearly chart lays out columns");
    assert_eq!(months.columns, crate::months::Columns::Years);
    let years: Vec<(i32, bool)> = months.cols.iter().map(|c| (c.year(), c.open)).collect();
    assert_eq!(years, [(1940, false), (1941, false), (1942, true)], "one column per year; the year in progress is open");
    assert_eq!(bar(&l, 1), [("G".to_owned(), 1_200), ("A".to_owned(), 120), ("N".to_owned(), 0), ("T".to_owned(), 0)], "a whole year sums its twelve months");
    let y1941 = &months.cols[1];
    assert_eq!(y1941.parts.iter().map(|p| (p.key.as_str(), i64::try_from(p.value.measured().unwrap().trunc()).unwrap())).collect::<Vec<_>>(), [("G", 1_200), ("N", 0), ("T", 0)], "Air lost March 1941, so its year draws no partial sum");
    assert_eq!(y1941.missing.iter().map(RowKey::as_str).collect::<Vec<_>>(), ["A"]);
    assert_eq!(labels(&l), ["1940", "1941", "1942"]);

    let tip = crate::tooltip(&m, &l, &ChartTarget::Hour(at(1941, 6, 1, 1))).expect("a year has a hover");
    assert_eq!(tip.title, "1941");
    assert_eq!(
        tip_rows(&tip),
        [("Total", "Not Recorded"), ("Ground", "1,200"), ("Air", "Not Recorded"), ("Navy", "0")].map(|(a, b)| (a.to_owned(), b.to_owned())),
        "Total first, a recorded zero shows 0 for a series the chart draws, and a series drawn nowhere in the window, which the legend leaves out, is not listed"
    );
    assert!(l.legend.as_ref().is_none_or(|(_, entries, _)| entries.iter().all(|e| e.label != "Tactical")), "the legend leaves out the series drawn nowhere, as the card does");
    assert_eq!(tip.note, None, "a hover says no more than the data");
    assert!(tip.title_seen, "the axis already names 1941 under the column, so the card does not say it again");
    let whole = crate::tooltip(&m, &l, &ChartTarget::Hour(at(1940, 6, 1, 1))).expect("a year has a hover");
    assert!(whole.title_seen && tip_rows(&whole).iter().all(|(_, v)| v != "0"), "a whole year leaves out the parts it holds none of, which its column already shows by drawing nothing: {:?}", tip_rows(&whole));
    let open = crate::tooltip(&m, &l, &ChartTarget::Hour(head)).unwrap();
    assert_eq!(open.title, "1942 \u{b7} So Far");
    assert_eq!(tip_rows(&open)[0], ("Total".to_owned(), "460".to_owned()), "the open year sums January to the chart's hour: 4 \u{d7} 115");
    let totals: Vec<&str> = months.totals.iter().map(|t| t.text.as_str()).collect();
    assert_eq!(totals, ["1,320", "460 So Far"], "each year's total stands above its column, the open year's saying So Far beside it; a year with a part not recorded gives none");
    assert!(months.so_far.is_none(), "So Far is said once, on the open year's total");

    let closed = war_years(true, at(1941, 12, 31, 24));
    let l = draw(&kit, &closed, None, &ChartState::default(), 700.0, 300.0).layout;
    assert!(l.months.as_ref().unwrap().cols.iter().all(|c| !c.open) && l.months.as_ref().unwrap().so_far.is_none(), "a year closes at its last hour");
}

#[test]
fn a_click_on_a_year_drills_into_its_months_and_the_back_chip_or_escape_returns_to_all_years() {
    let kit = Kit::new();
    let cx = kit.cx();
    let m = war_years(true, at(1942, 4, 14, 9));
    let mut panel = shown_panel(&kit, m, (700.0, 300.0));
    let slot = panel.layout().unwrap().months.as_ref().unwrap().slots[1].clone();
    let inside = Point::new(f32::midpoint(slot.x0, slot.x1), panel.layout().unwrap().plot.centre().y);
    let _ = panel.pointer_move(&cx, inside);
    panel.rebuild(&cx, Fades::NONE);
    let _ = panel.press(&cx, inside, widget_core::Button::Primary);
    let intents = panel.release(&cx, inside, widget_core::Button::Primary);
    panel.rebuild(&cx, Fades::NONE);
    assert!(intents.is_empty(), "{intents:?}");
    assert_eq!(panel.state().drill, Some(1941));
    let months = panel.layout().unwrap().months.as_ref().unwrap();
    assert_eq!(months.columns, crate::months::Columns::Year(1941));
    assert_eq!(months.cols.iter().map(|c| game_base::calendar::month_year(c.month)).collect::<Vec<_>>(), (1..=12).map(|mo| (1941, mo)).collect::<Vec<_>>(), "the drilled year shows its twelve months");
    assert_eq!(labels(panel.layout().unwrap())[..3], ["Jan", "Feb", "Mar"]);
    let drill = TimeChart::back(panel.model().map(|m| &**m), panel.state()).expect("a drilled year");
    assert_eq!((drill.title("V"), drill.back("V"), drill.path("V")), ("V In 1941".to_owned(), "Back To V".to_owned(), "V \u{203a} 1941".to_owned()), "the drilled title names the year and the back button steps back to the widget");
    assert_eq!(panel.drilled_root().map(|(root, _)| root), Some(vec!["y:1941".to_owned(), "n:1941".to_owned()]), "the widget added from the year is rooted at it and names it for its title");
    let crumbs: Vec<String> = panel.semantics().into_iter().filter(|n| n.name == "Back To V").map(|n| n.name).collect();
    assert_eq!(crumbs.len(), 2, "the back button and the foot's first crumb both step back to all years");
    let back = panel.semantics().into_iter().find(|n| n.name == "Back To V").expect("the back button takes the icon's slot");
    let _ = panel.activate(&cx, back.key);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!((panel.state().drill, panel.layout().unwrap().months.as_ref().unwrap().columns), (None, crate::months::Columns::Years));

    let _ = panel.press(&cx, inside, widget_core::Button::Primary);
    let _ = panel.release(&cx, inside, widget_core::Button::Primary);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.state().drill, Some(1941));
    let _ = panel.key(&cx, Nav::Escape, Mods::default(), 0);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.state().drill, None, "Escape returns to all years");
}

#[test]
fn by_month_columns_show_every_month_with_month_labels_and_each_year_under_january() {
    let kit = Kit::new();
    let m = war_years(false, at(1942, 4, 14, 9));
    let l = draw(&kit, &m, None, &ChartState::default(), 1_400.0, 300.0).layout;
    let months = l.months.as_ref().unwrap();
    assert_eq!((months.columns, months.cols.len()), (crate::months::Columns::Months, 28));
    let rows: Vec<(String, u8)> = months.slots.iter().flat_map(|s| s.labels.iter().map(|x| (x.text.clone(), x.row))).collect();
    assert!(rows.contains(&("Jan".to_owned(), 0)) && rows.contains(&("Feb".to_owned(), 0)), "{rows:?}");
    assert_eq!(rows.iter().filter(|(_, row)| *row == 1).map(|(t, _)| t.as_str()).collect::<Vec<_>>(), ["1940", "1941", "1942"], "each year sits under its January");
    let narrow = draw(&kit, &war_years(true, at(1942, 4, 14, 9)), None, &ChartState { drill: Some(1941), ..ChartState::default() }, 360.0, 300.0).layout;
    assert_eq!(labels(&narrow)[..2], ["J", "F"], "a narrow drilled year shortens months to their initials");
    let narrow = draw(&kit, &war_years(true, at(1942, 4, 14, 9)), None, &ChartState::default(), 360.0, 300.0).layout;
    assert_eq!(labels(&narrow), ["'40", "'41", "'42"], "a narrow chart shortens years");
}

#[test]
fn a_month_total_with_no_reading_shown_is_not_recorded_and_a_recorded_zero_stays_zero() {
    let (origin, head) = (at(1940, 1, 10, 1), at(1940, 4, 14, 9));
    let said = |model: &TimeChartModel| {
        let total = crate::months::total(model, None, crate::layout::window_of(model, None)).expect("month columns have a foot total");
        (total.words(false).into_iter().map(|(t, _)| t).collect::<Vec<_>>(), total.value)
    };
    let unread = losses(origin, head, true, |b| {
        b.line("F", who("Factories", 0));
    });
    let (words, value) = said(&unread);
    assert_eq!(words, ["Total", "Not Recorded"], "a series with no reading in any month shown has no sum, never Total 0");
    assert!(matches!(value, Value::NotRecorded(_)), "the foot keeps the reason the whole is missing: {value:?}");
    let none = losses(origin, head, true, |_| {});
    assert_eq!(said(&none).0, ["Total", "Not Recorded"], "with no parts at all the whole is not recorded either");
    let zero = losses(origin, head, true, |b| {
        b.line("F", who("Factories", 0)).readings([(at(1940, 1, 31, 24), known(0)), (at(1940, 2, 28, 24), known(0)), (at(1940, 3, 31, 24), known(0)), (at(1940, 4, 14, 9), known(0))]);
    });
    assert_eq!(said(&zero), (vec!["Total".to_owned(), "0".to_owned()], Value::known(Fixed::ZERO)), "months recorded as zero add up to a real zero");
    let quiet = losses(origin, head, true, |b| {
        b.quiet_months(game_base::calendar::month_index(origin), game_base::calendar::month_index(head));
    });
    assert_eq!(said(&quiet), (vec!["Total".to_owned(), "0".to_owned()], Value::known(Fixed::ZERO)), "a chart with no part because every month was read and held nothing totals a real zero");
}

#[test]
fn partial_months_keep_their_bounds_and_reasons_in_tooltip_totals_and_annual_parts() {
    let kit = Kit::new();
    let (jan, feb) = (at(1940, 1, 31, 24), at(1940, 2, 28, 24));
    for bound in [Bound::AtLeast, Bound::Partial] {
        let why = reason("Some spending was not recorded");
        let first = Value::partial(Fixed::integer(50), why.clone(), bound);
        let rows = |yearly, hour| {
            let model = losses(at(1940, 1, 15, 1), feb, true, |b| {
                b.by_year(yearly);
                b.line("new", who("New", 0)).readings([(jan, first.clone()), (feb, known(20))]);
                b.line("refit", who("Refit", 1)).readings([(jan, known(10)), (feb, known(0))]);
            });
            let l = draw(&kit, &model, None, &ChartState::default(), 700.0, 300.0).layout;
            let total = crate::months::total(&model, None, l.window).unwrap();
            assert_eq!(total.value, Value::partial(Fixed::integer(80), why.clone(), bound));
            crate::tooltip(&model, &l, &ChartTarget::Hour(hour)).unwrap().rows.into_iter().map(|r| r.value).collect::<Vec<_>>()
        };
        let part = |n| TipValue::Partial { figure: if bound == Bound::AtLeast { format!("At least {n}") } else { format!("{n}") }, reason: why.clone(), bound };
        let exact = |n: i32| TipValue::Figure(n.to_string());
        assert_eq!(rows(false, jan), [part(60), part(50), exact(10)]);
        assert_eq!(rows(false, feb), [exact(20), exact(20), exact(0)]);
        assert_eq!(rows(true, feb), [part(80), part(70), exact(10)]);
    }
}

#[test]
fn a_year_missing_months_is_at_least_its_sum_and_months_before_a_country_existed_are_not_gaps() {
    use game_base::calendar::{month_index, month_last_hour};
    let kit = Kit::new();
    let (origin, head) = (at(1936, 1, 1, 1), at(1936, 12, 31, 24));
    let july = month_index(at(1936, 7, 1, 1));
    let build = |yearly: bool, gap: bool| {
        losses(origin, head, true, |b| {
            b.by_year(yearly);
            let read: Vec<i32> = (july..july + 6).filter(|m| !gap || ![july + 2, july + 3].contains(m)).collect();
            b.line("S", who("Spain", 0)).readings(read.iter().map(|&m| (month_last_hour(m), known(100))));
        })
    };
    let year_tip = |model: &TimeChartModel| {
        let l = draw(&kit, model, None, &ChartState::default(), 700.0, 300.0).layout;
        crate::tooltip(model, &l, &ChartTarget::Hour(at(1936, 9, 1, 1))).expect("the year has a hover").rows[0].value.clone()
    };
    assert_eq!(year_tip(&build(true, false)), TipValue::Figure("600".to_owned()), "the months before the country existed are no gap, so its year is whole");
    assert!(
        matches!(year_tip(&build(true, true)), TipValue::Partial { figure, reason, bound: Bound::AtLeast } if figure.starts_with('\u{2265}') && figure.contains("400") && reason.as_str() == crate::family::YEAR_PART_UNREAD),
        "a year whose September and October were not read is at least the months it holds, never a plain total"
    );
    let year = year_tip(&build(true, true));
    assert!(!year.printed().0.contains('\u{b7}'), "a year shown as at least its months adds no mark that part is missing: {:?}", year.printed());

    let monthly = build(false, false);
    let l = draw(&kit, &monthly, None, &ChartState::default(), 900.0, 300.0).layout;
    let months = l.months.as_ref().unwrap();
    assert!(months.cols.iter().filter(|c| c.month < july).all(|c| c.outside && !c.read), "January to June 1936 are outside the country's existence");
    assert!(months.cols.iter().filter(|c| c.month >= july).all(|c| !c.outside && c.read));
    let before = crate::tooltip(&monthly, &l, &ChartTarget::Hour(at(1936, 3, 1, 1))).expect("a month before the country existed has a hover");
    assert!(before.rows.iter().all(|r| r.value == TipValue::NotApplicable(widget_core::value::Reason::from(crate::family::OUTSIDE))), "and says so, not that it was unread: {:?}", before.rows);
    let gapped = build(false, true);
    let l = draw(&kit, &gapped, None, &ChartState::default(), 900.0, 300.0).layout;
    assert!(l.months.as_ref().unwrap().cols.iter().filter(|c| c.month == july + 2).all(|c| !c.outside && !c.read), "a month the country was not read in is unread, not outside it");
}

#[test]
fn an_unread_month_run_is_a_hatched_band_named_in_the_key_a_lower_bound_keeps_its_bar_under_hatching_and_a_zero_stays_zero() {
    let kit = Kit::new();
    let m = losses(at(1940, 1, 1, 1), at(1940, 10, 14, 9), true, |b| {
        b.line("G", who("Ground", 0)).readings([
            (at(1940, 1, 31, 24), known(100)),
            (at(1940, 2, 28, 24), known(0)),
            (at(1940, 3, 31, 24), Value::partial(Fixed::integer(50), reason("Some divisions unread"), Bound::AtLeast)),
        ]);
    });
    let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
    let l = &d.layout;
    let months = l.months.as_ref().unwrap();
    let slot = |month: u8| months.slots.iter().find(|s| game_base::calendar::month_year(s.months.0).1 == month).unwrap();
    let (jan, feb, mar) = (slot(1), slot(2), slot(3));
    let fold = months.slots.iter().find(|s| s.folded()).expect("April to October fold");
    assert!(!months.unread(jan) && !months.short(jan) && !months.unread(feb) && !months.short(feb), "a whole month and a recorded zero are plain bars");
    assert!(months.cols[feb.cols.0].read && months.cols[feb.cols.0].extent() == (0.0, 0.0), "a recorded zero is read and stands at zero");
    assert!(months.short(mar) && !months.unread(mar), "a partly recorded month keeps its bar as a lower bound");
    assert!(months.unread(fold), "the folded run is unread");

    let hatches: Vec<Rect> = presented(&d).into_iter().filter(|(r, _)| r.kind == kind::HATCH).map(|(r, _)| Rect::new(r.a[0], r.a[1], r.a[2], r.a[3])).collect();
    let near = |a: f32, b: f32| (a - b).abs() < 0.5;
    let covers = |x0: f32, x1: f32| hatches.iter().any(|r| near(r.x0, x0) && near(r.x1, x1));
    assert!(covers(fold.x0, fold.x1) && hatches.iter().any(|r| near(r.x0, fold.x0) && near(r.y0, l.plot.y0) && near(r.y1, l.plot.y1)), "the unread run is hatched across its whole slot, a band and not a bar: {hatches:?}");
    assert!(covers(mar.bar.0, mar.bar.1) && hatches.iter().any(|r| near(r.x0, mar.bar.0) && near(r.y0, l.y_px(50.0))), "the lower bound is hatched over its own bar at its figure: {hatches:?}");
    assert!(!hatches.iter().any(|r| r.x1 > jan.x0 && r.x0 < feb.x1 && r.y1 > l.plot.y0), "a whole month and a recorded zero carry no hatching: {hatches:?}");
    let ground = kit.cx().ink(kit.cx().styles.missing.hatch_ground).0;
    assert!(!presented(&d).iter().any(|(r, _)| r.kind == kind::RECT && r.color == ground), "no unread month is a plain grey column");

    let (_, entries, hits) = l.legend.as_ref().expect("the key names the hatching");
    assert!(entries.last().is_some_and(crate::months::is_unread_entry) && hits.iter().any(|(t, _)| *t == ChartTarget::Unread), "{entries:?}");
    let key = crate::tooltip(&m, l, &ChartTarget::Unread).expect("the key's hover lists the spans");
    let rows = tip_rows(&key);
    assert!(rows.iter().any(|(t, v)| t == "Apr 1940 \u{2013} Oct 1940" && v == "Not Recorded"), "{rows:?}");
    assert!(rows.iter().any(|(t, v)| t == "March 1940" && v.starts_with('\u{2265}') && v.contains("50")), "{rows:?}");
    assert!(!rows.iter().any(|(t, _)| t == "January 1940" || t == "February 1940"), "{rows:?}");
    let hover = crate::tooltip(&m, l, &ChartTarget::Hour(at(1940, 6, 1, 1))).unwrap();
    assert_eq!(hover.title, "Apr 1940 \u{2013} Oct 1940", "hovering or stepping onto the run names its dates");
    let reading = TimeChart::drawn(&m, l);
    assert!(reading.iter().any(|x| x.fact == "lower bound" && x.shown == widget_core::Shown::Missing), "{reading:?}");
    let total = crate::months::total(&m, None, crate::layout::window_of(&m, None)).unwrap();
    assert!(matches!(total.value, Value::Partial { bound: Bound::AtLeast, .. }), "a partial month makes the total a lower bound: {:?}", total.value);
}

#[test]
fn a_month_chart_keys_only_the_parts_it_draws() {
    let kit = Kit::new();
    let m = spring_1940(|b| {
        b.line("R", who("Repairs", 2)).readings([(at(1940, 1, 10, 1), known(0)), (at(1940, 4, 1, 1), known(0))]);
    });
    let d = draw(&kit, &m, None, &ChartState::default(), 700.0, 300.0);
    let (_, entries, _) = d.layout.legend.expect("a month chart keys its parts");
    let names: Vec<&str> = entries.iter().map(|e| e.label.as_str()).collect();
    assert!(names.contains(&"Ground") && names.contains(&"Air") && !names.contains(&"Repairs"), "a part that stays at zero draws nothing, so the key does not list it: {names:?}");
}

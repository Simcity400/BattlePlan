use widget_core::format::{FormatOptions, Formatted, format_value};

use super::*;

fn at_least(v: Fixed, why: &str) -> Value {
    Value::partial(v, reason(why), Bound::AtLeast)
}

#[test]
fn a_share_format_refuses_a_reading_it_cannot_show_by_name() {
    let two = at_least(Fixed::integer(2), "two states unread");
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "Stability", Format::Share);
    b.line("A", who("A", 0)).readings([(H1936, Value::known(Fixed::new(5, 1).unwrap())), (H1936 + 5, two.clone())]);
    let refused = b.build().map(|_| ()).unwrap_err().to_string();
    assert!(refused.contains("\"A\"") && refused.contains(&(H1936 + 5).to_string()), "the refusal names the series and the hour: {refused}");

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "Stability", Format::Share);
    b.line("A", who("A", 0)).reading(H1936, Value::known(Fixed::new(5, 1).unwrap()));
    let m = b.build().unwrap().into_model();
    let mut st = m.step(H1936 + 11).unwrap();
    st.reading("A", &two);
    assert!(st.finish().is_err(), "a step refuses it too");

    let mut b = TimeChartBuilder::lines(H1936, H1936 + 10, "Stability", Format::Integer);
    b.line("A", who("A", 0)).readings([(H1936, known(0)), (H1936 + 5, two)]);
    let mut bad = b.build().unwrap().into_model();
    bad.spec.0.format = Format::Share;
    assert!(bad.check().is_err() && widget_core::model::Valid::<TimeChartModel>::read(&bad.to_bytes()).is_err(), "decoding refuses it");
}

#[test]
fn a_lower_bound_is_spoken_as_a_plain_number_wherever_it_is_said() {
    let kit = Kit::new();
    let m = gappy();
    let state = ChartState { hover: Some(H1936 + 20), line: Some(RowKey::from("A")), ..ChartState::default() };
    let d = draw(&kit, &m, None, &state, 600.0, 240.0);
    let point = d.scene.semantics().into_iter().find(|n| n.role == Role::Point).unwrap();
    let spoken = point.value.map(|v| v.spoken).unwrap_or_default();
    assert!(spoken.starts_with("30") && !spoken.contains("at least"), "the point node: {spoken}");
    let s = ChartState { cursor: Some(H1936 + 20), line: Some(RowKey::from("B")), ..ChartState::default() };
    let (_, said) = TimeChart::reduce(&m, &d.layout, &s, &Input::Key { nav: Nav::Down, mods: Mods::default(), time_ms: 0 }, &kit.cx());
    assert!(said.iter().any(|i| matches!(i, Intent::Announce(t) if t.contains(": 30") && !t.contains("at least"))), "the announcement: {said:?}");
}

#[derive(Clone, Debug)]
enum Said {
    Known(i64),
    Partial(i64),
    AtLeast(i64),
    Missing,
    Na,
}

impl Said {
    fn value(&self) -> Value {
        let f = |u: i64| Fixed::new(i128::from(u), 2).unwrap();
        match *self {
            Said::Known(u) => Value::known(f(u)),
            Said::Partial(u) => Value::partial(f(u), reason("unread days"), Bound::Partial),
            Said::AtLeast(u) => at_least(f(u), "two states unread"),
            Said::Missing => Value::NotRecorded(reason("Country unread")),
            Said::Na => Value::NotApplicable(reason("No navy")),
        }
    }
}

fn arb_said() -> impl Strategy<Value = Said> {
    prop_oneof![
        4 => (-50i64..300).prop_map(Said::Known),
        2 => (0i64..300).prop_map(Said::Partial),
        2 => (0i64..300).prop_map(Said::AtLeast),
        1 => Just(Said::Missing),
        1 => Just(Said::Na),
    ]
}

fn arb_points() -> impl Strategy<Value = (u8, u8, Vec<Vec<(i32, Said)>>, i32)> {
    (0u8..3, 0u8..3, prop::collection::vec(prop::collection::vec((1i32..6, arb_said()), 1..12), 1..4), 0i32..80)
}

fn built(form: u8, format: u8, lines: &[Vec<(i32, Said)>]) -> Option<TimeChartModel> {
    let format = match format {
        0 => Format::Integer,
        1 => Format::Number(NumberFormat::new(2)),
        _ => Format::Share,
    };
    let end = H1936 + 60;
    let mut b = match form {
        0 => TimeChartBuilder::lines(H1936, end, "Value", format),
        1 => TimeChartBuilder::stacked(H1936, end, "Value", format),
        _ => TimeChartBuilder::share(H1936, end, "Value", format),
    };
    b.end_labels(true).legend(true);
    for (i, steps) in lines.iter().enumerate() {
        let mut h = H1936 - 1;
        let mut pts = Vec::new();
        for (d, s) in steps {
            h += d;
            if h > end {
                break;
            }
            pts.push((h, s.value()));
        }
        b.line(&format!("L{i}"), who(&format!("Line {i}"), i as u8)).readings(pts);
    }
    b.build().ok().map(widget_core::model::Valid::into_model)
}

fn expected(m: &TimeChartModel, v: &Value) -> Formatted {
    format_value(v, &m.spec().format, &FormatOptions::default()).expect("a model holds only readings its format can show")
}

fn reported(m: &TimeChartModel, l: &ChartLayout, key: &RowKey, fact: &str) -> Option<widget_core::Shown> {
    TimeChart::drawn(m, l).into_iter().find(|d| &*d.subject == key.as_str() && d.fact == fact).map(|d| d.shown)
}

fn printed(t: &scene_marks::ShapedText) -> String {
    t.glyphs.iter().filter_map(|g| char::from_u32(g.id.0)).collect()
}

fn row_for<'t>(tip: &'t widget_core::Tooltip, name: &str) -> Option<&'t widget_core::TipRow> {
    tip.rows.iter().find(|r| r.label == name)
}

fn said_as_drawn(kit: &Kit, m: &TimeChartModel, hour: i32) -> Result<(), String> {
    let s = &m.series();
    let names: Vec<(RowKey, String)> = s.lines().iter().map(|l| (l.key.clone(), crate::layout::name_of(m.name(&l.key)).drawn)).collect();
    let n = names.len();
    for (i, (key, name)) in names.iter().enumerate() {
        let state = ChartState { hover: Some(hour), line: Some(key.clone()), ..ChartState::default() };
        let d = draw(kit, m, None, &state, 700.0, 320.0);
        let l = &d.layout;
        let at = s.value_at(key, hour).map(|(_, v)| expected(m, &v));
        if let Some(shown) = reported(m, l, key, "point") {
            let want = at.as_ref().ok_or("a point drawn where no reading is")?;
            if shown != widget_core::Shown::of(want.look) {
                return Err(format!("{key:?} at {hour}: the point is drawn {shown:?} but the reading is {:?}", want.look));
            }
            let tip = TimeChart::tooltip(m, l, &ChartTarget::Hour(hour), None).ok_or("no tooltip at the hovered hour")?;
            let row = row_for(&tip, name).ok_or_else(|| format!("{key:?} drawn at {hour} but not in the tooltip"))?;
            if row.value != TipValue::of(want) {
                return Err(format!("{key:?} at {hour}: tooltip {:?}, reading {want:?}", row.value));
            }
            let node = d.scene.semantics().into_iter().find(|x| x.role == Role::Point).ok_or("no point node")?;
            let value = node.value.ok_or("a point node with no value")?;
            if (value.printed.as_str(), value.spoken.as_str()) != (want.drawn.as_str(), want.spoken.as_str()) {
                return Err(format!("{key:?} at {hour}: node {value:?}, reading {want:?}"));
            }
            let before = ChartState { cursor: Some(hour), line: (n > 1).then(|| names[(i + n - 1) % n].0.clone()), ..ChartState::default() };
            let (_, intents) = TimeChart::reduce(m, l, &before, &Input::Key { nav: Nav::Down, mods: Mods::default(), time_ms: 0 }, &kit.cx());
            if !intents.iter().any(|x| matches!(x, Intent::Announce(t) if t.ends_with(&format!(": {}", want.spoken)))) {
                return Err(format!("{key:?} at {hour}: announced {intents:?}, reading {want:?}"));
            }
        }
        let last = s.line(key).and_then(|x| x.history.last()).map(|p| expected(m, &s.value(&p.reading)));
        if let Some(shown) = reported(m, l, key, "end label") {
            let want = last.as_ref().ok_or("an end label with no reading")?;
            let e = l.labels.iter().find(|e| &e.key == key).ok_or("an end label reported but not placed")?;
            let reading = s.line(key).and_then(|x| x.history.last()).map(|p| s.value(&p.reading));
            let share = (m.spec().form == crate::Form::Share).then(|| crate::facts::share_texts(m).into_iter().find(|(k, _)| k == key).map(|(_, t)| t)).flatten();
            let label = match (share, reading) {
                (Some(share), _) => share,
                (None, Some(v)) if m.spec().form != crate::Form::Share && !matches!(v, Value::NotRecorded(_) | Value::NotApplicable(_) | Value::Pending(_)) => {
                    let figure = |r: Option<&crate::Answer>| match r {
                        Some(crate::Answer::At { value, .. }) => value.measured().or_else(|| value.is_zero().then_some(Fixed::ZERO)),
                        _ => None,
                    };
                    let set: Vec<Fixed> = l.labels.iter().filter_map(|e| figure(e.reading.as_ref())).collect();
                    let shared = figure(e.reading.as_ref()).and_then(|f| widget_core::format::set_forms(&set, &m.spec().format).iter().filter_map(|form| widget_core::format::format_shared(f, &m.spec().format, form).ok()).find(|t| *t == printed(&e.value)));
                    shared.unwrap_or_else(|| format_value(&v, &m.spec().format, &FormatOptions { compact: true, ..FormatOptions::default() }).map_or_else(|_| want.drawn.clone(), |f| f.drawn))
                }
                _ => want.drawn.clone(),
            };
            if shown != widget_core::Shown::of(want.look) || printed(&e.value) != label {
                return Err(format!("{key:?}: end label {:?} drawn {shown:?}, reading {want:?}", printed(&e.value)));
            }
        }
        if let Some(shown) = reported(m, l, key, "head") {
            let want = last.as_ref().ok_or("a head dot with no reading")?;
            if shown != widget_core::Shown::of(want.look) {
                return Err(format!("{key:?}: head dot drawn {shown:?}, reading {want:?}"));
            }
        }
        if l.legend.as_ref().is_some_and(|(_, _, hits)| hits.iter().any(|(t, _)| *t == ChartTarget::Legend(key.clone())))
            && let Some(want) = &last
        {
            let tip = TimeChart::tooltip(m, l, &ChartTarget::Legend(key.clone()), None).ok_or("no legend tooltip")?;
            if tip.rows.first().map(|r| &r.value) != Some(&TipValue::of(want)) {
                return Err(format!("{key:?}: legend tooltip {:?}, reading {want:?}", tip.rows));
            }
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn every_point_the_chart_draws_is_said_with_the_state_it_is_drawn_in((form, format, lines, at) in arb_points()) {
        let m = built(form, format, &lines);
        prop_assume!(m.is_some());
        let m = m.unwrap();
        let held = said_as_drawn(Kit::shared(), &m, H1936 + at.min(60));
        prop_assert!(held.is_ok(), "{:?}", held);
    }
}

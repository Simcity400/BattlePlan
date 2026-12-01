use super::*;

pub(super) fn shown_panel(kit: &Kit, m: TimeChartModel, size: (f32, f32)) -> widget_core::Panel<TimeChart> {
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "V".into(), ..widget_core::FrameContent::default() };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(frame, subject, size);
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(widget_core::model::Valid::new(m).unwrap(), None);
    panel.rebuild(&kit.cx(), Fades::NONE);
    panel
}

fn shown(kit: &Kit, panel: &mut widget_core::Panel<TimeChart>, m: TimeChartModel) {
    panel.set_model(widget_core::model::Valid::new(m).unwrap(), None);
    panel.rebuild(&kit.cx(), Fades::NONE);
}

fn click(kit: &Kit, panel: &mut widget_core::Panel<TimeChart>, at: Point) -> Vec<Intent> {
    let cx = kit.cx();
    let mut i = panel.press(&cx, at, widget_core::Button::Primary);
    i.extend(panel.release(&cx, at, widget_core::Button::Primary));
    panel.rebuild(&cx, Fades::NONE);
    i
}

fn keyed(kit: &Kit, panel: &mut widget_core::Panel<TimeChart>, nav: Nav) -> Vec<Intent> {
    let i = panel.key(&kit.cx(), nav, Mods::default(), 0);
    panel.rebuild(&kit.cx(), Fades::NONE);
    i
}

fn moved(kit: &Kit, panel: &mut widget_core::Panel<TimeChart>, at: Point) {
    let _ = panel.pointer_move(&kit.cx(), at);
    panel.rebuild(&kit.cx(), Fades::NONE);
}

#[test]
fn a_click_pins_what_the_hover_showed() {
    let kit = Kit::new();
    let end = H1936 + 24 * 365 * 3;
    let mut b = TimeChartBuilder::lines(H1936, end, "Factories", Format::Integer);
    b.gap(H1936 + 5000, Some(H1936 + 5000), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings([(H1936, known(5)), (H1936 + 5001, known(6))]);
    let mut panel = shown_panel(&kit, b.build().unwrap().into_model(), (600.0, 300.0));
    let l = panel.layout().unwrap().clone();
    let g = &l.gaps[0];
    let mid = Point::new(l.to_px(f32::midpoint(g.x0, g.x1)), l.plot.centre().y);
    moved(&kit, &mut panel, mid);
    let hovered = panel.tooltip().expect("the hover shows the gap");
    assert_eq!(hovered.note.as_deref(), Some("No session was recorded. Game not running"), "the note is the kind, then the text: {hovered:?}");
    click(&kit, &mut panel, mid);
    assert_eq!(panel.tooltip(), Some(hovered), "the pin shows what the hover showed");
}

fn branch(origin: i32, hour: i32) -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(origin, hour, "V", Format::Integer);
    b.line("A", who("A", 0)).readings((origin..=hour).step_by(6).map(|h| (h, known(i64::from(h % 50)))));
    b.marker("m", origin + (hour - origin) / 2, "Event");
    b.build().unwrap().into_model()
}

#[test]
fn a_zoom_window_and_its_hours_follow_the_recording_onto_a_new_branch() {
    let kit = Kit::new();
    let cx = kit.cx();
    let start = H1936;
    let mut panel = shown_panel(&kit, branch(start, start + 2000), (700.0, 300.0));
    let plot = panel.layout().unwrap().plot;
    let at = Point::new(plot.x0 + plot.width() * 0.1, plot.centre().y);
    for _ in 0..40 {
        let _ = panel.wheel(&cx, at, Point::new(0.0, -1.0));
        panel.rebuild(&cx, Fades::NONE);
    }
    let Some(crate::Zoom::Window(a, z)) = panel.state().zoom else { panic!("{:?}", panel.state().zoom) };
    click(&kit, &mut panel, at);
    let _ = keyed(&kit, &mut panel, Nav::End);
    assert!(panel.state().shown_hour().is_some() && panel.state().cursor.is_some());
    let inside = |panel: &widget_core::Panel<TimeChart>, what: &str| {
        let m = panel.model().unwrap();
        let (first, last) = (m.series.origin(), m.hour());
        let l = panel.layout().unwrap();
        let head = (last - first) as f32;
        assert!(l.window.0 >= 0.0 && l.window.1 <= head && l.window.1 > l.window.0, "{what}: window {:?} of {head} hours", l.window);
        let s = panel.state();
        for h in [s.shown_hour(), s.cursor, s.hover].into_iter().flatten() {
            assert!((first..=last).contains(&h), "{what}: hour {h} outside {first}..={last}: {s:?}");
        }
        if let Some(t) = panel.tooltip() {
            assert!(t.hour.is_none_or(|h| (first..=last).contains(&h)), "{what}: a tooltip headed outside the recording: {t:?}");
        }
        (l.window.1 - l.window.0) as i32
    };
    shown(&kit, &mut panel, branch(z + 1000, z + 3000));
    assert_eq!(inside(&panel, "a branch after the window"), z - a, "the window keeps its span");
    shown(&kit, &mut panel, branch(start, a - 100));
    assert_eq!(inside(&panel, "a branch ending before the window"), z - a, "the window keeps its span");
}

fn three(keys: &[&str]) -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    b.legend(true);
    for (i, k) in keys.iter().enumerate() {
        b.line(k, who(&format!("Line {k}"), i as u8)).readings([(H1936, known(10 * (i as i64 + 1))), (H1936 + 50, known(5)), (H1936 + 90, known(20 + i as i64))]);
    }
    b.build().unwrap().into_model()
}

#[test]
fn a_selected_line_that_is_removed_leaves_no_selection_behind() {
    let kit = Kit::new();
    let mut panel = shown_panel(&kit, three(&["A", "B", "C"]), (700.0, 300.0));
    let _ = keyed(&kit, &mut panel, Nav::Down);
    let _ = keyed(&kit, &mut panel, Nav::Down);
    assert_eq!(panel.state().line, Some(RowKey::from("B")));
    let (_, _, hits) = panel.layout().unwrap().legend.clone().unwrap();
    let b = hits.iter().find(|(t, _)| *t == ChartTarget::Legend(RowKey::from("B"))).unwrap().1;
    click(&kit, &mut panel, b.centre());
    assert_eq!(panel.state().focus, Some(RowKey::from("B")));
    shown(&kit, &mut panel, three(&["A", "C"]));
    let s = panel.state().clone();
    assert!(s.focus.is_none() && s.line.is_none(), "keys that name no line are cleared: {s:?}");
    let l = panel.layout().unwrap();
    assert!(l.lines.iter().all(|x| x.opacity == 1.0), "no surviving line is dimmed");
    let intents = keyed(&kit, &mut panel, Nav::Left);
    assert!(intents.iter().any(|i| matches!(i, Intent::Announce(_))), "Left searches the lines that are there: {intents:?}");
}

#[test]
fn a_pointer_target_that_is_no_longer_drawn_has_no_tooltip() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 100, "V", Format::Integer);
    for e in 0..12 {
        b.line(&format!("C{e:02}"), who(&format!("Country {e}"), e as u8)).readings([(H1936, known(10)), (H1936 + 100, known(i64::from(e) * 7))]);
    }
    let mut panel = shown_panel(&kit, b.build().unwrap().into_model(), (700.0, 200.0));
    let (_, _, hits) = panel.layout().unwrap().legend.clone().expect("labels that do not fit bring the legend");
    let (target, rect) = hits.iter().find(|(t, _)| matches!(t, ChartTarget::Legend(_))).cloned().unwrap();
    moved(&kit, &mut panel, rect.centre());
    assert_eq!(panel.state().over, Some(target));
    assert!(panel.tooltip().is_some());
    panel.resize((700.0, 900.0));
    panel.rebuild(&kit.cx(), Fades::NONE);
    assert!(panel.layout().unwrap().legend.is_none(), "every label fits, so the legend goes");
    assert_eq!(panel.tooltip(), None, "a target that is not drawn has no tooltip");
}

#[test]
fn a_real_pointer_target_beats_an_unpinned_keyboard_cursor() {
    let kit = Kit::new();
    let mut panel = shown_panel(&kit, branch(H1936, H1936 + 2000), (700.0, 300.0));
    let _ = keyed(&kit, &mut panel, Nav::End);
    assert!(panel.state().cursor.is_some());
    let l = panel.layout().unwrap().clone();
    moved(&kit, &mut panel, l.markers[0].hit.centre());
    let tip = panel.tooltip().unwrap();
    assert_eq!(tip.title, "Event", "the marker under the pointer, not the hour of the keyboard cursor: {tip:?}");
    assert!(panel.layout().unwrap().hover.is_none(), "no crosshair stands at the cursor while the tooltip shows the marker");
}

#[test]
fn a_drag_is_consumed_before_any_click_action() {
    let kit = Kit::new();
    let m = crowded();
    let d = draw(&kit, &m, None, &ChartState::default(), 800.0, 260.0);
    let l = &d.layout;
    let dragged = ChartState { drag: Some(crate::layout::Drag { x: l.plot.x0 + 10.0, window: (m.series.origin(), m.hour()), moved: true, pin: None }), ..ChartState::default() };
    let marker = l.markers.iter().find(|x| x.key == RowKey::from("m1")).unwrap().hit.centre();
    let release = |over: ChartTarget, at: Point| Input::Release { at, over: Some(widget_core::Hit { target: over, rect: scene_marks::Rect::default(), local: scene_marks::Point::default() }), button: widget_core::Button::Primary };
    let (s, intents) = TimeChart::reduce(&m, l, &dragged, &release(ChartTarget::Marker(RowKey::from("m1")), marker), &kit.cx());
    assert!(intents.is_empty() && s.drag.is_none(), "a drag released over a marker does not seek: {intents:?}");
    let (s, _) = TimeChart::reduce(&m, l, &dragged, &release(ChartTarget::Label(RowKey::from("ENG")), Point::new(l.label_x + 4.0, l.plot.centre().y)), &kit.cx());
    assert!(s.focus.is_none() && s.drag.is_none(), "a drag released over an end label does not focus it: {s:?}");

    let mut panel = shown_panel(&kit, m, (800.0, 260.0));
    let cx = kit.cx();
    let plot = panel.layout().unwrap().plot;
    let from = Point::new(plot.centre().x, plot.centre().y);
    let _ = panel.press(&cx, from, widget_core::Button::Primary);
    panel.rebuild(&cx, Fades::NONE);
    let _ = panel.pointer_move(&cx, Point::new(from.x - 60.0, from.y));
    panel.rebuild(&cx, Fades::NONE);
    let to = panel.layout().unwrap().markers.iter().find(|x| x.key == RowKey::from("m1")).map_or(marker, |x| x.hit.centre());
    let _ = panel.pointer_move(&cx, to);
    let intents = panel.release(&cx, to, widget_core::Button::Primary);
    assert!(intents.is_empty(), "{intents:?}");
}

fn poke_panel(panel: &mut widget_core::Panel<TimeChart>, cx: &Ctx<'_>, p: &widget_core::testing::Poke, t: u64) {
    use widget_core::testing::Poke;
    let _ = match p {
        Poke::Key(nav) => panel.key(cx, *nav, Mods::default(), t),
        Poke::Move(at) => panel.pointer_move(cx, *at),
        Poke::Leave => panel.pointer_leave(cx),
        Poke::Wheel(d) => panel.wheel(cx, Point::new(0.0, 0.0), *d),
        Poke::WheelAt(at, d) => panel.wheel(cx, *at, *d),
        Poke::Click(at) => {
            let mut i = panel.press(cx, *at, widget_core::Button::Primary);
            i.extend(panel.release(cx, *at, widget_core::Button::Primary));
            i
        }
        Poke::Press(at) => panel.press(cx, *at, widget_core::Button::Primary),
        Poke::Release(at) => panel.release(cx, *at, widget_core::Button::Primary),
    };
}

pub(super) fn names_only_what_is_displayed(panel: &widget_core::Panel<TimeChart>) -> Result<(), String> {
    let (Some(m), Some(l)) = (panel.model(), panel.layout()) else { return Ok(()) };
    let s = panel.state();
    let (first, last) = (m.series.origin(), m.hour());
    let inside = |h: i32| (first..=last).contains(&h);
    for (what, h) in [("shown", s.shown_hour()), ("cursor", s.cursor), ("hover", s.hover)] {
        if let Some(h) = h.filter(|h| !inside(*h)) {
            return Err(format!("the {what} hour {h} is outside {first}..={last}"));
        }
    }
    if let Some(d) = s.drag.as_ref().filter(|d| !inside(d.window.0) || !inside(d.window.1)) {
        return Err(format!("a drag holds a window {:?} outside {first}..={last}", d.window));
    }
    if let Some(p) = s.drag.as_ref().and_then(|d| d.pin.as_ref()).filter(|p| !inside(p.hour)) {
        return Err(format!("a press holds the hour {} outside {first}..={last}", p.hour));
    }
    if let Some(crate::Zoom::Window(a, z)) = s.zoom
        && !(inside(a) && inside(z) && a < z)
    {
        return Err(format!("a zoom window {a}..{z} outside {first}..={last}"));
    }
    let line = |k: &RowKey| m.series.line(k).is_some();
    for (what, k) in [("selected", &s.line), ("focused", &s.focus)] {
        if let Some(k) = k.as_ref().filter(|k| !line(k)) {
            return Err(format!("the {what} line {k:?} is not in the model"));
        }
    }
    let legend = |t: &ChartTarget| l.legend.as_ref().is_some_and(|(_, _, hits)| hits.iter().any(|(x, _)| x == t));
    let drawn = match &s.over {
        None | Some(ChartTarget::Hour(_)) => true,
        Some(t @ (ChartTarget::Legend(_) | ChartTarget::LegendMore)) => legend(t),
        Some(ChartTarget::Label(k)) => l.labels.iter().any(|e| &e.key == k),
        Some(ChartTarget::Marker(k)) => l.markers.iter().any(|x| &x.key == k),
        Some(ChartTarget::Gap(k)) => l.gaps.iter().any(|x| &x.key == k),
        Some(ChartTarget::Plot) => true,
    };
    if let Some(k) = s.legend_from.as_ref().filter(|k| !line(k)) {
        return Err(format!("the legend pages from {k:?}, which is not in the model"));
    }
    if !drawn {
        return Err(format!("the pointer names {:?}, which is not drawn", s.over));
    }
    if let Some(ChartTarget::Gap(k)) = TimeChart::pointed(m, s, l)
        && !m.gap_spans().iter().any(|g| g.key == k)
    {
        return Err(format!("the pointed gap {k:?} is not in the model"));
    }
    if let Some(t) = panel.tooltip()
        && t.hour.is_some_and(|h| !inside(h))
    {
        return Err(format!("a tooltip headed outside {first}..={last}: {t:?}"));
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn interaction_state_names_only_what_is_displayed(script in arb_script(), edits in prop::collection::vec((arb_edit(), prop::collection::vec(arb_poke(), 0..4)), 1..14), w in 200.0f32..900.0, h in 140.0f32..520.0) {
        let kit = Kit::new();
        let steps = script_steps(script, &edits, false, (w, h));
        let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
        let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(widget_core::FrameContent::default(), subject, (w, h));
        panel.set_body(widget_core::Body::Picture);
        let mut t = 0;
        for (k, step) in steps.iter().enumerate() {
            let cx = Ctx { revision: step.revision, ..kit.cx() };
            panel.resize(step.size);
            if let Some((m, n)) = &step.model {
                panel.set_model(m.clone(), n.clone());
            }
            for p in &step.pokes {
                t += 1;
                poke_panel(&mut panel, &cx, p, t);
            }
            panel.rebuild(&cx, Fades::NONE);
            let held = names_only_what_is_displayed(&panel);
            prop_assert!(held.is_ok(), "step {}: {:?}", k, held);
        }
    }
}

fn legend_of(keys: &[String]) -> TimeChartModel {
    let mut b = TimeChartBuilder::stacked(H1936, H1936 + 100, "Factories", Format::Integer);
    for (i, k) in keys.iter().enumerate() {
        b.line(k, who(&format!("A country with a long name, number {k}"), (i % 20) as u8)).reading(H1936, known(10));
    }
    b.build().unwrap().into_model()
}

fn first_entry(panel: &widget_core::Panel<TimeChart>) -> Option<RowKey> {
    panel.layout()?.legend.as_ref()?.2.iter().find_map(|(t, _)| if let ChartTarget::Legend(k) = t { Some(k.clone()) } else { None })
}

#[test]
fn the_legend_pages_by_key_across_a_reorder() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut keys: Vec<String> = (0..40).map(|e| format!("C{e:02}")).collect();
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(widget_core::FrameContent::default(), subject, (420.0, 300.0));
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(widget_core::model::Valid::new(legend_of(&keys)).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let more = panel.layout().unwrap().legend.as_ref().unwrap().2.iter().find_map(|(t, r)| matches!(t, ChartTarget::LegendMore).then_some(*r)).unwrap();
    let _ = panel.press(&cx, more.centre(), widget_core::Button::Primary);
    let _ = panel.release(&cx, more.centre(), widget_core::Button::Primary);
    panel.rebuild(&cx, Fades::NONE);
    let paged = first_entry(&panel).unwrap();
    assert_ne!(paged, RowKey::from("C00"));
    keys.rotate_left(3);
    panel.set_model(widget_core::model::Valid::new(legend_of(&keys)).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(first_entry(&panel), Some(paged), "the page starts at the same series after the lines reorder");
}

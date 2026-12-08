use super::*;

pub(super) fn shown_panel(kit: &Kit, m: TimeChartModel, size: (f32, f32)) -> widget_core::Panel<TimeChart> {
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    let frame = widget_core::FrameContent { title: "V".into(), ..widget_core::FrameContent::default() };
    widget_frame::install();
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
    assert_eq!(hovered.title, format!("{} \u{b7} {}", widget_core::missing::RECORDING_GAP, widget_core::date::format_date_range(H1936 + 5000, H1936 + 5000)), "the gap says Recording gap and its dates: {hovered:?}");
    assert_eq!(hovered.note, None);
    click(&kit, &mut panel, mid);
    assert_eq!(panel.tooltip(), Some(widget_core::Tooltip { pinned: true, ..hovered }), "the pin shows what the hover showed, and says it is pinned");
}

#[test]
fn a_linked_chart_opens_its_window_at_the_clicked_hour_and_a_gap_still_pins() {
    let kit = Kit::new();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 240, "Fuel", Format::Integer);
    b.gap(H1936 + 180, Some(H1936 + 180), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings((H1936..=H1936 + 240).filter(|&hour| hour != H1936 + 180).map(|hour| (hour, known(i64::from(hour % 7)))));
    let linked = crate::linked(b.build().unwrap(), "economy:fuel", Some("ZZA")).unwrap();
    assert_eq!(widget_core::model::Valid::<TimeChartModel>::read(&linked.to_bytes()).unwrap().into_model(), linked.clone().into_model(), "the link and its subject survive the codec");
    let mut panel = shown_panel(&kit, linked.into_model(), (600.0, 300.0));
    let l = panel.layout().unwrap().clone();
    let at = Point::new(l.plot.x0 + l.plot.width() / 4.0, l.plot.centre().y);
    moved(&kit, &mut panel, at);
    let hour = panel.tooltip().and_then(|tip| tip.hour).expect("the hover names its hour");
    let opened: Vec<(String, String, Option<i32>)> = click(&kit, &mut panel, at)
        .into_iter()
        .filter_map(|intent| match intent {
            Intent::OpenDetail(open) => Some((open.endpoint.0.to_string(), open.subject.0.to_string(), open.hour)),
            _ => None,
        })
        .collect();
    assert_eq!(opened, [("economy:fuel".to_owned(), "ZZA/A".to_owned(), Some(hour))], "a plot click opens the linked window for the line at the hour shown");
    assert!(!panel.tooltip().is_some_and(|tip| tip.pinned), "opening the window pins nothing");
    let g = &l.gaps[0];
    let mid = Point::new(l.to_px(f32::midpoint(g.x0, g.x1)), l.plot.centre().y);
    moved(&kit, &mut panel, mid);
    assert!(click(&kit, &mut panel, mid).iter().all(|intent| !matches!(intent, Intent::OpenDetail(_))), "a gap opens no window");
    assert!(panel.tooltip().is_some_and(|tip| tip.pinned), "a click on a gap pins it as before");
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
        let _ = panel.wheel(&cx, at, Point::new(0.0, -1.0), widget_core::Step::Free);
        panel.rebuild(&cx, Fades::NONE);
    }
    let Some(crate::Zoom::Window(a, z)) = panel.state().zoom else { panic!("{:?}", panel.state().zoom) };
    click(&kit, &mut panel, at);
    let _ = keyed(&kit, &mut panel, Nav::End);
    assert!(panel.state().shown_hour().is_some() && panel.state().cursor.is_some());
    let inside = |panel: &widget_core::Panel<TimeChart>, what: &str| {
        let m = panel.model().unwrap();
        let (first, last) = (m.series().origin(), m.hour());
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
    let dragged = ChartState { drag: Some(crate::layout::Drag { x: l.plot.x0 + 10.0, window: (m.series().origin(), m.hour()), moved: true, pin: None }), ..ChartState::default() };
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
        Poke::Wheel(d) => panel.wheel(cx, Point::new(0.0, 0.0), *d, widget_core::Step::Free),
        Poke::WheelAt(at, d) => panel.wheel(cx, *at, *d, widget_core::Step::Free),
        Poke::Click(at) => {
            let mut i = panel.press(cx, *at, widget_core::Button::Primary);
            i.extend(panel.release(cx, *at, widget_core::Button::Primary));
            i
        }
        Poke::Press(at) => panel.press(cx, *at, widget_core::Button::Primary),
        Poke::Release(at) => panel.release(cx, *at, widget_core::Button::Primary),
    };
}

fn drag_held((a, z): (i32, i32), first: i32, last: i32) -> Result<(), String> {
    if (first..=last).contains(&a) && a < z { Ok(()) } else { Err(format!("a drag holds a window {a}..{z} that starts outside {first}..={last} or is not a forward span")) }
}

#[test]
fn a_drag_window_that_starts_outside_the_recorded_hours_or_is_empty_or_reversed_breaks_the_property() {
    assert!(drag_held((10, 40), 0, 30).is_ok(), "a window starting on a recorded hour may end after the shown hour, as a zoom may");
    for window in [(-5, 20), (31, 40), (12, 12), (20, 12)] {
        assert!(drag_held(window, 0, 30).is_err(), "{window:?} breaks the property");
    }
}

pub(super) fn names_only_what_is_displayed(panel: &widget_core::Panel<TimeChart>) -> Result<(), String> {
    let (Some(m), Some(l)) = (panel.model(), panel.layout()) else { return Ok(()) };
    let s = panel.state();
    let (first, last) = (m.series().origin(), m.hour());
    let inside = |h: i32| (first..=last).contains(&h);
    for (what, h) in [("shown", s.shown_hour()), ("cursor", s.cursor), ("hover", s.hover)] {
        if let Some(h) = h.filter(|h| !inside(*h)) {
            return Err(format!("the {what} hour {h} is outside {first}..={last}"));
        }
    }
    if let Some(d) = s.drag.as_ref() {
        drag_held(d.window, first, last)?;
    }
    if let Some(p) = s.drag.as_ref().and_then(|d| d.pin.as_ref()).filter(|p| !inside(p.hour)) {
        return Err(format!("a press holds the hour {} outside {first}..={last}", p.hour));
    }
    if let Some(crate::Zoom::Window(a, z)) = s.zoom
        && !(inside(a) && a < z)
    {
        return Err(format!("a zoom window {a}..{z} starts outside {first}..={last}"));
    }
    let line = |k: &RowKey| m.series().line(k).is_some();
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
        Some(ChartTarget::MarkerGap(k)) => l.marker_gaps.iter().any(|x| &x.key == k),
        Some(ChartTarget::Gap(k)) => l.gaps.iter().any(|x| &x.key == k),
        Some(ChartTarget::Plot) => true,
    };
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

#[test]
fn a_zoom_made_at_a_later_hour_keeps_its_requested_end_when_the_shown_hour_moves_back() {
    let kit = Kit::new();
    let cx = kit.cx();
    let model = |hour: i32| {
        let mut b = TimeChartBuilder::lines(H1936, hour, "Value", Format::Integer);
        b.line("L0", who("Line L0", 0));
        widget_core::model::Valid::new(b.build().unwrap().into_model()).unwrap()
    };
    let mut panel = chart_panel((200.0, 140.0));
    panel.set_model(model(H1936 + 26), None);
    panel.rebuild(&cx, Fades::NONE);
    panel.set_model(model(H1936 + 24), None);
    let _ = panel.wheel(&cx, Point::new(79.94, 85.2), Point::new(0.0, -1.0), widget_core::Step::Free);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(names_only_what_is_displayed(&panel), Ok(()));
    assert!(matches!(panel.state().zoom, Some(crate::Zoom::Window(a, z)) if a <= H1936 + 24 && z > H1936 + 24), "the zoom keeps the end it was given: {:?}", panel.state().zoom);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn interaction_state_names_only_what_is_displayed(script in arb_script(), edits in prop::collection::vec((arb_edit(), prop::collection::vec(arb_poke(), 0..4)), 1..14), w in 200.0f32..900.0, h in 140.0f32..520.0) {
        let kit = Kit::new();
        let steps = script_steps(script, &edits, false, (w, h));
        let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
        widget_frame::install();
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
    b.legend(true);
    for (i, k) in keys.iter().enumerate() {
        b.line(k, who(&format!("A country with a long name, number {k}"), (i % 20) as u8)).reading(H1936, known(10));
    }
    b.build().unwrap().into_model()
}

fn first_entry(panel: &widget_core::Panel<TimeChart>) -> Option<RowKey> {
    panel.layout()?.legend.as_ref()?.2.iter().find_map(|(t, _)| if let ChartTarget::Legend(k) = t { Some(k.clone()) } else { None })
}

#[test]
fn more_opens_the_legend_to_every_entry_across_a_reorder_and_fewer_folds_it() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut keys: Vec<String> = (0..40).map(|e| format!("C{e:02}")).collect();
    let subject = widget_core::body::Subject { subject: "a".into(), things: "b".into(), loading_label: None, pinned: false };
    widget_frame::install();
    let mut panel: widget_core::Panel<TimeChart> = widget_core::Panel::new(widget_core::FrameContent::default(), subject, (420.0, 300.0));
    panel.set_body(widget_core::Body::Picture);
    panel.set_model(widget_core::model::Valid::new(legend_of(&keys)).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    let more = panel.layout().unwrap().legend.as_ref().unwrap().2.iter().find_map(|(t, r)| matches!(t, ChartTarget::LegendMore).then_some(*r)).unwrap();
    let _ = panel.press(&cx, more.centre(), widget_core::Button::Primary);
    let _ = panel.release(&cx, more.centre(), widget_core::Button::Primary);
    panel.rebuild(&cx, Fades::NONE);
    let listed = |panel: &widget_core::Panel<TimeChart>| panel.layout().unwrap().legend.as_ref().unwrap().2.iter().filter(|(t, _)| matches!(t, ChartTarget::Legend(_))).count();
    assert_eq!(listed(&panel), keys.len(), "More opens the legend to every series, each one a toggle");
    keys.rotate_left(3);
    panel.set_model(widget_core::model::Valid::new(legend_of(&keys)).unwrap(), None);
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(listed(&panel), keys.len(), "and it stays open when the lines reorder");
    let fewer = panel.layout().unwrap().legend.as_ref().unwrap().2.iter().find_map(|(t, r)| matches!(t, ChartTarget::LegendMore).then_some(*r)).expect("a Fewer control");
    let _ = panel.press(&cx, fewer.centre(), widget_core::Button::Primary);
    let _ = panel.release(&cx, fewer.centre(), widget_core::Button::Primary);
    panel.rebuild(&cx, Fades::NONE);
    assert!(listed(&panel) < keys.len(), "Fewer folds it back");
    assert!(first_entry(&panel).is_some());
}

fn marked(hour: i32, markers: &[(&str, i32, bool)]) -> TimeChartModel {
    marked_from(H1936, hour, markers)
}

fn marked_from(origin: i32, hour: i32, markers: &[(&str, i32, bool)]) -> TimeChartModel {
    let mut b = TimeChartBuilder::lines(origin, hour, "V", Format::Integer);
    b.line("A", who("A", 0)).readings((origin..=hour).step_by(10).map(|h| (h, known(i64::from(h % 7)))));
    for &(key, at, icon) in markers {
        let m = b.marker(key, at, "Event");
        if icon {
            m.art(Art::new("icon:e", "E"));
        }
    }
    b.build().unwrap().into_model()
}

fn press_release(cx: &Ctx<'_>, panel: &mut widget_core::Panel<TimeChart>, at: Point) -> Vec<Intent> {
    let mut i = panel.press(cx, at, widget_core::Button::Primary);
    i.extend(panel.release(cx, at, widget_core::Button::Primary));
    i
}

#[test]
fn an_icon_keeps_its_pixel_hit_width_when_the_campaign_window_grows() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&super::reading::Placed);
    let a = marked(H1936 + 100, &[("m", H1936 + 50, true)]);
    let mut b = a.clone();
    let mut st = a.step(H1936 + 200).unwrap();
    st.reading("A", &known(3));
    b.change(&st.finish().unwrap()).unwrap();
    let mut panel = chart_panel((700.0, 300.0));
    panel.set_model(widget_core::model::Valid::new(a).unwrap(), Some(widget_core::model::Valid::new(b).unwrap()));
    panel.rebuild(&cx, Fades::NONE);
    let l = panel.layout().unwrap().clone();
    assert_eq!((l.window, l.window_next), ((0.0, 100.0), (0.0, 200.0)), "the whole campaign doubles");
    let icon = &l.markers[0];
    assert!(icon.icon.is_some());
    panel.pose(&cx, &Clock::still(1.0));
    let centre = l.plot.x0 + (icon.at - l.window_next.0) * l.plot.width() / (l.window_next.1 - l.window_next.0);
    let at = Point::new(centre + 7.0, l.marker_lane.centre().y);
    assert_eq!(press_release(&cx, &mut panel, at), vec![Intent::Seek { hour: H1936 + 50 }], "the icon is still 18 px wide at the end of the glide, so 7 px right of its centre is the icon");
}

#[test]
fn a_marker_cannot_take_a_tick_click_before_its_own_slot_is_half_visible() {
    let kit = Kit::new();
    let cx = kit.cx().with_art(&super::reading::Placed);
    let mut panel = shown_panel(&kit, marked(H1936 + 100, &[("tick", H1936 + 50, false)]), (700.0, 300.0));
    panel.set_model(widget_core::model::Valid::new(marked(H1936 + 100, &[("tick", H1936 + 50, false), ("icon", H1936 + 51, true)])).unwrap(), None);
    panel.rebuild(&cx, Fades { enter: 0.25, exit: 0.25 });
    let l = panel.layout().unwrap().clone();
    let (tick, icon) = (&l.markers[0], &l.markers[1]);
    assert!(tick.icon.is_none() && icon.icon.is_some());
    let at = Point::new(icon.hit.centre().x, l.marker_lane.centre().y);
    assert!((l.to_px(tick.at) - at.x).abs() < f32::midpoint(kit.styles.time_chart.marker_icon, 0.0), "the tick reaches under the icon's centre");
    panel.pose(&cx, &Clock::still(0.0));
    assert_eq!(press_release(&cx, &mut panel, at), vec![Intent::Seek { hour: H1936 + 50 }], "the entering icon is invisible, so the tick under it takes the click");
    panel.pose(&cx, &Clock { dt: 0.25, ..Clock::still(0.0) });
    assert_eq!(press_release(&cx, &mut panel, at), vec![Intent::Seek { hour: H1936 + 51 }], "the icon has entered and is painted over the tick");
}

fn trailing_glide() -> (TimeChartModel, TimeChartModel) {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 96, "V", Format::Integer);
    b.trailing_days(4);
    b.line("A", who("A", 0)).readings((0..=96).map(|h| (H1936 + h, known(i64::from(h)))));
    let a = b.build().unwrap().into_model();
    let mut n = a.clone();
    let mut st = a.step(H1936 + 120).unwrap();
    for h in 97..=120 {
        st.reading_at("A", H1936 + h, &known(i64::from(h)));
    }
    n.change(&st.finish().unwrap()).unwrap();
    (a, n)
}

fn resting_in_a_glide(kit: &Kit, x: f32) -> widget_core::Panel<TimeChart> {
    let cx = kit.cx();
    let (a, n) = trailing_glide();
    let mut panel = chart_panel((720.0, 420.0));
    panel.set_model(widget_core::model::Valid::new(a).unwrap(), Some(widget_core::model::Valid::new(n).unwrap()));
    panel.rebuild(&cx, Fades::NONE);
    let l = panel.layout().unwrap().clone();
    assert_eq!((l.window, l.window_next), ((0.0, 96.0), (24.0, 120.0)));
    panel.pose(&cx, &Clock::still(0.0));
    let _ = panel.pointer_move(&cx, Point::new(l.plot.x0 + x * l.plot.width(), l.plot.centre().y));
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    panel
}

#[test]
fn keyboard_pin_uses_the_hour_shown_under_a_resting_pointer() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut panel = resting_in_a_glide(&kit, 0.5);
    assert_eq!(panel.state().hover, Some(H1936 + 48));
    panel.pose(&cx, &Clock::still(0.5));
    assert_eq!(panel.tooltip().and_then(|t| t.hour), Some(H1936 + 60), "half way through the glide the pointer rests over hour 60");
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.5));
    assert_eq!(panel.layout().unwrap().hover.as_ref().map(|h| h.hour), Some(H1936 + 60), "the crosshair stands at the hour the tooltip names");
    assert_eq!(panel.tooltip().and_then(|t| t.hour), Some(H1936 + 60));
    let _ = keyed(&kit, &mut panel, Nav::Pin);
    assert_eq!(panel.state().pinned, Some(crate::layout::Pin { hour: H1936 + 60, gap: None }), "Pin pins the hour the tooltip named");
}

#[test]
fn a_resting_hover_survives_its_original_column_leaving_the_clip() {
    let kit = Kit::new();
    let cx = kit.cx();
    let mut panel = resting_in_a_glide(&kit, 0.05);
    assert_eq!(panel.state().hover, Some(H1936 + 5));
    panel.pose(&cx, &Clock::still(0.5));
    assert_eq!(panel.tooltip().and_then(|t| t.hour), Some(H1936 + 17), "hour 5 has left the plot; the pointer rests over hour 17");
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.5));
    let l = panel.layout().unwrap().clone();
    let tip = panel.tooltip().expect("the hour under the resting pointer");
    assert_eq!(tip.hour, Some(H1936 + 17));
    let drawn = l.plot.x0 + (17.0 - 12.0) * l.plot.width() / 96.0;
    assert!((tip.anchor.x0 - drawn).abs() < 0.05, "hour 17 is drawn at {drawn} and its tooltip points at {}", tip.anchor.x0);
}

fn zoomed_and_dragged(kit: &Kit) -> (widget_core::Panel<TimeChart>, Point, Option<crate::Zoom>) {
    let cx = kit.cx();
    let mut panel = shown_panel(kit, branch(H1936, H1936 + 2000), (700.0, 300.0));
    let plot = panel.layout().unwrap().plot;
    let from = Point::new(plot.x0 + 0.25 * plot.width(), plot.centre().y);
    for _ in 0..6 {
        let _ = panel.wheel(&cx, from, Point::new(0.0, -1.0), widget_core::Step::Free);
        panel.rebuild(&cx, Fades::NONE);
    }
    assert!(matches!(panel.state().zoom, Some(crate::Zoom::Window(..))));
    let to = Point::new(from.x + 40.0, from.y);
    let _ = panel.pointer_move(&cx, from);
    let _ = panel.press(&cx, from, widget_core::Button::Primary);
    let _ = panel.pointer_move(&cx, to);
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    let zoom = panel.state().zoom;
    (panel, to, zoom)
}

#[test]
fn resizing_under_a_stationary_drag_does_not_pan_the_chart_again() {
    let kit = Kit::new();
    let cx = kit.cx();
    let (mut panel, _, panned) = zoomed_and_dragged(&kit);
    assert!(panel.state().drag.as_ref().is_some_and(|d| d.moved), "the drag has panned");
    panel.resize((450.0, 300.0));
    panel.rebuild(&cx, Fades::NONE);
    panel.pose(&cx, &Clock::still(0.0));
    panel.rebuild(&cx, Fades::NONE);
    assert_eq!(panel.state().zoom, panned, "a resize under the still pointer is not a pointer move");
}

#[test]
fn losing_focus_ends_a_chart_drag() {
    let kit = Kit::new();
    let cx = kit.cx();
    let (mut panel, to, panned) = zoomed_and_dragged(&kit);
    let _ = panel.focus(&cx, false);
    assert_eq!(panel.state().drag, None, "losing focus ends the drag");
    let _ = panel.pointer_move(&cx, Point::new(to.x + 60.0, to.y));
    assert_eq!(panel.state().zoom, panned, "a later move does not pan");
}

#[test]
fn replacing_a_marker_during_a_press_cannot_seek_to_its_replacement() {
    let kit = Kit::new();
    let cx = kit.cx();
    let with = |origin: i32| marked_from(origin, origin + 100, &[("m", origin + 50, false)]);
    let mut panel = shown_panel(&kit, with(H1936), (700.0, 300.0));
    let l = panel.layout().unwrap().clone();
    let at = Point::new(l.markers[0].hit.centre().x, l.marker_lane.centre().y);
    let _ = panel.pointer_move(&cx, at);
    let _ = panel.press(&cx, at, widget_core::Button::Primary);
    shown(&kit, &mut panel, marked(H1936 + 100, &[]));
    shown(&kit, &mut panel, with(H1936 + 500));
    let again = panel.layout().unwrap();
    assert!((again.markers[0].hit.centre().x - at.x).abs() < 0.5, "the replacement stands where the pressed marker stood");
    assert_eq!(panel.release(&cx, at, widget_core::Button::Primary), Vec::new(), "the pressed marker is gone, so its release seeks nowhere");
}

fn pinned_gap_recordings() -> (TimeChartModel, TimeChartModel) {
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 80, "V", Format::Integer);
    b.gap(H1936 + 15, Some(H1936 + 35), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings([(H1936, known(1)), (H1936 + 10, known(2)), (H1936 + 40, known(3)), (H1936 + 80, known(4))]);
    let a = b.build().unwrap().into_model();
    let mut b = TimeChartBuilder::lines(H1936, H1936 + 80, "V", Format::Integer);
    b.first(H1936 + 25);
    b.gap(H1936 + 15, Some(H1936 + 24), crate::Darkness::Gap, "Game not running");
    b.line("A", who("A", 0)).readings([(H1936 + 30, known(3)), (H1936 + 80, known(4))]);
    (a, b.build().unwrap().into_model())
}

#[test]
fn a_gap_pin_settles_once_when_the_new_recording_starts_after_the_gap() {
    let kit = Kit::new();
    let size = (600.0, 300.0);
    let (a, b) = pinned_gap_recordings();
    let mut panel = shown_panel(&kit, a.clone(), size);
    let l = panel.layout().unwrap().clone();
    let at = Point::new(l.to_px(25.0), l.plot.centre().y);
    let _ = click(&kit, &mut panel, at);
    assert_eq!(panel.state().pinned, Some(crate::layout::Pin { hour: H1936 + 25, gap: Some(RowKey::from(format!("gap:{}", H1936 + 15).as_str())) }), "the click pins hour 25 in the gap");
    let valid = |m: &TimeChartModel| Some((widget_core::model::Valid::new(m.clone()).unwrap(), None));
    let step = |model, pokes| widget_core::testing::Step { model, revision: 1, size, pokes };
    let steps = vec![step(valid(&a), Vec::new()), step(None, vec![widget_core::testing::Poke::Click(at)]), step(valid(&b), vec![widget_core::testing::Poke::Leave])];
    let check = widget_core::testing::KeptKit { seed: 1, ..super::reading::kit_of(&kit) };
    let result = widget_core::testing::kept_matches_full(&check, &steps);
    assert!(result.is_ok(), "{result:?}");
    shown(&kit, &mut panel, b);
    assert_eq!(panel.state().pinned, None, "the gap now ends before the recording's first hour, so the pin goes on the first settle");
}

fn many_gaps(n: i32) -> TimeChartModel {
    let hour = H1936 + 10 * n + 200;
    let mut b = TimeChartBuilder::lines(H1936, hour, "V", Format::Integer);
    b.trailing_days(4);
    let reason = "The game was not running while this stretch of the campaign was played elsewhere";
    for i in 0..n {
        b.gap(H1936 + 10 * i, Some(H1936 + 10 * i + 4), crate::Darkness::Gap, reason);
    }
    b.gap(hour - 50, Some(hour - 30), crate::Darkness::Gap, reason);
    b.line("A", who("A", 0)).readings([(hour - 90, known(1)), (hour - 60, known(2)), (hour - 20, known(3)), (hour, known(4))]);
    b.build().unwrap().into_model()
}

fn second_move_allocations(kit: &Kit, n: i32) -> u64 {
    let cx = kit.cx();
    let mut panel = shown_panel(kit, many_gaps(n), (700.0, 300.0));
    let l = panel.layout().unwrap().clone();
    assert_eq!(l.gaps.len(), 1, "one gap is in the window");
    let g = &l.gaps[0];
    let y = l.plot.centre().y;
    let _ = panel.pointer_move(&cx, Point::new(l.to_px(g.x0 + 2.0), y));
    assert!(matches!(panel.state().over, Some(ChartTarget::Gap(_))), "{:?}", panel.state().over);
    let before = super::allocations();
    let _ = panel.pointer_move(&cx, Point::new(l.to_px(g.x0 + 6.0), y));
    let spent = super::allocations() - before;
    assert!(matches!(panel.state().over, Some(ChartTarget::Gap(_))));
    spent
}

#[test]
fn hovering_one_chart_gap_does_not_allocate_for_offscreen_gaps() {
    let kit = Kit::new();
    let few = second_move_allocations(&kit, 15);
    let many = second_move_allocations(&kit, 1500);
    assert_eq!(many, few, "a move within the one visible gap allocates the same with 1,500 gaps behind the window as with 15");
}

use std::collections::VecDeque;

use app_base::x2;
use egui::{Event, EventFilter, Id, Key, Modifiers, Order, PointerButton, Pos2, Rect, Sense, Vec2, pos2, vec2};

use crate::random::Random;

struct Place {
    id: Id,
    rect: Rect,
    sense: Sense,
    on: bool,
    filter: Option<EventFilter>,
}

struct Plane {
    order: Order,
    id: Id,
    at: Pos2,
    places: Vec<Place>,
}

const SIZE: Vec2 = Vec2::new(640.0, 420.0);

fn sense(r: &mut Random) -> Sense {
    match r.below(9) {
        0 => Sense::hover(),
        1..=3 => Sense::click(),
        4 => Sense::drag(),
        5 => Sense::click_and_drag(),
        6 => Sense::CLICK,
        7 => Sense::CLICK | Sense::DRAG,
        _ => Sense::focusable_noninteractive(),
    }
}

fn place(r: &mut Random, id: Id, size: Vec2) -> Place {
    let at = if r.one_in(3) { pos2((r.below(12) * 25) as f32, (r.below(8) * 25) as f32) } else { pos2(r.length(size.x), r.length(size.y)) };
    let own = match r.below(5) {
        0 => vec2(r.length(12.0), r.length(12.0)),
        1 => vec2(r.length(300.0), r.length(200.0)),
        2 => vec2(50.0, 25.0),
        _ => vec2(10.0 + r.length(80.0), 6.0 + r.length(30.0)),
    };
    let filter = r.one_in(6).then(|| EventFilter { tab: r.one_in(3), horizontal_arrows: r.one_in(2), vertical_arrows: r.one_in(2), escape: r.one_in(3) });
    Place { id, rect: Rect::from_min_size(at, own), sense: sense(r), on: !r.one_in(12), filter }
}

fn planes(r: &mut Random, page: usize) -> Vec<Plane> {
    let mut out = Vec::new();
    for (at, order) in [Order::Background, Order::Middle, Order::Foreground, Order::Tooltip].into_iter().enumerate() {
        if at > 0 && r.one_in(2) {
            continue;
        }
        let id = Id::new(("plane", page, at));
        let size = if at == 0 { SIZE } else { vec2(60.0 + r.length(300.0), 40.0 + r.length(200.0)) };
        let origin = if at == 0 { Pos2::ZERO } else { pos2(r.length(400.0), r.length(260.0)) };
        let places = (0..2 + r.below(12)).map(|n| place(r, Id::new(("place", page, at, n)), size)).collect();
        out.push(Plane { order, id, at: origin, places });
    }
    out
}

fn mods(r: &mut Random) -> Modifiers {
    match r.below(8) {
        0 => Modifiers::SHIFT,
        1 => Modifiers { ctrl: true, command: true, ..Default::default() },
        2 => Modifiers::ALT,
        _ => Modifiers::NONE,
    }
}

pub fn pages(r: &mut Random, count: usize) {
    for page in 0..count {
        let ctx = egui::Context::default();
        let mut planes = planes(r, page);
        let (mut time, mut at) = (0.0_f64, pos2(100.0, 100.0));
        let mut held: Vec<PointerButton> = Vec::new();
        let modal = r.one_in(6).then(|| planes[r.below(planes.len())].id).filter(|_| planes.len() > 1);
        x2::raw("N\n");
        let mut again: VecDeque<(f64, bool)> = VecDeque::new();
        for turn in 0..60 + r.below(100) {
            let next = again.pop_front();
            time += next.map_or_else(|| *r.pick(&[0.016, 0.016, 0.016, 0.05, 0.12, 0.31, 0.85]), |(gap, _)| gap);
            if r.one_in(25) {
                let which = r.below(planes.len());
                match r.below(4) {
                    0 if which > 0 => planes[which].at += vec2(r.length(40.0) - 20.0, r.length(40.0) - 20.0),
                    1 if planes[which].places.len() > 1 => {
                        let gone = r.below(planes[which].places.len());
                        planes[which].places.remove(gone);
                    }
                    _ => {
                        let id = Id::new(("place", page, which, 100 + turn));
                        let new = place(r, id, vec2(200.0, 150.0));
                        planes[which].places.push(new);
                    }
                }
            }
            let mut events = Vec::new();
            let mut has_key = false;
            if let Some((_, pressed)) = next {
                held.retain(|own| *own != PointerButton::Primary);
                if pressed {
                    held.push(PointerButton::Primary);
                }
                events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE });
            }
            for _ in 0..if turn < 2 || next.is_some() { 0 } else { r.below(3) } {
                events.push(match r.below(12) {
                    0..=3 => {
                        at = if r.one_in(3) { at + vec2(r.length(8.0) - 4.0, r.length(8.0) - 4.0) } else {
                            let plane = r.pick(&planes);
                            let place = &plane.places[r.below(plane.places.len())];
                            let (x, y) = (r.between(-0.3, 1.3), r.between(-0.3, 1.3));
                            plane.at + place.rect.lerp_inside(vec2(x, y)).to_vec2()
                        };
                        Event::PointerMoved(at)
                    }
                    4..=6 if !has_key => {
                        let button = if let Some(own) = held.pop().filter(|_| !r.one_in(6)) {
                            events.push(Event::PointerButton { pos: at, button: own, pressed: false, modifiers: Modifiers::NONE });
                            break;
                        } else {
                            *r.pick(&[PointerButton::Primary, PointerButton::Primary, PointerButton::Primary, PointerButton::Secondary, PointerButton::Middle])
                        };
                        if held.contains(&button) {
                            continue;
                        }
                        held.push(button);
                        events.push(Event::PointerButton { pos: at, button, pressed: true, modifiers: mods(r) });
                        break;
                    }
                    7 if r.one_in(3) && events.is_empty() && held.is_empty() => {
                        events.push(Event::PointerGone);
                        break;
                    }
                    _ if has_key => continue,
                    _ => {
                        has_key = true;
                        let key = *r.pick(&[Key::Tab, Key::Tab, Key::Tab, Key::ArrowDown, Key::ArrowUp, Key::ArrowLeft, Key::ArrowRight, Key::Enter, Key::Space, Key::Escape, Key::A]);
                        let modifiers = if key == Key::Tab && r.one_in(3) { Modifiers::SHIFT } else { mods(r) };
                        Event::Key { key, physical_key: None, pressed: !r.one_in(8), repeat: false, modifiers }
                    }
                });
            }
            if next.is_none() && held == [PointerButton::Primary] && matches!(events.last(), Some(Event::PointerButton { pressed: true, .. })) && r.one_in(2) {
                for _ in 0..1 + r.below(3) {
                    again.extend([(0.03, false), (*r.pick(&[0.05, 0.12, 0.2, 0.26, 0.32]), true)]);
                }
                again.push_back((0.03, false));
            }
            let filters: String = planes.iter().flat_map(|plane| &plane.places).filter_map(|place| place.filter.map(|f| format!("K {:016x} {}\n", place.id.value(), u8::from(f.horizontal_arrows) | u8::from(f.vertical_arrows) << 1 | u8::from(f.tab) << 2 | u8::from(f.escape) << 3))).collect();
            for events in [Vec::new(), events, Vec::new(), Vec::new()] {
            x2::raw(&format!("{filters}Z {}\n", modal.filter(|_| turn > 0 || events.is_empty()).map_or_else(|| "-".to_owned(), |id| format!("{:016x}", id.value()))));
            let before = app_ui::x2::before(&ctx);
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)), time: Some(time), events: events.clone(), focused: true, ..Default::default() };
            let _ = ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                for plane in &planes {
                    egui::Area::new(plane.id).order(plane.order).fixed_pos(plane.at).constrain(false).fade_in(false).show(&ctx, |ui| {
                        for place in &plane.places {
                            let rect = place.rect.translate(plane.at.to_vec2());
                            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                            if !place.on {
                                child.disable();
                            }
                            let response = child.interact(rect, place.id, place.sense);
                            if let Some(filter) = place.filter.filter(|_| response.has_focus()) {
                                ctx.memory_mut(|memory| memory.set_focus_lock_filter(place.id, filter));
                            }
                        }
                    });
                    if modal == Some(plane.id) {
                        ctx.memory_mut(|memory| memory.set_modal_layer(egui::LayerId::new(plane.order, plane.id)));
                    }
                }
            });
            app_ui::x2::after(&ctx, before, &events, time);
            }
        }
    }
}

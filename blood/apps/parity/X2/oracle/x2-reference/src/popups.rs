use std::fmt::Write as _;
use std::sync::Arc;

use app_base::x2::{self, bits};
use app_ui::components::{self as kit_ui, AnchorRect, Kind, Kit, MenuItem, PopoverAlign, PopoverConfig, Size};
use app_ui::menu::{self, Modal, host, modal};
use egui::emath::GuiRounding as _;
use egui::{Event, Id, Key, Modifiers, PointerButton, Pos2, Rect, Sense, TouchDeviceId, TouchId, TouchPhase, pos2, vec2};
use scene_style::{Mode, Scale, Theme, Tokens};

use crate::boxes::Ruled;
use crate::random::Random;

const ALIGNS: [PopoverAlign; 3] = [PopoverAlign::Start, PopoverAlign::Centre, PopoverAlign::End];

fn name(id: Id) -> String {
    format!("{:016x}", id.value())
}

fn targets(ctx: &egui::Context) -> Vec<Rect> {
    ctx.viewport(|viewport| viewport.prev_pass.widgets.layers().flat_map(|(layer, list)| list.iter().filter(|w| w.sense.senses_click() && w.interact_rect.is_positive()).map(|w| (layer.order, w.interact_rect)).collect::<Vec<_>>()).filter(|(order, _)| *order != egui::Order::Background).map(|(_, rect)| rect).collect())
}

pub fn popups(r: &mut Random, count: usize, _: &mut String) {
    for page in 0..count {
        let ctx = egui::Context::default();
        menu::measure_with(&ctx, Arc::new(Ruled));
        let (look, scale) = (r.below(2), *r.pick(&[1.0, 1.25, 1.5]));
        let tokens = Tokens::resolve(Theme::built_in([Mode::Dark, Mode::Light][look]), Scale::new(scale).unwrap());
        let reduced = r.one_in(8);
        let kit = Kit::new(&tokens, &tokens.styles(), reduced);
        let size = vec2((420 + r.below(900)) as f32, (300 + r.below(500)) as f32);
        let base = Id::new(("base", page));
        let triggers = [Id::new(("menu", page)), Id::new(("panel", page)), Id::new(("dialog", page))];
        let spots = triggers.map(|_| Rect::from_min_size(pos2(r.length(size.x - 80.0), r.length(size.y - 30.0)), vec2(70.0, 26.0)).round_ui());
        let ids = [Id::new(("A", page)), Id::new(("B", page)), Id::new(("D", page))];
        let rows = 2 + r.below(7);
        let dead = r.below(rows * 2);
        let (mut panel_open, mut dialog_open, mut more) = (false, false, false);
        let mut texts = [String::from("name"), String::new()];
        let mut chosen = [0usize, 1];
        let options: Vec<(usize, String)> = (0..4).map(|at| (at, format!("Option {at}"))).collect();
        let expands = r.one_in(2);
        let sides = [r.below(3), r.below(3)];
        let aligns = sides.map(|side| ALIGNS[side]);
        x2::raw(&format!("P {look} {} {} {} {} {} {}\n", bits(scale), u8::from(reduced), bits(size.x), bits(size.y), sides[0], sides[1]));
        x2::raw(&format!("I {} {}\n", triggers.map(name).join(" "), ids.map(name).join(" ")));
        x2::raw(&format!("I {} {} {}\n", triggers.map(|id| name(id.with("hover tip"))).join(" "), name(ids[2].with("backdrop")), name(ids[2].with("backdrop hit"))));
        x2::raw(&format!("I {} {rows} {dead} {}\n", (0..rows).map(|at| name(ids[0].with(("row", at)))).collect::<Vec<_>>().join(" "), u8::from(expands)));
        for own in [ids[1], ids[2]] {
            let select = own.with("select");
            x2::raw(&format!("I {} {} {} {} {}\n", name(own.with("text")), name(own.with("button")), name(select), name(select.with("trigger")), (0..4).map(|at| name(select.with(("option", at)))).collect::<Vec<_>>().join(" ")));
        }
        let (mut time, mut at, mut held, mut finger) = (0.0_f64, pos2(1.0, 1.0), None::<PointerButton>, false);
        let touch = |phase: TouchPhase, pos: Pos2| Event::Touch { device_id: TouchDeviceId(1), id: TouchId(1), phase, pos, force: None };
        let mut sizes: std::collections::HashMap<Id, egui::Vec2> = std::collections::HashMap::new();
        for _ in 0..80 + r.below(80) {
            time += *r.pick(&[0.016, 0.016, 0.016, 0.033, 0.05, 0.2, 0.4]);
            let (mut events, mut later) = (Vec::new(), Vec::new());
            if let Some(button) = held {
                let rests = finger && r.one_in(2);
                if rests {
                    time += 0.9;
                }
                held = held.filter(|_| rests || r.one_in(5));
                if !rests && r.one_in(4) {
                    at += vec2(r.length(6.0) - 3.0, r.length(6.0) - 3.0);
                    events.push(Event::PointerMoved(at));
                }
                if held.is_none() {
                    if finger {
                        events.push(touch(TouchPhase::End, at));
                        later.push(Event::PointerGone);
                        finger = false;
                    }
                    events.push(Event::PointerButton { pos: at, button, pressed: false, modifiers: Modifiers::NONE });
                }
            } else {
                match r.below(10) {
                    0..=3 => {
                        let on = targets(&ctx);
                        at = match r.below(5) {
                            0 => pos2(r.length(size.x), r.length(size.y)),
                            1 | 2 if !on.is_empty() => r.pick(&on).center(),
                            _ => r.pick(&spots).center(),
                        };
                        let presses = !r.one_in(3);
                        finger = presses && r.one_in(8);
                        if finger {
                            events.push(touch(TouchPhase::Start, at));
                        }
                        events.push(Event::PointerMoved(at));
                        if presses {
                            let button = if !finger && r.one_in(6) { *r.pick(&[PointerButton::Secondary, PointerButton::Middle]) } else { PointerButton::Primary };
                            held = Some(button);
                            events.push(Event::PointerButton { pos: at, button, pressed: true, modifiers: Modifiers::NONE });
                        }
                    }
                    4..=7 => {
                        let key = *r.pick(&[Key::Tab, Key::Tab, Key::Tab, Key::ArrowDown, Key::ArrowUp, Key::Home, Key::End, Key::Enter, Key::Enter, Key::Space, Key::Escape]);
                        let modifiers = if key == Key::Tab && r.one_in(3) { Modifiers::SHIFT } else { Modifiers::NONE };
                        events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                    }
                    8 if r.one_in(4) => events.push(Event::PointerGone),
                    _ => {}
                }
            }
            for (pass, events) in [events, later].into_iter().enumerate() {
            if pass == 1 || events.is_empty() {
                time += 0.016;
            }
            kit_ui::note_input(&ctx, &events);
            let before = app_ui::x2::before(&ctx);
            let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(time), events: events.clone(), focused: true, ..Default::default() };
            let (mut told, mut shown) = (String::new(), String::new());
            let _ = ctx.run_ui(raw, |ui| {
                let ctx = ui.ctx().clone();
                let _ = write!(told, "D {}", bits(ctx.input(|input| input.stable_dt)));
                let mut clicked = [false; 3];
                egui::Area::new(base).order(egui::Order::Background).fixed_pos(Pos2::ZERO).constrain(false).fade_in(false).show(&ctx, |ui| {
                    for (at, id) in triggers.into_iter().enumerate() {
                        let response = kit_ui::on_hover_tooltip(ui.interact(spots[at], id, Sense::click()), &kit, "What this button is for", false);
                        clicked[at] = response.clicked();
                    }
                });
                let closes = clicked[0] && kit_ui::popover_is_open(&ctx, ids[0]);
                if clicked[0] && !closes {
                    kit_ui::popover_open(&ctx, ids[0], Some(triggers[0]));
                }
                if kit_ui::popover_is_open(&ctx, ids[0]) {
                    let config = PopoverConfig::new(ids[0], AnchorRect::of(spots[0]), "Menu").align(aligns[0]).opener(kit_ui::popover_opener(&ctx, ids[0]));
                    let out = menu::popover(&ctx, &kit, config, |m| {
                        let mut open = Vec::new();
                        let mut first = None;
                        for row in 0..rows {
                            let label = format!("Row {row}");
                            let response = m.item_as(ids[0].with(("row", row)), &MenuItem::new(&label).disabled(row == dead));
                            if row != dead {
                                open.push(response.id);
                                first = first.or_else(|| Some(response.clone()));
                                if response.clicked() {
                                    m.scope.close();
                                }
                            }
                        }
                        if let Some(first) = first {
                            m.scope.autofocus(&first);
                        }
                        kit_ui::menu_keys(&ctx, &open);
                    });
                    if out.closed || closes {
                        kit_ui::popover_close(&ctx, ids[0], true);
                    }
                    let _ = write!(told, " A{}", out.close_reason.map_or_else(|| if closes { "Programmatic" } else { "-" }.to_owned(), |reason| format!("{reason:?}")));
                }
                if clicked[1] {
                    panel_open = true;
                }
                if panel_open {
                    let config = PopoverConfig::new(ids[1], AnchorRect::of(spots[1]), "Panel").align(aligns[1]).opener(Some(triggers[1]));
                    let out = menu::popover(&ctx, &kit, config, |m| {
                        m.scope.expand_in_place = expands;
                        m.field(ids[1].with("text"), &mut texts[0], "Name", "Name", None);
                        if let Some(new) = m.select(ids[1].with("select"), "Choice", &chosen[0], &options, 120.0) {
                            chosen[0] = new;
                        }
                        if m.button_as(ids[1].with("button"), Kind::Secondary, Size::Regular, None, "More", true).clicked() {
                            more = !more;
                        }
                        if more {
                            for row in 0..5 {
                                m.item_as(ids[1].with(("more", row)), &MenuItem::new("One more"));
                            }
                        }
                    });
                    if out.closed {
                        panel_open = false;
                    }
                    let _ = write!(told, " B{}", out.close_reason.map_or_else(|| "-".to_owned(), |reason| format!("{reason:?}")));
                }
                if clicked[2] {
                    dialog_open = true;
                }
                if dialog_open {
                    let own = Modal { id: ids[2], label: "Dialog", width: 260.0, height: None, radius: None };
                    let out = modal(&ctx, &kit, &own, |m| {
                        m.field(ids[2].with("text"), &mut texts[1], "Title", "Title", None);
                        if let Some(new) = m.select(ids[2].with("select"), "Choice", &chosen[1], &options, 120.0) {
                            chosen[1] = new;
                        }
                        m.button_as(ids[2].with("button"), Kind::Primary, Size::Regular, None, "Done", true).clicked()
                    });
                    if out.dismissed || out.inner {
                        dialog_open = false;
                        if out.inner && !out.dismissed {
                            modal::closed(&ctx, ids[2]);
                        }
                    }
                    let _ = write!(told, " D{}", if dialog_open { "-" } else { "Dismissed" });
                }
                modal::after_frame(&ctx);
                for sheet in host::finish(&ctx, &kit) {
                    let laid = vec2(sheet.laid.size.0, sheet.laid.size.1);
                    let used = sizes.insert(sheet.id, laid).unwrap_or(laid);
                    let _ = writeln!(shown, "S {} {} {} {} {} {} {} {}", name(sheet.id), bits(sheet.origin.0), bits(sheet.origin.1), bits(laid.x), bits(laid.y), bits(used.x), bits(used.y), bits(sheet.opacity));
                }
            });
            x2::raw(&format!("{told}\n"));
            app_ui::x2::after(&ctx, before, &events, time);
            x2::raw(&shown);
            sizes.retain(|id, _| shown.contains(&name(*id)));
            }
        }
    }
}

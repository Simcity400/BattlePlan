use std::fmt::Write as _;

use app_base::x2::{bits, escaped};
use egui::text::{CCursor, CharIndex};
use egui::{Event, Id, ImeEvent, Key, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};

use crate::random::Random;

fn mods(r: &mut Random) -> Modifiers {
    match r.below(9) {
        0 | 1 => Modifiers::SHIFT,
        2 | 3 => Modifiers { ctrl: true, command: true, ..Default::default() },
        4 => Modifiers { ctrl: true, command: true, shift: true, ..Default::default() },
        5 => Modifiers::ALT,
        _ => Modifiers::NONE,
    }
}

fn typed(r: &mut Random) -> String {
    (*r.pick(&["a", "b", " ", "Z", "ä", "7", ".", ",", "_", "'", "你", "e\u{301}", "\u{1f600}", "word ", "3.5", "\n", "www.example.com", "\u{1f1e9}\u{1f1ea}", "カタ", "x-y"])).to_owned()
}

pub fn fields(r: &mut Random, count: usize, out: &mut String) {
    for _ in 0..count {
        let ctx = egui::Context::default();
        let id = Id::new("field");
        let mut text = if r.one_in(3) { String::new() } else { r.text(6).replace('\n', " ") };
        let room = 30.0 + r.length(200.0);
        let rect = Rect::from_min_size(pos2(20.0, 30.0), vec2(room, 24.0));
        let (mut time, mut at, mut held, mut composing, mut shift) = (0.0_f64, pos2(5.0, 5.0), false, false, 0.0_f32);
        let _ = writeln!(out, "N {}", escaped(&text));
        for turn in 0..50 + r.below(80) {
            time += *r.pick(&[0.016, 0.1, 0.1, 0.25, 0.5, 0.85, 0.95, 1.2, 4.0]);
            let mut events = Vec::new();
            if composing {
                composing = !r.one_in(3);
                events.push(Event::Ime(if composing {
                    let own = (*r.pick(&["n", "ni", "ni hao", "你好", ""])).to_owned();
                    composing = !own.is_empty();
                    let length = own.chars().count();
                    let from = r.below(length + 1);
                    let to = from + r.below(length - from + 1);
                    ImeEvent::Preedit { text: own, active_range_chars: r.one_in(2).then_some(from..to) }
                } else {
                    ImeEvent::Commit((*r.pick(&["你", "你好", "", "x"])).to_owned())
                }));
            } else {
                match r.below(16) {
                    0..=3 => events.push(Event::Text(typed(r))),
                    4..=8 => {
                        let key = *r.pick(if held { &[Key::ArrowLeft, Key::Home, Key::End, Key::Backspace][..] } else { &[Key::ArrowLeft, Key::ArrowLeft, Key::ArrowRight, Key::ArrowRight, Key::Home, Key::End, Key::ArrowUp, Key::ArrowDown, Key::Backspace, Key::Backspace, Key::Delete, Key::A, Key::H, Key::K, Key::U, Key::W, Key::Z, Key::Z, Key::Y, Key::Enter, Key::B][..] });
                        let mut modifiers = mods(r);
                        if key == Key::Delete {
                            modifiers.shift = false;
                        }
                        if key == Key::Enter && !r.one_in(3) {
                            modifiers = Modifiers::NONE;
                        }
                        events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                    }
                    9 => events.push(Event::Paste(r.text(4))),
                    10 => events.push(if r.one_in(2) { Event::Copy } else { Event::Cut }),
                    11 => {
                        composing = true;
                        events.push(Event::Ime(ImeEvent::Preedit { text: "k".to_owned(), active_range_chars: Some(1..1) }));
                    }
                    12..=14 => {
                        if held {
                            if r.one_in(2) {
                                at = pos2(r.between(rect.left() - 30.0, rect.right() + 30.0), 40.0);
                                events.push(Event::PointerMoved(at));
                            } else {
                                held = false;
                                events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
                            }
                        } else {
                            if r.one_in(2) {
                                at = if r.one_in(8) { pos2(300.0, 200.0) } else { pos2(r.between(rect.left(), rect.right()), 40.0) };
                                events.push(Event::PointerMoved(at));
                            }
                            held = true;
                            events.push(Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: if r.one_in(4) { Modifiers::SHIFT } else { Modifiers::NONE } });
                        }
                    }
                    _ => {}
                }
            }
            if held && r.one_in(2) && matches!(events.last(), Some(Event::PointerButton { pressed: true, .. })) {
                held = false;
                let _ = ctx;
            }
            let quick = !held && matches!(events.last(), Some(Event::PointerButton { pressed: true, .. }));
            let set = r.one_in(40).then(|| r.text(9).replace('\n', " ")).filter(|new| new.chars().count() >= text.chars().count());
            if let Some(new) = &set {
                text.clone_from(new);
            }
            let asks = turn == 0 && r.one_in(2) || r.one_in(20);
            for round in 0..4 {
                if round == 1 && !quick {
                    continue;
                }
                if round >= 2 {
                    events = Vec::new();
                }
                if round == 1 {
                    time += 0.05;
                    events = vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }];
                }
                if asks && round == 0 {
                    ctx.memory_mut(|memory| memory.request_focus(id));
                }
                let raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(640.0, 400.0))), time: Some(time), events: events.clone(), focused: true, ..Default::default() };
                let mut answer = String::new();
                let output = ctx.run_ui(raw, |ui| {
                    let ctx = ui.ctx().clone();
                    let is_on = ctx.memory(|memory| memory.has_focus(id));
                    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                    let edit = egui::TextEdit::singleline(&mut text).id(id).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).vertical_align(egui::Align::Center).desired_width(room);
                    let shown = edit.show(&mut child);
                    let response = shown.response.response.clone();
                    let index = |p: Pos2| shown.galley.cursor_from_pos(p - shown.text_clip_rect.min + vec2(shift + shown.galley.rect.left(), 0.0)).index.0;
                    let mut given = String::new();
                    let _ = writeln!(given, "T {:016x} {} {}", time.to_bits(), u8::from(is_on), set.as_ref().filter(|_| round == 0).map_or_else(|| "-".to_owned(), |new| escaped(new)));
                    for event in &events {
                        let _ = match event {
                            Event::Ime(ImeEvent::Preedit { text, active_range_chars }) => writeln!(given, "e composing {} {}", active_range_chars.as_ref().map_or_else(|| "- -".to_owned(), |range| format!("{} {}", range.start, range.end)), escaped(text)),
                            Event::Ime(ImeEvent::Commit(text)) => writeln!(given, "e composed {}", escaped(text)),
                            other => {
                                app_base::x2::event(&mut given, other);
                                Ok(())
                            }
                        };
                    }
                    if let Some(p) = response.interact_pointer_pos() {
                        let any_pressed = ctx.input(|input| input.pointer.any_pressed());
                        let is_shift = ctx.input(|input| input.modifiers.shift);
                        let _ = if response.double_clicked() {
                            writeln!(given, "p click {} 2", index(p))
                        } else if response.triple_clicked() {
                            writeln!(given, "p click {} 3", index(p))
                        } else if response.hovered() && any_pressed {
                            writeln!(given, "p press {} {}", index(p), u8::from(is_shift))
                        } else if ctx.is_being_dragged(id) {
                            writeln!(given, "p drag {} 0", index(p))
                        } else {
                            Ok(())
                        };
                    }
                    let chars = text_len(&shown.galley);
                    let _ = write!(given, "s {} {}", bits(shown.galley.size().x), bits(shown.text_clip_rect.width()));
                    for i in 0..=chars {
                        let _ = write!(given, " {}", bits(shown.galley.pos_from_cursor(CCursor::new(CharIndex(i))).min.x));
                    }
                    given.push('\n');
                    out.push_str(&given);
                    let range = shown.state.cursor.range(&shown.galley);
                    shift = shown.text_clip_rect.left() - shown.galley_pos.x;
                    answer = format!("> {} {}", range.map_or_else(|| "- -".to_owned(), |range| format!("{} {}", range.primary.index.0, range.secondary.index.0)), bits(shift));
                });
                let _ = writeln!(out, "O {}\n{answer} {}", u8::from(ctx.memory(|memory| memory.has_focus(id))), escaped(&text));
                for command in &output.platform_output.commands {
                    if let egui::OutputCommand::CopyText(copied) = command {
                        let _ = writeln!(out, "> copied {}", escaped(copied));
                    }
                }
            }
        }
    }
}

fn text_len(galley: &egui::Galley) -> usize {
    galley.end().index.0
}

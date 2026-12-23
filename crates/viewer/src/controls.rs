
pub mod flight;
pub mod walker;

use eframe::egui;
use std::collections::BTreeSet;
use std::time::Instant;

pub(crate) const LONGEST_STEP: f32 = 0.1;

pub(crate) const DOUBLE_TAP: f32 = 0.3;

pub fn approach(value: f32, target: f32, time: f32, dt: f32) -> f32 {
    if time <= 0.0 {
        return target;
    }
    value + (target - value) * (1.0 - (-dt / time).exp())
}

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub dt: f32,
    pub captured: bool,
    pub held: BTreeSet<egui::Key>,
    pub pressed: Vec<egui::Key>,
    pub double_tapped: Vec<egui::Key>,
    pub modifiers: egui::Modifiers,
    pub look: [f32; 2],
    pub steer: [f32; 3],
    pub keys: crate::keys::Keys,
}

impl Frame {
    pub fn held(&self, key: egui::Key) -> bool {
        self.held.contains(&key)
    }

    pub(crate) fn double_tapped(&self, key: egui::Key) -> bool {
        self.double_tapped.contains(&key)
    }

    pub(crate) fn pressed_any(&self, chords: &[crate::keys::Chord]) -> bool {
        chords.iter().any(|chord| chord.names().iter().any(|key| self.pressed.contains(key)) && self.modifiers.ctrl == chord.ctrl && self.modifiers.alt == chord.alt)
    }

    pub(crate) fn held_action(&self, id: &str) -> bool {
        self.keys.held(id, &self.held, self.modifiers)
    }

    pub(crate) fn pressed_action(&self, id: &str) -> bool {
        self.pressed_any(&self.keys.chords(id))
    }

    pub(crate) fn double_tapped_action(&self, id: &str) -> bool {
        self.keys.chords(id).iter().any(|chord| chord.names().iter().any(|key| self.double_tapped(*key)))
    }

    pub(crate) fn axis_action(&self, negative: &str, positive: &str) -> f32 {
        f32::from(i8::from(self.held_action(positive)) - i8::from(self.held_action(negative)))
    }

    pub(crate) fn moved_or_looked(&self) -> bool {
        self.look != [0.0; 2]
            || self.steer != [0.0; 3]
            || self.modifiers.shift
            || [
                egui::Key::W,
                egui::Key::A,
                egui::Key::S,
                egui::Key::D,
                egui::Key::Space,
                egui::Key::ArrowLeft,
                egui::Key::ArrowRight,
                egui::Key::ArrowUp,
                egui::Key::ArrowDown,
            ]
            .into_iter()
            .any(|key| self.held(key))
    }
}

#[derive(Debug, Default)]
pub struct Input {
    captured: bool,
    focused: bool,
    held: BTreeSet<egui::Key>,
    taps: Vec<(egui::Key, Instant)>,
    last: Option<Instant>,
}

pub struct Window<'a> {
    pub events: &'a [egui::Event],
    pub focused: bool,
    pub modifiers: egui::Modifiers,
    pub now: Instant,
}

impl Input {
    pub fn captured(&self) -> bool {
        self.captured
    }

    pub fn active(&self) -> bool {
        self.captured || !self.held.is_empty()
    }

    pub fn capture(&mut self) {
        self.captured = true;
    }

    pub fn release(&mut self) {
        self.captured = false;
        self.held.clear();
        self.taps.clear();
    }

    pub fn frame(&mut self, window: Window<'_>) -> Frame {
        let dt = self
            .last
            .map_or(0.0, |last| window.now.duration_since(last).as_secs_f32())
            .clamp(0.0, LONGEST_STEP);
        self.last = Some(window.now);
        let mut frame = Frame {
            dt,
            ..Frame::default()
        };
        let mut lost = self.focused && !window.focused;
        self.focused = window.focused;
        for event in window.events {
            match event {
                egui::Event::WindowFocused(false) => lost = true,
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed,
                    repeat,
                    ..
                } => {
                    let key = physical_key.unwrap_or(*key);
                    if *pressed {
                        if key == egui::Key::Escape {
                            self.release();
                            continue;
                        }
                        self.held.insert(key);
                        if !repeat {
                            frame.pressed.push(key);
                            let tapped = self.taps.iter().any(|(tapped, at)| {
                                *tapped == key
                                    && window.now.duration_since(*at).as_secs_f32() <= DOUBLE_TAP
                            });
                            self.taps.retain(|(tapped, _)| *tapped != key);
                            if tapped {
                                frame.double_tapped.push(key);
                            } else {
                                self.taps.push((key, window.now));
                            }
                        }
                    } else {
                        self.held.remove(&key);
                    }
                }
                egui::Event::MouseMoved(delta) if self.captured => {
                    frame.look[0] += delta.x;
                    frame.look[1] += delta.y;
                }
                _ => {}
            }
        }
        if lost || !self.focused {
            self.release();
            frame.pressed.clear();
            frame.double_tapped.clear();
            frame.look = [0.0; 2];
        }
        self.taps
            .retain(|(_, at)| window.now.duration_since(*at).as_secs_f32() <= DOUBLE_TAP);
        frame.captured = self.captured;
        frame.held = self.held.clone();
        if self.focused {
            frame.modifiers = window.modifiers;
        }
        frame
    }
}

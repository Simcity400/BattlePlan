use crate::builder::{BuiltMark, MarkKind};
use crate::record::{Record, flag};
use crate::{Color, Key, KeyMap};
use scene_style::Motion;

use super::{BLANK, MarkState, Scene, put};

const COOLDOWN_SECONDS: f32 = 0.25;

fn fade_alphas(mix: f32) -> (f32, f32) {
    let m = mix.clamp(0.0, 1.0);
    let inv = 1.0 - m;
    (1.0 - inv * inv, 1.0 - m * m)
}

#[derive(Clone, Debug, Default)]
pub(super) struct Numbers {
    enabled: bool,
    pub(super) active: KeyMap<NumberFade>,
    cooldown: KeyMap<f32>,
}

#[derive(Clone, Debug)]
pub(super) struct NumberFade {
    elapsed: f32,
    mix: f32,
    ink: Color,
    incoming: Vec<usize>,
    outgoing: Vec<Record>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ClockStep {
    Advancing,
    Same,
    Reset,
}

impl Numbers {
    pub(super) fn current<'a>(&self, key: Key, mark: &'a MarkState) -> &'a [u32] {
        let outgoing = self.active.get(&key).map_or(0, |fade| fade.outgoing.len());
        &mark.pool[..mark.pool.len() - outgoing]
    }

    pub(super) fn update(&mut self, built: &BuiltMark, mark: &MarkState, pool: &[Record], next: &[Record], step: ClockStep) -> &[Record] {
        let key = built.key;
        if !self.enabled || mark.kind != MarkKind::Number || mark.exiting || mark.pool.is_empty() || next.is_empty() || built.kind != MarkKind::Number {
            self.active.remove(&key);
            self.cooldown.remove(&key);
            return &[];
        }
        let old = self.current(key, mark);
        let prior = |i: usize| pool[old[i] as usize];
        let same = old.len() == next.len() && next.iter().enumerate().all(|(i, r)| prior(i).color2 == r.color2 && prior(i).a[2..] == r.a[2..]);
        match step {
            ClockStep::Reset => {
                self.active.remove(&key);
                self.cooldown.remove(&key);
                return &[];
            }
            ClockStep::Same if !same => {
                self.active.remove(&key);
                self.cooldown.remove(&key);
                return &[];
            }
            ClockStep::Same => {}
            ClockStep::Advancing if !same => {
                let interrupted = self.active.remove(&key).is_some();
                let cooling = self.cooldown.contains_key(&key);
                if interrupted || cooling {
                    self.cooldown.insert(key, COOLDOWN_SECONDS);
                    return &[];
                }
                let mut change = NumberFade { elapsed: 0.0, mix: 0.0, ink: Color(next[0].color), incoming: Vec::new(), outgoing: Vec::new() };
                let stationary = |i: usize| old.len() == next.len() && prior(i).color2 == next[i].color2 && prior(i).a[2..] == next[i].a[2..];
                change.incoming.extend((0..next.len()).filter(|&i| !stationary(i)));
                change.outgoing.extend((0..old.len()).filter(|&i| !stationary(i)).map(prior));
                if old.len() != next.len() {
                    for r in &mut change.outgoing {
                        r.a[2] += r.a[0] - next[0].a[0];
                    }
                }
                self.active.insert(key, change);
            }
            ClockStep::Advancing => {}
        }
        let Some(change) = self.active.get_mut(&key) else { return &[] };
        let first = next[0];
        change.ink = Color(first.color);
        for r in &mut change.outgoing {
            r.slot = first.slot;
            r.clip = first.clip;
            r.flags = first.flags;
            r.a[..2].copy_from_slice(&first.a[..2]);
            if first.flags & flag::TWO_STATE != 0 {
                r.f[..2].copy_from_slice(&first.f[..2]);
                r.f[2..].copy_from_slice(&r.a[2..]);
            }
        }
        &change.outgoing
    }

    pub(super) fn tint(&self, key: Key, slots: &[u32], pool: &mut [Record], dirty: &mut Vec<u32>) {
        let Some(change) = self.active.get(&key) else { return };
        let count = slots.len().saturating_sub(change.outgoing.len());
        let (in_alpha, out_alpha) = fade_alphas(change.mix);
        let base_alpha = f32::from(change.ink.a()) / 255.0;
        let mut paint = |i: u32, opacity: f32| {
            let color = change.ink.with_alpha(opacity * base_alpha).0;
            let r = &mut pool[i as usize];
            if r.color != color {
                r.color = color;
                dirty.push(i);
            }
        };
        for &i in &change.incoming {
            if let Some(&slot) = slots.get(i) {
                paint(slot, in_alpha);
            }
        }
        for &slot in &slots[count..] {
            paint(slot, out_alpha);
        }
    }
}

impl Scene {
    pub fn advance_numbers(&mut self, dt: f32, motion: Option<Motion>) -> bool {
        self.numbers.enabled = motion.is_some();
        self.numbers.cooldown.retain(|_, left| {
            *left -= dt;
            *left > 0.0
        });
        self.numbers.active.retain(|key, change| {
            let Some(mark) = self.marks.get_mut(key) else { return false };
            change.elapsed += dt;
            let fade = motion.filter(|m| !mark.exiting && change.elapsed < m.seconds());
            let mix = fade.map_or(1.0, |m| m.progress(change.elapsed));
            change.mix = mix;
            let (in_alpha, out_alpha) = fade_alphas(mix);
            let count = mark.pool.len() - change.outgoing.len();
            let base_alpha = f32::from(change.ink.a()) / 255.0;
            let mut paint = |i: u32, opacity: f32| {
                let color = change.ink.with_alpha(opacity * base_alpha).0;
                let r = &mut self.pool[i as usize];
                if r.color != color {
                    r.color = color;
                    self.dirty_records.push(i);
                }
            };
            for &i in &change.incoming {
                paint(mark.pool[i], in_alpha);
            }
            if fade.is_some() {
                for &i in &mark.pool[count..] {
                    paint(i, out_alpha);
                }
                return true;
            }
            let before = mark.need();
            self.free.extend(mark.pool.drain(count..));
            self.need -= (before - mark.need()) as usize;
            for j in mark.len()..mark.shown {
                put(&mut self.order, &mut self.dirty_order, mark.at + j, BLANK);
            }
            mark.shown = mark.len();
            false
        });
        !self.numbers.active.is_empty()
    }
}

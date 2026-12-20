use crate::builder::{BuiltMark, MarkKind};
use crate::record::{Record, flag};
use crate::{Color, GlyphId, Key, KeyMap};
use scene_style::Motion;

use super::{BLANK, MarkState, Scene, put};

const COOLDOWN_SECONDS: f32 = 0.25;

fn fade_alphas(mix: f32) -> (f32, f32) {
    let m = mix.clamp(0.0, 1.0);
    (m, 1.0 - m)
}

#[derive(Clone, Debug, Default)]
pub(super) struct Numbers {
    enabled: bool,
    fade: bool,
    active: KeyMap<NumberFade>,
    counters: KeyMap<Counter>,
    cooldown: KeyMap<f32>,
}

#[derive(Clone, Debug)]
struct Counter {
    digits: std::sync::Arc<[GlyphId; 10]>,
    places: Vec<usize>,
    from: u64,
    to: u64,
    elapsed: f32,
}

impl Counter {
    // Keep punctuation, precision, units and layout fixed. Read the starting
    // digits from the screen so an interrupted count never jumps to its old goal.
    fn between(digits: &std::sync::Arc<[GlyphId; 10]>, old: &[u32], pool: &[Record], next: &[Record]) -> Option<Self> {
        if old.len() != next.len() {
            return None;
        }
        let digit = |id| digits.iter().position(|g| g.0 == id).map(|n| n as u64);
        let mut from = 0u64;
        let mut to = 0u64;
        let mut places = Vec::new();
        for (i, (&slot, record)) in old.iter().zip(next).enumerate() {
            let prior = pool[slot as usize].color2;
            match (digit(prior), digit(record.color2)) {
                (Some(a), Some(b)) => {
                    from = from.checked_mul(10)?.checked_add(a)?;
                    to = to.checked_mul(10)?.checked_add(b)?;
                    places.push(i);
                }
                _ if prior == record.color2 => {}
                _ => return None,
            }
        }
        (from.abs_diff(to) > 1).then(|| Self { digits: digits.clone(), places, from, to, elapsed: 0.0 })
    }

    fn draw(&self, progress: f32, slots: &[u32], pool: &mut [Record], dirty: &mut Vec<u32>) {
        let distance = self.to.abs_diff(self.from);
        let step = if progress >= 1.0 { distance } else { ((distance as f64 * f64::from(progress)).round() as u64).min(distance) };
        let mut value = if self.to >= self.from { self.from + step } else { self.from - step };
        for &place in self.places.iter().rev() {
            let slot = slots[place];
            let record = &mut pool[slot as usize];
            let id = self.digits[(value % 10) as usize].0;
            if record.color2 != id {
                record.color2 = id;
                dirty.push(slot);
            }
            value /= 10;
        }
    }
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
    pub(super) fn remove(&mut self, key: &Key) {
        self.active.remove(key);
        self.counters.remove(key);
        self.cooldown.remove(key);
    }

    pub(super) fn settled(&self) -> bool {
        self.active.is_empty() && self.counters.is_empty()
    }

    pub(super) fn current<'a>(&self, key: Key, mark: &'a MarkState) -> &'a [u32] {
        let outgoing = self.active.get(&key).map_or(0, |fade| fade.outgoing.len());
        &mark.pool[..mark.pool.len() - outgoing]
    }

    pub(super) fn update(&mut self, built: &BuiltMark, mark: &MarkState, pool: &[Record], next: &[Record], step: ClockStep) -> &[Record] {
        let key = built.key;
        if !self.enabled || !matches!(mark.kind, MarkKind::Number(_)) || mark.exiting || mark.pool.is_empty() || next.is_empty() || !matches!(built.kind, MarkKind::Number(_)) || step == ClockStep::Reset {
            self.remove(&key);
            return &[];
        }
        let old = self.current(key, mark);
        let prior = |i: usize| pool[old[i] as usize];
        let same = old.len() == next.len() && next.iter().enumerate().all(|(i, r)| prior(i).color2 == r.color2 && prior(i).a[2..] == r.a[2..]);
        if let MarkKind::Number(Some(digits)) = &built.kind
            && mark.kind == built.kind && !same
            && let Some(counter) = Counter::between(digits, old, pool, next)
        {
            self.active.remove(&key);
            self.cooldown.remove(&key);
            if !self.counters.get(&key).is_some_and(|held| held.to == counter.to && held.places == counter.places) {
                self.counters.remove(&key);
                if step == ClockStep::Advancing {
                    self.counters.insert(key, counter);
                }
            }
            return &[];
        }
        self.counters.remove(&key);
        if !self.fade || (step == ClockStep::Same && !same) {
            self.remove(&key);
            return &[];
        }
        if !same {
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
        self.play_numbers(dt, motion, true)
    }

    pub fn play_numbers(&mut self, dt: f32, motion: Option<Motion>, fade: bool) -> bool {
        self.numbers.enabled = motion.is_some();
        self.numbers.fade = fade;
        self.numbers.counters.retain(|key, counter| {
            let Some(mark) = self.marks.get(key) else { return false };
            counter.elapsed += dt;
            let moving = motion.filter(|m| !mark.exiting && counter.elapsed < m.seconds());
            counter.draw(moving.map_or(1.0, |m| m.progress(counter.elapsed)), &mark.pool, &mut self.pool, &mut self.dirty_records);
            moving.is_some()
        });
        let motion = motion.filter(|_| fade);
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
        !self.numbers.settled()
    }
}

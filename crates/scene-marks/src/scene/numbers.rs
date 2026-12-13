use crate::builder::{BuiltMark, MarkKind};
use crate::record::{Record, flag};
use crate::{Color, Key, KeyMap};
use scene_style::Motion;

use super::{BLANK, MarkState, Scene, put};

#[derive(Clone, Debug, Default)]
pub(super) struct Numbers {
    enabled: bool,
    pub(super) active: KeyMap<NumberFade>,
}

#[derive(Clone, Debug)]
pub(super) struct NumberFade {
    elapsed: f32,
    ink: Color,
    incoming: Vec<usize>,
    outgoing: Vec<Record>,
}

impl Numbers {
    pub(super) fn current<'a>(&self, key: Key, mark: &'a MarkState) -> &'a [u32] {
        let outgoing = self.active.get(&key).map_or(0, |fade| fade.outgoing.len());
        &mark.pool[..mark.pool.len() - outgoing]
    }

    pub(super) fn update(&mut self, built: &BuiltMark, mark: &MarkState, pool: &[Record], next: &[Record], advancing: bool) -> &[Record] {
        if !self.enabled || mark.kind != MarkKind::Number {
            return &[];
        }
        let key = built.key;
        if mark.exiting || mark.pool.is_empty() || next.is_empty() || built.kind != MarkKind::Number {
            self.active.remove(&key);
            return &[];
        }
        if !advancing && self.active.is_empty() {
            return &[];
        }
        let old = self.current(key, mark);
        let prior = |i: usize| pool[old[i] as usize];
        let same = old.len() == next.len() && next.iter().enumerate().all(|(i, r)| prior(i).color2 == r.color2);
        if !same {
            let interrupted = self.active.remove(&key).is_some();
            if !advancing || interrupted {
                return &[];
            }
            let mut change = NumberFade { elapsed: 0.0, ink: Color(next[0].color), incoming: Vec::new(), outgoing: Vec::new() };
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
}

impl Scene {
    pub fn advance_numbers(&mut self, dt: f32, motion: Option<Motion>) -> bool {
        self.numbers.enabled = motion.is_some();
        self.numbers.active.retain(|key, change| {
            let Some(mark) = self.marks.get_mut(key) else { return false };
            change.elapsed += dt;
            let fade = motion.filter(|m| !mark.exiting && change.elapsed < m.seconds());
            let half = fade.map(|m| Motion { duration_ms: m.duration_ms / 2, ..m });
            let (gone, mix) = half.map_or((1.0, 1.0), |h| (h.progress(change.elapsed), h.progress(change.elapsed - h.seconds())));
            let count = mark.pool.len() - change.outgoing.len();
            let mut paint = |i: u32, opacity: f32| {
                let color = change.ink.with_alpha(opacity * f32::from(change.ink.a()) / 255.0).0;
                let r = &mut self.pool[i as usize];
                if r.color != color {
                    r.color = color;
                    self.dirty_records.push(i);
                }
            };
            for &i in &change.incoming {
                paint(mark.pool[i], mix);
            }
            if fade.is_some() {
                for &i in &mark.pool[count..] {
                    paint(i, 1.0 - gone);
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

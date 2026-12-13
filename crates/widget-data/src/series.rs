use scene_style::{Palette, Srgb8, Tokens};

use crate::model::Paint;

pub type CountryColours = std::sync::Arc<std::collections::BTreeMap<String, [u8; 3]>>;

pub fn country_paint(colours: Option<&CountryColours>, key: &str) -> Option<Paint> {
    let colours = colours?;
    let holder = key.rsplit_once(['@', '.']).filter(|(holder, _)| holder.contains('#')).map_or(key, |(holder, _)| holder);
    colours.get(holder).copied().map(Paint::rgb)
}

pub fn slot_of(key: u64) -> Paint {
    Paint::Series(u8::try_from(key % scene_style::SERIES_SLOTS as u64).unwrap_or(0))
}

#[derive(Clone, Debug)]
pub struct SeriesColours<'t> {
    tokens: &'t Tokens,
    held: Vec<usize>,
    recorded: Vec<scene_marks::Color>,
    fixed: Vec<Srgb8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dealt<K>(Vec<(K, Option<u8>)>);

impl<K> Default for Dealt<K> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<K: PartialEq> Dealt<K> {
    pub fn get(&self, key: &K) -> Option<Option<u8>> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, got)| *got)
    }

    pub fn extend(&mut self, more: Dealt<K>) {
        self.0.extend(more.0);
    }

    pub fn follow(&mut self, key: K, leader: &K) -> bool {
        let Some(got) = self.get(leader) else { return false };
        self.0.push((key, got));
        true
    }

    pub fn paint(&self, key: &K, paint: Paint) -> Option<Paint> {
        match (paint, self.get(key)) {
            (Paint::Series(_), Some(got)) => got.map(Paint::Series),
            _ => Some(paint),
        }
    }
}

impl<'t> SeriesColours<'t> {
    pub fn new(tokens: &'t Tokens) -> Self {
        Self { tokens, held: Vec::new(), recorded: Vec::new(), fixed: Vec::new() }
    }

    pub fn room(tokens: &Tokens) -> usize {
        SeriesColours::new(tokens).left()
    }

    fn ramp(&self) -> &'t Palette {
        &self.tokens.series
    }

    fn at(&self, slot: u8) -> Option<usize> {
        (!self.ramp().is_empty()).then(|| usize::from(slot) % self.ramp().len())
    }

    fn fits_at(&self, at: usize) -> bool {
        let ramp = self.ramp();
        !self.held.contains(&at) && self.held.iter().all(|&h| ramp.apart(h, at)) && self.fixed.iter().all(|&c| ramp.apart_from(at, c))
    }

    fn settle(&mut self) {
        if self.recorded.is_empty() {
            return;
        }
        self.recorded.sort_unstable_by_key(|c| c.0);
        self.recorded.dedup();
        for c in std::mem::take(&mut self.recorded) {
            let drawn = crate::model::cell::floored(c, self.tokens);
            let drawn = Srgb8::new(drawn.r(), drawn.g(), drawn.b());
            if !self.fixed.contains(&drawn) {
                self.fixed.push(drawn);
            }
        }
    }

    pub fn hold(&mut self, slot: u8) -> Option<u8> {
        self.settle();
        let at = self.at(slot).filter(|&at| self.fits_at(at))?;
        self.held.push(at);
        u8::try_from(at).ok()
    }

    pub fn first(&mut self) -> Option<u8> {
        self.settle();
        let at = (0..self.ramp().len()).find(|&at| self.fits_at(at))?;
        self.held.push(at);
        u8::try_from(at).ok()
    }

    pub fn left(&self) -> usize {
        let mut probe = self.clone();
        std::iter::from_fn(|| probe.first()).count()
    }

    pub fn deal<K: Ord>(&mut self, wanted: impl IntoIterator<Item = (K, Paint)>) -> Dealt<K> {
        let mut series: Vec<(u8, K)> = Vec::new();
        for (k, p) in wanted {
            match p {
                Paint::Series(s) => series.push((s, k)),
                Paint::Recorded(c) => self.recorded.push(c),
                Paint::Role(_) | Paint::UnknownRole(_) => {}
            }
        }
        series.sort_unstable();
        series.dedup();
        let own: Vec<Option<u8>> = series.iter().map(|(s, _)| self.hold(*s)).collect();
        Dealt(series.into_iter().zip(own).map(|((_, k), got)| (k, got.or_else(|| self.first()))).collect())
    }
}

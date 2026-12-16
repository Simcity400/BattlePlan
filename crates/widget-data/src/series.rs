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

pub fn faction_paint(faction: u64) -> Paint {
    static APART: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    let apart = APART.get_or_init(|| {
        let tokens = Tokens::resolve(scene_style::Theme::built_in(scene_style::Mode::Dark), scene_style::Scale::ONE);
        let mut book = SeriesColours::new(&tokens);
        std::iter::from_fn(|| book.first()).collect()
    });
    let at = u64::try_from(apart.len()).ok().filter(|&n| n > 0).and_then(|n| usize::try_from(faction % n).ok());
    let slot = at.and_then(|at| apart.get(at)).copied();
    slot.and_then(|slot| scene_style::Theme::built_in(scene_style::Mode::Dark).series().slot(usize::from(slot))).map_or_else(|| slot_of(faction), |c| Paint::rgb([c.srgb.r, c.srgb.g, c.srgb.b]))
}

pub fn slot_named(name: &str) -> u8 {
    u8::try_from(scene_marks::Key::of(name).0 % scene_style::SERIES_SLOTS as u64).unwrap_or(0)
}

#[derive(Clone, Debug)]
pub struct SeriesColours<'t> {
    tokens: &'t Tokens,
    held: Vec<usize>,
    recorded: Vec<scene_marks::Color>,
    fixed: Vec<(Srgb8, Srgb8)>,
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

    fn partner(&self) -> Option<&'t Palette> {
        Some(&self.tokens.partner.series).filter(|partner| partner.len() == self.ramp().len())
    }

    fn fits_at(&self, at: usize) -> bool {
        let (ramp, partner) = (self.ramp(), self.partner());
        let apart = |h: usize| ramp.apart(h, at) && partner.is_none_or(|p| p.apart(h, at));
        let clear = |&(here, there): &(Srgb8, Srgb8)| ramp.apart_from(at, here) && partner.is_none_or(|p| p.apart_from(at, there));
        !self.held.contains(&at) && self.held.iter().all(|&h| apart(h)) && self.fixed.iter().all(clear)
    }

    fn settle(&mut self) {
        if self.recorded.is_empty() {
            return;
        }
        self.recorded.sort_unstable_by_key(|c| c.0);
        self.recorded.dedup();
        for c in std::mem::take(&mut self.recorded) {
            let drawn = crate::model::cell::floored(c, self.tokens);
            let partner = crate::model::cell::shown_on(c, &self.tokens.partner.marks, &self.tokens.appearance);
            let drawn = (Srgb8::new(drawn.r(), drawn.g(), drawn.b()), Srgb8::new(partner.r(), partner.g(), partner.b()));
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

    pub fn deal_ranked<K>(&mut self, ranked: Vec<(K, u8)>) -> Vec<(K, u8)> {
        self.settle();
        let eligible = ranked.len().min(self.left());
        let mut out = Vec::with_capacity(eligible);
        let mut wanting = Vec::new();
        for (n, (key, slot)) in ranked.into_iter().take(eligible).enumerate() {
            let mut probe = self.clone();
            match probe.hold(slot) {
                Some(at) if probe.left() >= eligible - n - 1 + wanting.len() => {
                    *self = probe;
                    out.push((key, at));
                }
                _ => wanting.push(key),
            }
        }
        out.extend(wanting.into_iter().filter_map(|key| self.first().map(|at| (key, at))));
        out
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

#[cfg(test)]
mod tests {
    use scene_style::{Mode, Scale, Theme, Tokens};

    use super::*;

    #[test]
    fn a_series_takes_one_slot_in_both_schemes() {
        let (dark, light) = (Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE), Tokens::resolve(Theme::built_in(Mode::Light), Scale::ONE));
        let near = |i: usize, j: usize| [&dark, &light].map(|t| t.series.apart(i, j));
        let (a, b) = (0..scene_style::SERIES_SLOTS).flat_map(|i| (0..scene_style::SERIES_SLOTS).map(move |j| (i, j))).find(|&(i, j)| i < j && near(i, j)[0] != near(i, j)[1]).expect("two slots one scheme holds apart and the other does not");
        let recorded = scene_marks::Color::rgba(0xcf, 0x5a, 0x7f, 0xff);
        let wanted = |t| SeriesColours::new(t).deal([("a", Paint::Series(a as u8)), ("b", Paint::Series(b as u8)), ("c", Paint::Series(12)), ("ger", Paint::Recorded(recorded))]);
        assert_eq!(wanted(&dark), wanted(&light), "a deal gives each series the same slot in dark and light, so a series keeps its hue (DC36)");
    }

    #[test]
    fn a_faction_keeps_its_colour_beside_any_other_series() {
        assert_eq!(faction_paint(9_000_000_001), faction_paint(9_000_000_001), "a faction's colour is a function of its identity alone");
        let tokens = Tokens::resolve(Theme::built_in(Mode::Dark), Scale::ONE);
        let room = SeriesColours::room(&tokens) as u64;
        let colours: std::collections::BTreeSet<u32> = (0..room).filter_map(|id| match faction_paint(id) {
            Paint::Recorded(c) => Some(c.0),
            _ => None,
        }).collect();
        assert_eq!(colours.len() as u64, room, "consecutive factions take distinct colours, each held like a recorded one");
        let recorded = scene_marks::Color::rgba(0xcf, 0x5a, 0x7f, 0xff);
        let dealt = SeriesColours::new(&tokens).deal([("axis", faction_paint(4)), ("ger", Paint::Recorded(recorded)), ("line", Paint::Series(0))]);
        assert_eq!(dealt.paint(&"axis", faction_paint(4)), Some(faction_paint(4)), "no country or series drawn beside a faction moves it, so every view draws it alike");
    }
}

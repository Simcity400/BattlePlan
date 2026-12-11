use scene_style::{Palette, Tokens};

#[derive(Clone, Debug)]
pub struct SeriesColours<'t> {
    ramp: &'t Palette,
    held: Vec<usize>,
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
}

impl<'t> SeriesColours<'t> {
    pub fn new(tokens: &'t Tokens) -> Self {
        Self::of(&tokens.series)
    }

    pub fn of(ramp: &'t Palette) -> Self {
        Self { ramp, held: Vec::new() }
    }

    pub fn room(ramp: &Palette) -> usize {
        SeriesColours::of(ramp).left()
    }

    fn at(&self, slot: u8) -> Option<usize> {
        (!self.ramp.is_empty()).then(|| usize::from(slot) % self.ramp.len())
    }

    fn fits_at(&self, at: usize) -> bool {
        !self.held.contains(&at) && self.held.iter().all(|&h| self.ramp.apart(h, at))
    }

    pub fn hold(&mut self, slot: u8) -> Option<u8> {
        let at = self.at(slot).filter(|&at| self.fits_at(at))?;
        self.held.push(at);
        u8::try_from(at).ok()
    }

    pub fn first(&mut self) -> Option<u8> {
        let at = (0..self.ramp.len()).find(|&at| self.fits_at(at))?;
        self.held.push(at);
        u8::try_from(at).ok()
    }

    pub fn left(&self) -> usize {
        let mut probe = self.clone();
        std::iter::from_fn(|| probe.first()).count()
    }

    pub fn deal<K: Ord>(&mut self, wanted: impl IntoIterator<Item = (K, u8)>) -> Dealt<K> {
        let mut series: Vec<(u8, K)> = wanted.into_iter().map(|(k, s)| (s, k)).collect();
        series.sort_unstable();
        series.dedup();
        let own: Vec<Option<u8>> = series.iter().map(|(s, _)| self.hold(*s)).collect();
        Dealt(series.into_iter().zip(own).map(|((_, k), got)| (k, got.or_else(|| self.first()))).collect())
    }
}

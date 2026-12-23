use std::collections::{BTreeMap, HashMap};

pub(crate) const LIFETIME_FIELD_MASK: u32 = 0x00FF_FFFF;

pub type Identity = (u32, u32);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Lifetime {
    pub a: Identity,
    pub b: Identity,
    pub start: i32,
}

impl Lifetime {
    pub fn of(key: u128) -> Self {
        let field = |shift: u32| (key >> shift) as u32 & LIFETIME_FIELD_MASK;
        Self { a: (field(104), field(80)), b: (field(56), field(32)), start: key as u32 as i32 }
    }

    pub fn canonical(first: Identity, second: Identity, start: i32) -> Self {
        let (a, b) = if first < second { (first, second) } else { (second, first) };
        Self { a, b, start }
    }

    pub fn key(&self) -> u128 {
        u128::from(self.a.0 & LIFETIME_FIELD_MASK) << 104
            | u128::from(self.a.1 & LIFETIME_FIELD_MASK) << 80
            | u128::from(self.b.0 & LIFETIME_FIELD_MASK) << 56
            | u128::from(self.b.1 & LIFETIME_FIELD_MASK) << 32
            | u128::from(self.start as u32)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Attribution<W> {
    One(W),
    Ambiguous,
    None,
}

impl<W: Eq> Attribution<W> {
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grouping<W = String> {
    pub first: i32,
    pub last: i32,
    pub war: Option<W>,
    pub ambiguous: bool,
}

impl<W> Grouping<W> {
    pub fn attribution(&self) -> Attribution<&W> {
        match (&self.war, self.ambiguous) {
            (Some(war), _) => Attribution::One(war),
            (None, true) => Attribution::Ambiguous,
            (None, false) => Attribution::None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Counter {
    pub a: Identity,
    pub b: Identity,
    pub taken: Option<(i64, i64)>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PairSum {
    pub dealt: Option<i128>,
    pub incomplete: bool,
}

pub type Pairs = BTreeMap<(Identity, Identity), PairSum>;

pub fn fold_pairs(counters: &[Counter], known: impl Fn(Identity) -> bool, partial: impl Fn(Identity) -> bool) -> Pairs {
    let mut out: Pairs = BTreeMap::new();
    for counter in counters {
        if !known(counter.a) || !known(counter.b) || counter.a == counter.b {
            continue;
        }
        let incomplete = partial(counter.a) || partial(counter.b);
        let sides = [((counter.b, counter.a), counter.taken.map(|taken| taken.0)), ((counter.a, counter.b), counter.taken.map(|taken| taken.1))];
        for (key, dealt) in sides {
            let held = out.entry(key).or_insert(PairSum { dealt: Some(0), incomplete: false });
            held.dealt = held.dealt.zip(dealt).and_then(|(sum, more)| sum.checked_add(i128::from(more)));
            held.incomplete |= incomplete;
        }
    }
    out
}

pub struct LabelEntry<'a> {
    pub label: &'a str,
    pub departed_date: Option<&'a str>,
    pub fallback_suffix: &'a str,
}

pub fn disambiguate_labels(items: &[LabelEntry<'_>]) -> Vec<String> {
    let mut counts: HashMap<&str, usize> = HashMap::with_capacity(items.len());
    for item in items {
        *counts.entry(item.label).or_default() += 1;
    }
    let dated: Vec<String> = items
        .iter()
        .map(|item| match item.departed_date {
            Some(date) if counts.get(item.label).copied().unwrap_or(0) > 1 => format!("{} (to {date})", item.label),
            _ => item.label.to_owned(),
        })
        .collect();
    let mut dated_counts: HashMap<&str, usize> = HashMap::with_capacity(dated.len());
    for label in &dated {
        *dated_counts.entry(label.as_str()).or_default() += 1;
    }
    dated
        .iter()
        .enumerate()
        .map(|(at, label)| {
            if dated_counts.get(label.as_str()).copied().unwrap_or(0) > 1 {
                format!("{label} ({})", items[at].fallback_suffix)
            } else {
                label.clone()
            }
        })
        .collect()
}

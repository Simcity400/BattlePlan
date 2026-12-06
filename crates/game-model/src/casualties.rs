use std::collections::{BTreeMap, HashMap, HashSet};

pub const SEVERAL_WARS: &str = "The native view places this relation in multiple war episodes.";
pub const NO_WAR: &str = "The recording holds war groupings only for the recording country's wars, at the hours it read them.";
pub const LIFETIME_FIELD_MASK: u32 = 0x00FF_FFFF;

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
    pub fn from_wars(wars: impl IntoIterator<Item = W>) -> Self {
        let mut first: Option<W> = None;
        for war in wars {
            match &first {
                None => first = Some(war),
                Some(held) if *held == war => {}
                Some(_) => return Self::Ambiguous,
            }
        }
        first.map_or(Self::None, Self::One)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RelationMembership {
    pub key: u128,
    pub first_hour: i32,
    pub last_hour: i32,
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

pub fn lifetime_groupings<W: Clone + Ord>(
    memberships: impl IntoIterator<Item = (W, RelationMembership)>,
    keys: &HashSet<u128>,
) -> HashMap<u128, Vec<Grouping<W>>> {
    let mut changes: HashMap<u128, BTreeMap<i64, Vec<(W, i32)>>> = HashMap::new();
    for (war, membership) in memberships {
        if keys.contains(&membership.key) {
            let at = changes.entry(membership.key).or_default();
            at.entry(i64::from(membership.first_hour)).or_default().push((war.clone(), 1));
            at.entry(i64::from(membership.last_hour) + 1).or_default().push((war, -1));
        }
    }
    changes
        .into_iter()
        .map(|(key, at)| {
            let mut active: BTreeMap<W, i32> = BTreeMap::new();
            let mut groupings: Vec<Grouping<W>> = Vec::new();
            let mut at = at.into_iter().peekable();
            while let Some((first, events)) = at.next() {
                for (war, delta) in events {
                    let count = active.entry(war.clone()).or_default();
                    *count += delta;
                    if *count == 0 {
                        active.remove(&war);
                    }
                }
                let Some(&(next, _)) = at.peek() else { continue };
                let (war, ambiguous) = match Attribution::from_wars(active.keys().cloned()) {
                    Attribution::One(war) => (Some(war), false),
                    Attribution::Ambiguous => (None, true),
                    Attribution::None => (None, false),
                };
                let (first, last) = (first as i32, (next - 1) as i32);
                match groupings.last_mut() {
                    Some(prev) if prev.last.checked_add(1) == Some(first) && prev.war == war && prev.ambiguous == ambiguous => {
                        prev.last = last;
                    }
                    _ => groupings.push(Grouping { first, last, war, ambiguous }),
                }
            }
            (key, groupings)
        })
        .collect()
}

pub fn grouping_at<W>(groupings: &[Grouping<W>], hour: i32) -> Option<&Grouping<W>> {
    let at = groupings.partition_point(|run| run.last < hour);
    groupings.get(at).filter(|run| run.first <= hour)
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

pub fn taken_total(taken: Option<i64>, unknown: Option<i64>, include_unknown: bool) -> Option<i128> {
    if !include_unknown {
        return taken.map(i128::from);
    }
    taken.zip(unknown).and_then(|(t, u)| i128::from(t).checked_add(i128::from(u)))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lifetime_key_round_trips_identities_and_negative_start_hours() {
        let life = Lifetime::canonical((0x00ab_cdef, 7), (3, 0x0012_3456), -12);
        assert_eq!(life.a, (3, 0x0012_3456));
        assert_eq!(life.b, (0x00ab_cdef, 7));
        assert_eq!(Lifetime::of(life.key()), life);
    }

    #[test]
    fn lifetime_groupings_track_single_war_ambiguity_and_gaps_between_memberships() {
        let key = Lifetime::canonical((1, 10), (2, 20), 5).key();
        let ignored = Lifetime::canonical((3, 30), (4, 40), 5).key();
        let keys = HashSet::from([key]);
        let memberships = [
            ("w1", RelationMembership { key, first_hour: 10, last_hour: 25 }),
            ("w1", RelationMembership { key, first_hour: 15, last_hour: 20 }),
            ("w2", RelationMembership { key, first_hour: 20, last_hour: 30 }),
            ("w2", RelationMembership { key, first_hour: 40, last_hour: 45 }),
            ("w3", RelationMembership { key: ignored, first_hour: 10, last_hour: 50 }),
        ];
        let grouped = lifetime_groupings(memberships, &keys);
        assert_eq!(grouped.len(), 1);
        let spans = &grouped[&key];
        assert_eq!(
            spans,
            &[
                Grouping { first: 10, last: 19, war: Some("w1"), ambiguous: false },
                Grouping { first: 20, last: 25, war: None, ambiguous: true },
                Grouping { first: 26, last: 30, war: Some("w2"), ambiguous: false },
                Grouping { first: 31, last: 39, war: None, ambiguous: false },
                Grouping { first: 40, last: 45, war: Some("w2"), ambiguous: false },
            ]
        );
        assert_eq!(grouping_at(spans, 9), None);
        assert_eq!(grouping_at(spans, 15).map(Grouping::attribution), Some(Attribution::One(&"w1")));
        assert_eq!(grouping_at(spans, 22).map(Grouping::attribution), Some(Attribution::Ambiguous));
        assert_eq!(grouping_at(spans, 35).map(Grouping::attribution), Some(Attribution::None));
        assert_eq!(grouping_at(spans, 42).map(Grouping::attribution), Some(Attribution::One(&"w2")));
        assert_eq!(grouping_at(spans, 46), None);
    }

    #[test]
    fn fold_pairs_sums_lifetimes_per_direction_and_propagates_unrecorded_and_partial() {
        let a = (1, 10);
        let b = (2, 20);
        let c = (3, 30);
        let counters = [
            Counter { a, b, taken: Some((100, 900)) },
            Counter { a, b, taken: Some((5, 20)) },
            Counter { a, b: c, taken: None },
            Counter { a, b: a, taken: Some((9, 9)) },
        ];
        let pairs = fold_pairs(&counters, |_| true, |id| id == b);
        assert_eq!(pairs[&(b, a)], PairSum { dealt: Some(105), incomplete: true });
        assert_eq!(pairs[&(a, b)], PairSum { dealt: Some(920), incomplete: true });
        assert_eq!(pairs[&(a, c)], PairSum { dealt: None, incomplete: false });
        assert_eq!(pairs[&(c, a)], PairSum { dealt: None, incomplete: false });
        assert!(!pairs.contains_key(&(a, a)));
    }

    #[test]
    fn taken_total_adds_unknown_only_when_requested_and_refuses_when_unknown_missing() {
        assert_eq!(taken_total(Some(500), None, false), Some(500));
        assert_eq!(taken_total(Some(500), Some(40), true), Some(540));
        assert_eq!(taken_total(Some(500), None, true), None);
        assert_eq!(taken_total(None, Some(40), true), None);
    }

    #[test]
    fn disambiguate_labels_dates_departed_duplicates_and_falls_back_on_same_date() {
        let entries = [
            LabelEntry { label: "Valtria", departed_date: None, fallback_suffix: "#3" },
            LabelEntry { label: "Valtria", departed_date: Some("1936-01-03"), fallback_suffix: "#3.0" },
            LabelEntry { label: "Valtria", departed_date: Some("1936-01-03"), fallback_suffix: "#3.1" },
            LabelEntry { label: "Bexmark", departed_date: Some("1936-01-02"), fallback_suffix: "#4" },
        ];
        assert_eq!(
            disambiguate_labels(&entries),
            ["Valtria", "Valtria (to 1936-01-03) (#3.0)", "Valtria (to 1936-01-03) (#3.1)", "Bexmark"]
        );
    }
}

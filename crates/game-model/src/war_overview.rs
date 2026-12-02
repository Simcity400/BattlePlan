use crate::war_participation::{DeliveryHistory, Scores};
use std::{
    cmp::Ordering,
    collections::{HashMap, HashSet},
    hash::Hash,
};

pub type Pair = (u32, u32);

pub fn pair(a: u32, b: u32) -> Pair {
    if a < b { (a, b) } else { (b, a) }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Relation {
    pub first_country: u32,
    pub second_country: u32,
    pub start_hour: i32,
    pub first_was_instigator: u8,
}

impl Relation {
    pub fn instigator(&self) -> u32 {
        if self.first_was_instigator != 0 { self.first_country } else { self.second_country }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Score {
    pub major: u8,
    pub divisions: i32,
    pub factories: i32,
    pub view_subject: u8,
    pub score_available: u8,
}

pub struct ScoreOrder {
    pub first: u32,
    pub second: u32,
    pub order: Ordering,
}

#[derive(Clone, Debug, Default)]
pub struct World {
    pub owned: HashMap<u32, Vec<u32>>,
    pub relations: HashMap<Pair, Relation>,
    pub adjacent: HashMap<u32, Vec<u32>>,
    pub factions: HashMap<u32, u64>,
    pub scores: HashMap<u32, Score>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub first: Vec<u32>,
    pub second: Vec<u32>,
}

pub struct Grouping {
    pub view: u32,
    pub countries: HashSet<u32>,
    pub blobs: Vec<(Blob, Vec<Pair>)>,
}

impl World {
    pub fn active(&self, a: u32, b: u32) -> bool {
        self.relations.contains_key(&pair(a, b))
    }

    pub fn same_faction(&self, a: u32, b: u32) -> bool {
        self.factions.get(&a).is_some_and(|f| *f != 0 && self.factions.get(&b) == Some(f))
    }

    fn candidate(&self, a: u32, b: u32) -> Vec<u32> {
        let mut side = vec![a];
        for &x in self.owned.get(&b).into_iter().flatten() {
            if x != a && !self.active(a, x) {
                side.push(x);
            }
        }
        let mut positions: HashMap<u32, Vec<usize>> = HashMap::new();
        for (i, &x) in side.iter().enumerate().skip(1) {
            positions.entry(x).or_default().push(i);
        }
        let mut remove = HashSet::new();
        for (&x, indices) in &positions {
            for &y in self.adjacent.get(&x).into_iter().flatten() {
                if x >= y {
                    continue;
                }
                let Some(other) = positions.get(&y) else {
                    continue;
                };
                let fx = self.same_faction(a, x);
                let fy = self.same_faction(a, y);
                if !fx || fy {
                    remove.extend(indices.iter().copied());
                }
                if !fy || fx {
                    remove.extend(other.iter().copied());
                }
            }
        }
        swap_remove(&mut side, remove);
        side
    }

    pub fn blobs(&self, view: u32) -> Vec<Blob> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut seed_signatures = HashMap::new();
        let mut seed_counts = HashMap::<u32, usize>::new();
        for &enemy in self.owned.get(&view).into_iter().flatten() {
            *seed_counts.entry(enemy).or_default() += 1;
        }
        let mut by_lengths = HashMap::<(usize, usize), HashSet<(Vec<u32>, Vec<u32>)>>::new();
        let mut repeats = HashMap::<(usize, usize), HashSet<(Vec<u32>, Vec<u32>)>>::new();
        let mut covered = HashSet::new();
        for &enemy in self.owned.get(&view).into_iter().flatten() {
            if covered.contains(&enemy) || !self.active(view, enemy) {
                continue;
            }
            let mut neighbors = self.adjacent.get(&enemy).cloned().unwrap_or_default();
            neighbors.sort_unstable();
            let signature = (
                self.owned.get(&enemy).cloned().unwrap_or_default(),
                neighbors,
                self.factions.get(&enemy).copied().filter(|f| *f != 0),
            );
            if seed_counts[&enemy] == 1 && seed_signatures.get(&signature) == Some(&true) {
                continue;
            }
            let first = self.candidate(view, enemy);
            seed_signatures.insert(signature, first.iter().skip(1).all(|&x| self.active(enemy, x)));
            let mut second = self.candidate(enemy, view);
            let counts: HashMap<u32, usize> = first.iter().skip(1).fold(HashMap::new(), |mut m, &x| {
                *m.entry(x).or_default() += 1;
                m
            });
            let mut remove = HashSet::new();
            for (index, &y) in second.iter().enumerate().skip(1) {
                let active = self.adjacent.get(&y).into_iter().flatten().map(|x| counts.get(x).copied().unwrap_or(0)).sum::<usize>();
                if active != first.len() - 1 {
                    remove.insert(index);
                }
            }
            swap_remove(&mut second, remove);
            let key = (membership(&first), membership(&second), first.len(), second.len());
            let unique = key.0.len() == first.len() && key.1.len() == second.len();
            let index = if unique { &repeats } else { &by_lengths };
            let duplicate = seen.contains(&key)
                || index.get(&(first.len(), second.len())).into_iter().flatten().any(|(a, b)| subset(a, &key.0) && subset(b, &key.1));
            if !duplicate {
                let blob = Blob { first, second };
                if self.closed_bipartite(&blob) {
                    covered.extend(blob.second.iter().copied());
                }
                by_lengths.entry((blob.first.len(), blob.second.len())).or_default().insert((key.0.clone(), key.1.clone()));
                if !unique {
                    repeats.entry((blob.first.len(), blob.second.len())).or_default().insert((key.0.clone(), key.1.clone()));
                }
                seen.insert(key);
                out.push(blob);
            }
        }
        out
    }

    pub fn grouping(&self, view: u32) -> Grouping {
        let enemies = self.owned.get(&view).into_iter().flatten();
        let mut countries = HashSet::from([view]);
        countries.extend(enemies.clone().copied());
        for &enemy in enemies.filter(|&&enemy| self.active(view, enemy)) {
            countries.extend(self.owned.get(&enemy).into_iter().flatten().copied());
        }
        let blobs = self
            .blobs(view)
            .into_iter()
            .map(|blob| {
                let pairs = self.inside(&blob);
                (blob, pairs)
            })
            .collect();
        Grouping { view, countries, blobs }
    }

    fn closed_bipartite(&self, blob: &Blob) -> bool {
        let first: HashSet<_> = blob.first.iter().copied().collect();
        let second: HashSet<_> = blob.second.iter().copied().collect();
        if first.len() != blob.first.len() || second.len() != blob.second.len() {
            return false;
        }
        for (side, opposite) in [(&first, &second), (&second, &first)] {
            for country in side {
                let Some(owned) = self.owned.get(country) else {
                    return false;
                };
                let Some(adjacent) = self.adjacent.get(country) else {
                    return false;
                };
                if owned.len() != opposite.len()
                    || adjacent.len() != opposite.len()
                    || owned.iter().copied().collect::<HashSet<_>>() != *opposite
                    || adjacent.iter().any(|x| !opposite.contains(x))
                {
                    return false;
                }
            }
        }
        true
    }

    pub fn inside(&self, blob: &Blob) -> Vec<Pair> {
        let second: HashSet<_> = blob.second.iter().copied().collect();
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for &a in &blob.first {
            for &b in self.adjacent.get(&a).into_iter().flatten() {
                let p = pair(a, b);
                if second.contains(&b) && seen.insert(p) {
                    out.push(p);
                }
            }
        }
        out
    }

    pub fn score(&self, country: u32) -> Result<(u8, i32), String> {
        let s = self.scores.get(&country).ok_or_else(|| format!("Not recorded: war overview score for country slot {country}"))?;
        if s.score_available != 1 {
            return Err(format!("Not recorded: war overview score outside captured viewpoint reach for country slot {country}"));
        }
        Ok((s.major, s.divisions.wrapping_add(s.factories)))
    }

    pub fn representative(&self, blob: &Blob, pairs: &[Pair], orders: &mut Vec<ScoreOrder>) -> Result<Pair, String> {
        self.oldest(blob, pairs).and_then(|oldest| self.ranked(blob, oldest, orders))
    }

    fn oldest(&self, blob: &Blob, pairs: &[Pair]) -> Result<Pair, String> {
        let first_rank: HashMap<_, _> = blob.first.iter().enumerate().rev().map(|(i, &x)| (x, i)).collect();
        let second_rank: HashMap<_, _> = blob.second.iter().enumerate().rev().map(|(i, &x)| (x, i)).collect();
        pairs
            .iter()
            .copied()
            .min_by_key(|p| {
                let r = &self.relations[p];
                let (a, b) = if first_rank.contains_key(&p.0) { (p.0, p.1) } else { (p.1, p.0) };
                (r.start_hour, first_rank[&a], second_rank[&b])
            })
            .ok_or_else(|| "Not recorded: blob has no active representative".to_owned())
    }

    fn ranked(&self, blob: &Blob, oldest: Pair, orders: &mut Vec<ScoreOrder>) -> Result<Pair, String> {
        let original = &self.relations[&oldest];
        let major_first = self.score(original.first_country)?.0 != 0;
        let major_second = self.score(original.second_country)?.0 != 0;
        if major_first && major_second {
            return Ok(oldest);
        }
        let (mut first, mut second) = if blob.first.contains(&original.first_country) {
            (blob.first.clone(), blob.second.clone())
        } else {
            (blob.second.clone(), blob.first.clone())
        };
        let scores: HashMap<_, _> = first.iter().chain(&second).map(|&x| Ok((x, self.score(x)?))).collect::<Result<_, String>>()?;
        if scores.values().any(|s| s.0 > 1) {
            return Err("Not recorded: unsupported nonboolean native major byte".into());
        }
        let compare = |a: &u32, b: &u32| scores[b].0.cmp(&scores[a].0).then(scores[b].1.cmp(&scores[a].1));
        first.sort_by(compare);
        second.sort_by(compare);
        for side in [&first, &second] {
            for pair in side.windows(2) {
                let (a, b) = (pair[0], pair[1]);
                if scores[&a].0 == scores[&b].0 {
                    orders.push(ScoreOrder { first: a, second: b, order: scores[&a].1.cmp(&scores[&b].1) });
                }
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < first.len() && j < second.len() {
            let a = if major_first { original.first_country } else { first[i] };
            let b = if major_second { original.second_country } else { second[j] };
            if self.active(a, b) {
                return Ok(pair(a, b));
            }
            let (first, second) = (first[i], second[j]);
            let order = scores[&first].1.cmp(&scores[&second].1);
            orders.push(ScoreOrder { first, second, order });
            if order.is_gt() {
                i += 1;
            } else {
                j += 1;
            }
        }
        if i == first.len() {
            let a = if major_first { original.first_country } else { first[first.len() - 1] };
            while j < second.len() {
                let b = if major_second { original.second_country } else { second[j] };
                if self.active(a, b) {
                    return Ok(pair(a, b));
                }
                j += 1;
            }
        } else {
            let b = if major_second { original.second_country } else { second[second.len() - 1] };
            while i < first.len() {
                let a = if major_first { original.first_country } else { first[i] };
                if self.active(a, b) {
                    return Ok(pair(a, b));
                }
                i += 1;
            }
        }
        Ok(oldest)
    }

    pub fn allied(&self, view: u32, recorded_view: Option<u32>, target: u32) -> Result<bool, &'static str> {
        if view == target {
            return Ok(true);
        }
        if self.active(view, target) {
            return Ok(false);
        }
        if self.same_faction(view, target) {
            return Ok(true);
        }
        if recorded_view != Some(view) {
            return Err("Not recorded: cached subject naming predicate for the selected viewpoint (only the recording client's is captured)");
        }
        self.scores
            .get(&target)
            .filter(|s| s.score_available == 1)
            .map(|s| s.view_subject != 0)
            .ok_or("Not recorded: cached subject naming predicate")
    }
}

fn membership(side: &[u32]) -> Vec<u32> {
    let mut members = side.to_vec();
    members.sort_unstable();
    members.dedup();
    members
}

fn swap_remove(side: &mut Vec<u32>, indices: HashSet<usize>) {
    let mut indices: Vec<_> = indices.into_iter().collect();
    indices.sort_unstable();
    for index in indices.into_iter().rev() {
        side.swap_remove(index);
    }
}

fn subset(old: &[u32], new: &[u32]) -> bool {
    let mut at = 0;
    for member in old {
        while at < new.len() && new[at] < *member {
            at += 1;
        }
        if new.get(at) != Some(member) {
            return false;
        }
    }
    true
}

pub trait OpenWar {
    type Key: Eq + Hash;
    fn id(&self) -> usize;
    fn relations(&self) -> impl Iterator<Item = &Self::Key>;
}

pub trait SeenGroup {
    type Key: Eq + Hash;
    fn relations(&self) -> impl Iterator<Item = &Self::Key>;
    fn representative(&self) -> Option<&Self::Key>;
}

pub fn assignment<W: OpenWar, G: SeenGroup<Key = W::Key>>(wars: usize, open: &[W], current: &[G]) -> Vec<usize> {
    let mut inverted: HashMap<&W::Key, Vec<usize>> = HashMap::new();
    for war in open {
        for relation in war.relations() {
            inverted.entry(relation).or_default().push(war.id());
        }
    }
    let mut used = HashSet::new();
    let mut continued: Vec<Option<usize>> = current
        .iter()
        .map(|observation| {
            let mut counts = HashMap::<usize, usize>::new();
            for relation in observation.relations() {
                for &id in inverted.get(relation).into_iter().flatten() {
                    if !used.contains(&id) {
                        *counts.entry(id).or_default() += 1;
                    }
                }
            }
            let id = counts.into_iter().max_by(|(a, ac), (b, bc)| ac.cmp(bc).then(b.cmp(a))).map(|(id, _)| id)?;
            used.insert(id);
            Some(id)
        })
        .collect();
    let mut held: HashMap<usize, HashSet<&W::Key>> = HashMap::new();
    for (observation, id) in current.iter().zip(&continued) {
        if let Some(id) = id {
            held.entry(*id).or_default().extend(observation.relations());
        }
    }
    let mut new = wars;
    for (index, observation) in current.iter().enumerate() {
        if continued[index].is_some() {
            continue;
        }
        let joined = observation.representative().and_then(|named| {
            held.iter()
                .filter(|(_, relations)| relations.contains(named))
                .map(|(&id, relations)| (id, observation.relations().filter(|r| relations.contains(r)).count()))
                .max_by(|(a, ac), (b, bc)| ac.cmp(bc).then(b.cmp(a)))
                .map(|(id, _)| id)
        });
        let id = joined.unwrap_or_else(|| {
            new += 1;
            new - 1
        });
        continued[index] = Some(id);
        held.entry(id).or_default().extend(observation.relations());
    }
    continued.into_iter().map(|id| id.expect("every group continues or starts a war")).collect()
}

pub fn merge_sides<T: Clone + Eq + Hash>(groups: &[(&[T], &[T])]) -> (Vec<T>, Vec<T>) {
    let Some(((first, second), rest)) = groups.split_first() else { return (Vec::new(), Vec::new()) };
    let (mut first, mut second) = (first.to_vec(), second.to_vec());
    let (mut seen_first, mut seen_second): (HashSet<T>, HashSet<T>) = (first.iter().cloned().collect(), second.iter().cloned().collect());
    for (a, b) in rest {
        first.extend(a.iter().filter(|&x| seen_first.insert(x.clone())).cloned());
        second.extend(b.iter().filter(|&x| seen_second.insert(x.clone())).cloned());
    }
    (first, second)
}

pub fn contribution_group<'a, T: Eq + Hash + 'a>(merged: (&[T], &[T]), native: impl IntoIterator<Item = (&'a [T], &'a [T])>) -> Option<usize> {
    let viewpoint: HashSet<&T> = merged.0.iter().collect();
    let opposing: HashSet<&T> = merged.1.iter().collect();
    let mut selected: Option<(usize, usize)> = None;
    for (index, (first, second)) in native.into_iter().enumerate() {
        if first == merged.0 && second == merged.1 {
            return None;
        }
        let size = first.len() + second.len();
        if selected.is_none_or(|(_, best)| size > best) && first.iter().all(|x| viewpoint.contains(x)) && second.iter().all(|x| opposing.contains(x)) {
            selected = Some((index, size));
        }
    }
    selected.map(|(index, _)| index)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub active: bool,
    pub participants: usize,
    pub last: i32,
    pub id: u64,
}

pub fn main_war(candidates: impl IntoIterator<Item = Candidate>) -> Option<Candidate> {
    let mut best: Option<Candidate> = None;
    for war in candidates {
        let better = best.is_none_or(|best| {
            if war.active != best.active {
                war.active
            } else if war.participants != best.participants {
                war.participants > best.participants
            } else if war.last != best.last {
                war.last > best.last
            } else {
                war.id < best.id
            }
        });
        if better {
            best = Some(war);
        }
    }
    best
}

pub fn naming_sides(relation: &Relation) -> (u32, u32, u32) {
    if relation.first_was_instigator != 0 {
        (relation.first_country, relation.second_country, 0)
    } else {
        (relation.second_country, relation.first_country, 1)
    }
}

pub fn goal_count(first_goal_count: u32, second_goal_count: u32, side: u32) -> u32 {
    if side == 0 { first_goal_count } else { second_goal_count }
}

pub fn goal_key(owner: u32, ordinal: u32, side: u32) -> u128 {
    u128::from(owner) << 96 | u128::from(ordinal) << 64 | u128::from(side) << 32
}

pub struct NameKeys {
    pub prefix: String,
    pub pair: String,
    pub extra: String,
}

impl NameKeys {
    pub fn new(prefix: &str, override_key: Option<&str>, instigator_tag: &str, defender_tag: &str) -> Self {
        let prefix = override_key.filter(|key| !key.is_empty()).unwrap_or(prefix);
        let pair = format!("{prefix}_{instigator_tag}_{defender_tag}");
        let extra = format!("{pair}_{defender_tag}");
        Self { prefix: prefix.to_owned(), pair, extra }
    }

    pub fn chosen(&self, extra: bool, pair_exists: bool) -> &str {
        if extra {
            &self.extra
        } else if pair_exists {
            &self.pair
        } else {
            &self.prefix
        }
    }
}

pub fn extra_name(extra_exists: bool, allied: impl Fn(u32) -> Result<bool, &'static str>, instigator: u32, defender: u32) -> Result<bool, &'static str> {
    if !extra_exists {
        return Ok(false);
    }
    match allied(instigator) {
        Ok(false) => allied(defender),
        either => either,
    }
}

pub const NAME_ARGUMENTS: [&str; 5] = ["FIRST", "SECOND", "FIRST_COUNTRY", "SECOND_COUNTRY", "ORDER"];
pub const NAME_STATE: &str = "STATE";
pub const NAME_COUNTRY: [&str; 2] = ["COUNTRY", "COUNTRY_ADJ"];
pub const ADJECTIVE: &str = "_ADJ";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WarGoal {
    pub resolved: u8,
    pub type_token: u32,
    pub state_count: u32,
    pub first_state: u32,
    pub country_count: u32,
    pub first_country: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum GoalCountry {
    Reserved,
    Raw(u32),
}

impl WarGoal {
    pub fn names(&self) -> bool {
        self.resolved != 0
    }

    pub fn state(&self) -> Option<u32> {
        (self.state_count != 0).then_some(self.first_state)
    }

    pub fn country(&self) -> Option<GoalCountry> {
        if self.resolved == 0 || self.country_count == 0 {
            return None;
        }
        Some(if self.first_country == 0 { GoalCountry::Reserved } else { GoalCountry::Raw(self.first_country) })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameArguments<S> {
    pub first: S,
    pub second: S,
    pub first_country: S,
    pub second_country: S,
    pub state: Option<S>,
    pub country: Option<(S, S)>,
}

impl<S: AsRef<str>> NameArguments<S> {
    pub fn pairs(&self) -> Vec<(&'static str, &str)> {
        let [first, second, first_country, second_country, order] = NAME_ARGUMENTS;
        let mut held = vec![
            (first, self.first.as_ref()),
            (second, self.second.as_ref()),
            (first_country, self.first_country.as_ref()),
            (second_country, self.second_country.as_ref()),
            (order, ""),
        ];
        if let Some(state) = &self.state {
            held.push((NAME_STATE, state.as_ref()));
        }
        if let Some((name, adjective)) = &self.country {
            let [country, country_adjective] = NAME_COUNTRY;
            held.push((country, name.as_ref()));
            held.push((country_adjective, adjective.as_ref()));
        }
        held
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Capitulated<T> {
    New(T, i32),
    Again,
    Unobserved,
    Unknown,
}

#[derive(Clone, Debug)]
pub struct Capitulations<T> {
    since: HashMap<u32, (T, i32)>,
    seen: HashSet<(T, i32)>,
}

impl<T> Default for Capitulations<T> {
    fn default() -> Self {
        Self { since: HashMap::new(), seen: HashSet::new() }
    }
}

impl<T: Clone + Eq + Hash> Capitulations<T> {
    pub fn forget_identities(&mut self) {
        self.since.clear();
    }

    pub fn identities(&mut self, held: impl IntoIterator<Item = (u32, T)>, hour: i32, restart: bool) {
        let held: HashMap<u32, T> = held.into_iter().collect();
        self.since.retain(|raw, _| held.contains_key(raw));
        for (raw, identity) in held {
            let entry = self.since.entry(raw).or_insert_with(|| (identity.clone(), hour));
            if entry.0 != identity || restart {
                *entry = (identity, hour);
            }
        }
    }

    pub fn see(&mut self, raw: u32, capitulated: i32, hour: i32) -> Capitulated<T> {
        let Some((identity, since)) = self.since.get(&raw) else { return Capitulated::Unknown };
        if capitulated < *since || capitulated > hour {
            return Capitulated::Unobserved;
        }
        if !self.seen.insert((identity.clone(), capitulated)) {
            return Capitulated::Again;
        }
        Capitulated::New(identity.clone(), capitulated)
    }
}

pub fn capitulated_during(first: i32, last: i32, capitulated: i32) -> bool {
    first <= capitulated && capitulated <= last
}

pub fn side_lead<T: Copy + Eq>(members: &[(T, i32)], viewpoint: Option<T>, representative: &[T]) -> Option<T> {
    if let Some(viewpoint) = viewpoint.filter(|viewpoint| members.iter().any(|(who, _)| who == viewpoint)) {
        return Some(viewpoint);
    }
    let earliest = members.iter().map(|&(_, first)| first).min()?;
    let mut first = members.iter().filter(|&&(_, joined)| joined == earliest).map(|&(who, _)| who);
    let fallback = first.clone().next();
    first.find(|who| representative.contains(who)).or(fallback)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending<T> {
    Ongoing,
    LastRecorded,
    Capitulated { side: usize, lead: T, hour: i32 },
    Ended,
}

pub fn ending<T: Copy + Eq>(ongoing: bool, end_unseen: bool, sides: [(Option<T>, bool); 2], capitulations: &[(T, i32)]) -> Ending<T> {
    if ongoing {
        return Ending::Ongoing;
    }
    if end_unseen {
        return Ending::LastRecorded;
    }
    let Some(&(_, hour)) = capitulations.iter().max_by_key(|&&(_, hour)| hour) else { return Ending::Ended };
    for side in [1, 0] {
        if let (Some(lead), true) = sides[side]
            && capitulations.iter().any(|&(who, _)| who == lead)
        {
            return Ending::Capitulated { side, lead, hour };
        }
    }
    Ending::Ended
}

pub const LEND_LEASE_SECTION: &str = "NMilitary";
pub const LEND_LEASE_FACTORS: [&str; 4] = [
    "WAR_SCORE_LEND_LEASE_GIVEN_IC_FACTOR",
    "WAR_SCORE_LEND_LEASE_GIVEN_FUEL_FACTOR",
    "WAR_SCORE_LEND_LEASE_RECEIVED_IC_FACTOR",
    "WAR_SCORE_LEND_LEASE_RECEIVED_FUEL_FACTOR",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ledger {
    One(Scores),
    Ambiguous,
    Missing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LedgerGap {
    Ambiguous,
    Missing,
}

pub fn score_side(
    own: &[u32],
    opponents: &[u32],
    active: impl Fn(u32, u32) -> bool,
    ledger: impl Fn(u32, u32) -> Ledger,
    history: impl Fn(u32, u32) -> DeliveryHistory,
    mut breakdown: impl FnMut(Vec<Scores>, Vec<DeliveryHistory>) -> Scores,
) -> Result<Vec<Scores>, LedgerGap> {
    let mut scores = Vec::with_capacity(own.len());
    for &country in own {
        let mut directional = Vec::new();
        for &opponent in opponents {
            if active(country, opponent) {
                match ledger(country, opponent) {
                    Ledger::One(scores) => directional.push(scores),
                    Ledger::Ambiguous => return Err(LedgerGap::Ambiguous),
                    Ledger::Missing => return Err(LedgerGap::Missing),
                }
            }
        }
        let deliveries = own.iter().filter(|&&ally| ally != country && !active(country, ally)).map(|&ally| history(country, ally)).collect();
        scores.push(breakdown(directional, deliveries));
    }
    Ok(scores)
}

pub fn permyriad(part: i128, whole: i128) -> Option<u32> {
    if whole <= 0 {
        return None;
    }
    u32::try_from((part.abs() * 20_000 + whole) / (whole * 2)).ok()
}

pub const PARTICIPATION_WHOLE: i128 = 100_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeasureMember<T> {
    pub who: T,
    pub value: i64,
    pub share_of_side: Option<u32>,
    pub share_of_war: Option<u32>,
    pub partial: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MeasureSide<T> {
    pub total: Option<i128>,
    pub share_of_war: Option<u32>,
    pub partial: bool,
    pub members: Vec<MeasureMember<T>>,
}

pub fn magnitude(values: impl IntoIterator<Item = i64>) -> i128 {
    values.into_iter().map(|value| i128::from(value).abs()).sum()
}

pub fn war_total(complete: bool, participation: bool, viewpoint: i128, opposing: i128) -> Option<i128> {
    (complete && !participation).then_some(viewpoint + opposing).filter(|whole| *whole > 0)
}

pub fn measure_side<T>(members: Vec<(T, i64, i64)>, participation: bool, war_total: Option<i128>) -> MeasureSide<T> {
    let magnitude: i128 = members.iter().map(|member| i128::from(member.1).abs()).sum();
    let total: i128 = members.iter().map(|member| i128::from(member.1)).sum();
    let mut ordered: Vec<(usize, (T, i64, i64))> = members.into_iter().enumerate().collect();
    ordered.sort_by(|a, b| i128::from(b.1.1).abs().cmp(&i128::from(a.1.1).abs()).then(a.0.cmp(&b.0)));
    let members: Vec<MeasureMember<T>> = ordered
        .into_iter()
        .map(|(_, (who, value, unknown))| MeasureMember {
            who,
            value,
            share_of_side: if participation { permyriad(i128::from(value), PARTICIPATION_WHOLE) } else { permyriad(i128::from(value), magnitude) },
            share_of_war: war_total.and_then(|whole| permyriad(i128::from(value), whole)),
            partial: unknown != 0,
        })
        .collect();
    let partial = members.iter().any(|member| member.partial);
    MeasureSide { total: (!members.is_empty()).then_some(total), share_of_war: war_total.and_then(|whole| permyriad(magnitude, whole)), partial, members }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(relations: &[(u32, u32, i32, u8)], owned: &[(u32, &[u32])]) -> World {
        let mut world = World::default();
        for &(a, b, start, instigator) in relations {
            world.relations.insert(pair(a, b), Relation { first_country: a, second_country: b, start_hour: start, first_was_instigator: instigator });
            world.adjacent.entry(a).or_default().push(b);
            world.adjacent.entry(b).or_default().push(a);
        }
        for &(owner, enemies) in owned {
            world.owned.insert(owner, enemies.to_vec());
        }
        world
    }

    fn scored(world: &mut World, country: u32, major: u8, strength: i32) {
        world.scores.insert(country, Score { major, divisions: strength, factories: 0, view_subject: 0, score_available: 1 });
    }

    #[test]
    fn two_separate_wars_of_one_viewpoint_are_two_groups_and_a_coalition_is_one() {
        let world = world(
            &[(1, 2, 10, 1), (1, 3, 20, 1), (4, 2, 15, 1)],
            &[(1, &[2, 3]), (2, &[1, 4]), (3, &[1]), (4, &[2])],
        );
        let blobs = world.blobs(1);
        assert_eq!(blobs.len(), 2);
        assert_eq!(blobs[0], Blob { first: vec![1, 4], second: vec![2] }, "an ally fighting the same enemy joins the viewpoint's side");
        assert_eq!(blobs[1], Blob { first: vec![1], second: vec![3, 2] }, "an enemy's co-belligerent the viewpoint's lone side does not fight stays beside it");
        let grouping = world.grouping(1);
        assert_eq!(grouping.blobs[0].1, vec![(1, 2), (2, 4)]);
        assert!(grouping.countries.contains(&4) && grouping.countries.contains(&3));
        assert!(world.blobs(5).is_empty(), "a country at peace sees no war");
    }

    #[test]
    fn the_representative_is_the_oldest_relation_unless_a_stronger_pair_fights() {
        let mut world = world(&[(1, 2, 10, 1), (4, 2, 5, 0), (4, 3, 30, 1), (1, 3, 40, 1)], &[]);
        let blob = Blob { first: vec![1, 4], second: vec![2, 3] };
        let pairs = world.inside(&blob);
        for (country, strength) in [(1, 5), (2, 9), (3, 1), (4, 7)] {
            scored(&mut world, country, 0, strength);
        }
        let mut orders = Vec::new();
        assert_eq!(world.representative(&blob, &pairs, &mut orders), Ok((2, 4)), "the strongest active pair names a war of minor countries");
        assert!(!orders.is_empty());
        scored(&mut world, 4, 1, 7);
        scored(&mut world, 2, 1, 9);
        assert_eq!(world.representative(&blob, &pairs, &mut Vec::new()), Ok((2, 4)), "two majors on the oldest relation keep it");
        world.scores.remove(&3);
        world.scores.get_mut(&4).unwrap().major = 0;
        assert!(world.representative(&blob, &pairs, &mut Vec::new()).unwrap_err().contains("slot"), "an unscored member leaves the war unnamed, by name");
    }

    struct War(usize, Vec<&'static str>);
    struct Group(Vec<&'static str>, Option<&'static str>);

    impl OpenWar for War {
        type Key = &'static str;
        fn id(&self) -> usize {
            self.0
        }
        fn relations(&self) -> impl Iterator<Item = &Self::Key> {
            self.1.iter()
        }
    }

    impl SeenGroup for Group {
        type Key = &'static str;
        fn relations(&self) -> impl Iterator<Item = &Self::Key> {
            self.0.iter()
        }
        fn representative(&self) -> Option<&Self::Key> {
            self.1.as_ref()
        }
    }

    #[test]
    fn a_group_continues_the_war_holding_most_of_its_relations_joins_the_war_named_by_its_representative_or_starts_one() {
        let open = [War(0, vec!["ab", "ac"]), War(1, vec!["de"])];
        let current = [Group(vec!["ab", "ac", "ax"], Some("ab")), Group(vec!["ay", "ab"], Some("ab")), Group(vec!["zz"], None), Group(vec!["de"], Some("de"))];
        assert_eq!(assignment(2, &open, &current), [0, 0, 2, 1]);
        assert_eq!(assignment(0, &[] as &[War], &[Group(vec!["ab"], None)]), [0]);
    }

    #[test]
    fn a_merged_roster_selects_the_first_largest_native_subset_and_prefers_an_exact_group() {
        let groups: Vec<(Vec<&str>, Vec<&str>)> = vec![
            (vec!["ONE"], vec!["TWO"]),
            (vec!["ONE"], vec!["THREE", "FOUR"]),
            (vec!["ONE"], vec!["TWO", "FOUR"]),
            (vec!["ONE", "SIX"], vec!["TWO", "THREE", "FOUR"]),
        ];
        let sides: Vec<(&[&str], &[&str])> = groups.iter().map(|(a, b)| (a.as_slice(), b.as_slice())).collect();
        let merged = merge_sides(&sides[..2]);
        assert_eq!(merged, (vec!["ONE"], vec!["TWO", "THREE", "FOUR"]));
        let repeated: [&[&str]; 2] = [&["ONE", "ONE"], &["TWO"]];
        assert_eq!(merge_sides(&[(repeated[0], repeated[1]), (&["ONE", "SIX"][..], &["TWO"][..])]), (vec!["ONE", "ONE", "SIX"], vec!["TWO"]), "the first group keeps its native order, repeats included");
        assert_eq!(contribution_group((merged.0.as_slice(), merged.1.as_slice()), sides.iter().copied()), Some(1));
        let exact = [vec!["ONE"], vec!["TWO", "THREE", "FOUR"]];
        let mut with_exact = sides.clone();
        with_exact.push((exact[0].as_slice(), exact[1].as_slice()));
        assert_eq!(contribution_group((merged.0.as_slice(), merged.1.as_slice()), with_exact), None);
    }

    #[test]
    fn the_main_war_is_the_largest_going_on_else_the_largest_fought_so_far() {
        let war = |id, active, participants, last| Candidate { active, participants, last, id };
        assert_eq!(main_war([war(1, true, 2, 50), war(2, true, 5, 50), war(3, false, 9, 40)]).map(|w| w.id), Some(2));
        assert_eq!(main_war([war(1, false, 2, 100), war(2, false, 5, 50)]).map(|w| w.id), Some(2));
        assert_eq!(main_war([war(1, false, 5, 40), war(2, false, 5, 50)]).map(|w| w.id), Some(2), "of equal size, the later");
        assert_eq!(main_war([war(2, true, 2, 50), war(1, true, 2, 50)]).map(|w| w.id), Some(1), "then the first begun");
        assert_eq!(main_war([]), None);
    }

    #[test]
    fn a_war_is_named_from_its_instigator_and_the_extra_key_needs_a_side_allied_to_the_viewpoint() {
        let relation = Relation { first_country: 3, second_country: 7, start_hour: 0, first_was_instigator: 0 };
        assert_eq!(naming_sides(&relation), (7, 3, 1));
        assert_eq!(goal_count(4, 9, 1), 9);
        assert_eq!(goal_key(1, 2, 1), (1_u128 << 96) | (2 << 64) | (1 << 32));
        let keys = NameKeys::new("war_name", Some(""), "AAA", "BBB");
        assert_eq!((keys.pair.as_str(), keys.extra.as_str()), ("war_name_AAA_BBB", "war_name_AAA_BBB_BBB"));
        assert_eq!(NameKeys::new("war_name", Some("goal"), "AAA", "BBB").chosen(false, false), "goal");
        assert_eq!(keys.chosen(true, true), keys.extra);
        assert_eq!(keys.chosen(false, true), keys.pair);
        let mut world = world(&[(1, 7, 0, 1)], &[]);
        world.factions.extend([(1, 5), (3, 5)]);
        assert_eq!(world.allied(1, Some(1), 3), Ok(true));
        assert_eq!(world.allied(1, Some(1), 7), Ok(false));
        assert!(world.allied(1, Some(1), 9).is_err(), "an unscored country's subject predicate is not recorded");
        assert!(world.allied(1, Some(2), 9).unwrap_err().contains("selected viewpoint"));
        assert_eq!(extra_name(true, |target| world.allied(1, Some(1), target), 7, 3), Ok(true));
        assert_eq!(extra_name(false, |_| Err("unused"), 7, 3), Ok(false));
    }

    #[test]
    fn a_side_scores_each_member_against_the_enemies_it_fights_and_its_deliveries_to_allies() {
        let active = |a: u32, b: u32| matches!(pair(a, b), (1, 3) | (2, 3));
        let ledger = |a: u32, b: u32| match (a, b) {
            (1, 3) => Ledger::One(Scores { equipment_damage: 5, ..Scores::default() }),
            (2, 3) => Ledger::One(Scores { equipment_damage: 7, ..Scores::default() }),
            _ => Ledger::Missing,
        };
        let history = |a: u32, b: u32| DeliveryHistory { industry_sent: i64::from(a * 10 + b), ..DeliveryHistory::default() };
        let scored = score_side(&[1, 2], &[3], active, ledger, history, |ledgers, deliveries| Scores {
            equipment_damage: ledgers.iter().map(|s| s.equipment_damage).sum(),
            lend_lease_sent: deliveries.iter().map(|d| d.industry_sent).sum(),
            ..Scores::default()
        })
        .unwrap();
        assert_eq!(scored.iter().map(|s| (s.equipment_damage, s.lend_lease_sent)).collect::<Vec<_>>(), [(5, 12), (7, 21)]);
        let missing = score_side(&[3], &[1, 2], active, |_, _| Ledger::Ambiguous, history, |_, _| Scores::default());
        assert_eq!(missing, Err(LedgerGap::Ambiguous));
    }

    #[test]
    fn a_measure_gives_each_side_its_share_of_the_war_and_each_member_its_share_of_the_side_largest_first() {
        assert_eq!(permyriad(1, 3), Some(3_333));
        assert_eq!(permyriad(2, 3), Some(6_667));
        assert_eq!(permyriad(-5, 10), Some(5_000));
        assert_eq!(permyriad(1, 0), None);
        let viewpoint = vec![("A", 300_000, 0), ("B", 600_000, 20_000)];
        let whole = war_total(true, false, magnitude([300_000, 600_000]), magnitude([100_000]));
        assert_eq!(whole, Some(1_000_000));
        let side = measure_side(viewpoint, false, whole);
        assert_eq!(side.members.iter().map(|m| m.who).collect::<Vec<_>>(), ["B", "A"]);
        assert_eq!((side.total, side.share_of_war, side.partial), (Some(900_000), Some(9_000), true));
        assert_eq!((side.members[0].share_of_side, side.members[0].share_of_war), (Some(6_667), Some(6_000)));
        let participation = measure_side(vec![("A", 69_200, 0)], true, war_total(true, true, 1, 1));
        assert_eq!((participation.share_of_war, participation.members[0].share_of_side), (None, Some(6_920)));
        assert_eq!(war_total(false, false, 5, 5), None, "a side missing a member's score has no share of the war");
        assert_eq!(measure_side(Vec::<(&str, i64, i64)>::new(), false, None).total, None);
    }

    #[test]
    fn a_named_goal_gives_its_state_and_country_and_the_arguments_follow_the_name_template() {
        let goal = WarGoal { resolved: 1, type_token: 4, state_count: 2, first_state: 77, country_count: 1, first_country: 9 };
        assert!(goal.names());
        assert_eq!(goal.state(), Some(77));
        assert_eq!(goal.country(), Some(GoalCountry::Raw(9)));
        assert_eq!(WarGoal { first_country: 0, ..goal }.country(), Some(GoalCountry::Reserved));
        assert_eq!(WarGoal { resolved: 0, ..goal }.country(), None, "an unresolved goal names no country");
        assert_eq!(WarGoal { country_count: 0, ..goal }.country(), None);
        assert_eq!(WarGoal { state_count: 0, ..goal }.state(), None);
        let plain = NameArguments { first: "Aish", second: "Bish", first_country: "Aland", second_country: "Bland", state: None, country: None };
        assert_eq!(plain.pairs(), [("FIRST", "Aish"), ("SECOND", "Bish"), ("FIRST_COUNTRY", "Aland"), ("SECOND_COUNTRY", "Bland"), ("ORDER", "")]);
        let goal_named = NameArguments { state: Some("Vale"), country: Some(("Cland", "Cish")), ..plain };
        assert_eq!(goal_named.pairs()[5..], [("STATE", "Vale"), ("COUNTRY", "Cland"), ("COUNTRY_ADJ", "Cish")]);
    }

    #[test]
    fn a_capitulation_counts_once_for_the_identity_seen_since_before_it_and_marks_the_runs_it_falls_in() {
        let mut caps = Capitulations::default();
        caps.identities([(7, "AAA"), (8, "BBB")], 10, true);
        assert_eq!(caps.see(7, 12, 15), Capitulated::New("AAA", 12));
        assert_eq!(caps.see(7, 12, 16), Capitulated::Again);
        assert_eq!(caps.see(8, 9, 15), Capitulated::Unobserved, "dated before its identity was seen");
        assert_eq!(caps.see(8, 16, 15), Capitulated::Unobserved, "dated after the hour read");
        assert_eq!(caps.see(9, 12, 15), Capitulated::Unknown);
        caps.identities([(7, "AAA"), (8, "CCC")], 20, false);
        assert_eq!(caps.see(8, 18, 21), Capitulated::Unobserved, "a new identity on the id is seen only from its own hour");
        assert_eq!(caps.see(8, 20, 21), Capitulated::New("CCC", 20));
        caps.identities([(7, "AAA")], 30, true);
        assert_eq!(caps.see(7, 25, 31), Capitulated::Unobserved, "a restart forgets when identities were first seen");
        assert!(capitulated_during(10, 20, 10) && capitulated_during(10, 20, 20) && !capitulated_during(10, 20, 21));
    }

    #[test]
    fn a_side_is_led_by_the_viewpoint_else_its_first_member_named_by_the_war_and_a_war_ends_by_the_fall_of_a_lead() {
        let members = [("BBB", 5), ("CCC", 5), ("DDD", 3), ("EEE", 3)];
        assert_eq!(side_lead(&members, Some("CCC"), &[]), Some("CCC"));
        assert_eq!(side_lead(&members, Some("ZZZ"), &["EEE"]), Some("EEE"));
        assert_eq!(side_lead(&members, None, &["BBB"]), Some("DDD"));
        assert_eq!(side_lead::<&str>(&[], None, &[]), None);
        let sides = [(Some("AAA"), true), (Some("BBB"), true)];
        assert_eq!(ending(true, false, sides, &[("BBB", 9)]), Ending::Ongoing);
        assert_eq!(ending(false, true, sides, &[("BBB", 9)]), Ending::LastRecorded);
        assert_eq!(ending(false, false, sides, &[("BBB", 9), ("AAA", 12)]), Ending::Capitulated { side: 1, lead: "BBB", hour: 12 }, "the defenders' fall is told first, dated by the last capitulation");
        assert_eq!(ending(false, false, sides, &[("AAA", 4)]), Ending::Capitulated { side: 0, lead: "AAA", hour: 4 });
        assert_eq!(ending(false, false, sides, &[("CCC", 4)]), Ending::Ended);
        assert_eq!(ending(false, false, [(Some("AAA"), true), (Some("BBB"), false)], &[("BBB", 4)]), Ending::Ended, "an empty side cannot fall");
    }
}

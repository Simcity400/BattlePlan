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

pub fn extra_name<E>(extra_exists: bool, allied: impl Fn(u32) -> Result<bool, E>, instigator: u32, defender: u32) -> Result<bool, E> {
    if !extra_exists {
        return Ok(false);
    }
    match allied(instigator) {
        Ok(false) => allied(defender),
        either => either,
    }
}

pub(crate) const NAME_ARGUMENTS: [&str; 5] = ["FIRST", "SECOND", "FIRST_COUNTRY", "SECOND_COUNTRY", "ORDER"];
pub(crate) const NAME_STATE: &str = "STATE";
pub(crate) const NAME_COUNTRY: [&str; 2] = ["COUNTRY", "COUNTRY_ADJ"];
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

pub(crate) const PARTICIPATION_WHOLE: i128 = 100_000;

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

use std::collections::{BTreeSet, HashSet};

pub const ATTACKING_LINK_MISSING: &str = "The attacking country has no resolved link at the war start";
pub const DEFENDING_LINK_MISSING: &str = "The defending country has no resolved link at the war start";

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WarRelation {
    pub first_country: u32,
    pub second_country: u32,
    pub start_hour: i32,
    pub end_hour: i32,
    pub first_was_instigator: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct WarStartEvent {
    pub hour: i32,
    pub attacking: u32,
    pub defending: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CapitulationReading {
    pub country: u32,
    pub capitulated: u8,
    pub capitulated_hour: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CapitulationEvent {
    pub hour: i32,
    pub country: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MissingParty {
    NoLink,
    NoCountry,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WarParty {
    pub raw: u32,
    pub id: Option<u32>,
    pub slot: Option<u32>,
    pub missing: Option<MissingParty>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WarEnd {
    pub hour: i32,
    pub parties: [WarParty; 2],
    pub slots_at_end: [Option<u32>; 2],
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WarEndStep {
    pub ends: Vec<WarEnd>,
    pub ambiguous: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeParty {
    pub reference: u32,
    pub id: Option<u32>,
    pub slot: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeWarEnd {
    pub hour: i32,
    pub observed: i32,
    pub actor: NativeParty,
    pub target: NativeParty,
}

pub const fn relation_ongoing(start_hour: i32, end_hour: i32, hour: i32) -> bool {
    end_hour <= start_hour || hour < end_hour
}

pub(crate) const fn war_start_sides(first_country: u32, second_country: u32, first_was_instigator: u8) -> (u32, u32) {
    if first_was_instigator != 0 { (first_country, second_country) } else { (second_country, first_country) }
}

pub fn war_starts(
    seen: &mut HashSet<(u32, u32, i32)>,
    min_hour: i32,
    relations: impl IntoIterator<Item = WarRelation>,
) -> Vec<WarStartEvent> {
    let mut out = Vec::new();
    for rel in relations {
        if !seen.insert((rel.first_country, rel.second_country, rel.start_hour)) {
            continue;
        }
        if rel.start_hour < min_hour {
            continue;
        }
        let (attacking, defending) = war_start_sides(rel.first_country, rel.second_country, rel.first_was_instigator);
        out.push(WarStartEvent { hour: rel.start_hour, attacking, defending });
    }
    out.sort_unstable();
    out
}

pub fn war_start_missing<T>(attacking: &Option<T>, defending: &Option<T>) -> Option<[Option<&'static str>; 2]> {
    if attacking.is_none() && defending.is_none() {
        return None;
    }
    Some([
        attacking.is_none().then_some(ATTACKING_LINK_MISSING),
        defending.is_none().then_some(DEFENDING_LINK_MISSING),
    ])
}

pub fn capitulations(
    seen: &mut HashSet<(u32, i32)>,
    min_hour: i32,
    rows: impl IntoIterator<Item = CapitulationReading>,
) -> Vec<CapitulationEvent> {
    let mut out = Vec::new();
    for row in rows {
        if row.capitulated == 0 || !seen.insert((row.country, row.capitulated_hour)) {
            continue;
        }
        if row.capitulated_hour < min_hour {
            continue;
        }
        out.push(CapitulationEvent { hour: row.capitulated_hour, country: row.country });
    }
    out.sort_unstable();
    out
}

pub fn country_for_slot(ids: &[u32], preferred: u32) -> Option<u32> {
    match ids {
        [] => None,
        [only] => Some(*only),
        many => many.iter().copied().find(|&id| id == preferred),
    }
}

pub fn resolve_war_party(
    raw: u32,
    link_slot: impl Fn(u32) -> Option<u32>,
    country_at_slot: impl Fn(u32, u32) -> Option<u32>,
) -> WarParty {
    let Some(slot) = link_slot(raw) else {
        return WarParty { raw, id: None, slot: None, missing: Some(MissingParty::NoLink) };
    };
    match country_at_slot(slot, raw) {
        Some(id) => WarParty { raw, id: Some(id), slot: Some(slot), missing: None },
        None => WarParty { raw, id: None, slot: Some(slot), missing: Some(MissingParty::NoCountry) },
    }
}

pub fn war_ends(
    hour: i32,
    candidates: &[(u32, u32)],
    curr_active: &[(u32, u32)],
    prev_resolve: impl Fn(u32) -> WarParty,
    curr_resolve: impl Fn(u32) -> WarParty,
    slot_at_end: impl Fn(&WarParty) -> Option<u32>,
) -> WarEndStep {
    if candidates.is_empty() {
        return WarEndStep::default();
    }
    let mut curr_all = Vec::with_capacity(curr_active.len());
    let mut curr_resolved = HashSet::with_capacity(curr_active.len());
    let mut curr_partial = Vec::new();
    for &(a, b) in curr_active {
        let pair = (curr_resolve(a).id, curr_resolve(b).id);
        curr_all.push(pair);
        match pair {
            (Some(x), Some(y)) => {
                curr_resolved.insert((x.min(y), x.max(y)));
            }
            _ => curr_partial.push(pair),
        }
    }
    let mut out = WarEndStep::default();
    let mut emitted: BTreeSet<(bool, u32, u32)> = BTreeSet::new();
    let may_be = |w: Option<u32>, g: Option<u32>| w.zip(g).is_none_or(|(x, y)| x == y);
    for &(ra, rb) in candidates {
        let (pa, pb) = (prev_resolve(ra), prev_resolve(rb));
        let (ia, ib) = (pa.id, pb.id);
        let may_match = |ca: Option<u32>, cb: Option<u32>| (may_be(ia, ca) && may_be(ib, cb)) || (may_be(ia, cb) && may_be(ib, ca));
        let proven = match (ia, ib) {
            (Some(x), Some(y)) if curr_resolved.contains(&(x.min(y), x.max(y))) => false,
            (Some(_), Some(_)) if curr_partial.iter().any(|&(ca, cb)| may_match(ca, cb)) => {
                out.ambiguous = true;
                false
            }
            (Some(x), Some(y)) => emitted.insert((true, x.min(y), x.max(y))),
            _ if curr_all.iter().any(|&(ca, cb)| may_match(ca, cb)) => {
                out.ambiguous = true;
                false
            }
            _ => emitted.insert((false, ra.min(rb), ra.max(rb))),
        };
        if proven {
            let slots_at_end = [slot_at_end(&pa), slot_at_end(&pb)];
            out.ends.push(WarEnd { hour, parties: [pa, pb], slots_at_end });
        }
    }
    out
}

pub fn war_end_matches_native(end: &WarEnd, native: &NativeWarEnd) -> bool {
    if native.hour != end.hour && native.hour != end.hour - 1 {
        return false;
    }
    let matches = |ep: &WarParty, slot_end: Option<u32>, party: NativeParty| {
        if let (Some(eid), Some(pid)) = (ep.id, party.id) {
            return eid == pid;
        }
        if party.reference != 0 && ep.raw == party.reference {
            return true;
        }
        matches!(party.slot, Some(slot) if (if native.hour == end.hour { slot_end } else { ep.slot }) == Some(slot))
    };
    let ([p0, p1], [s0, s1]) = (&end.parties, end.slots_at_end);
    (matches(p0, s0, native.actor) && matches(p1, s1, native.target))
        || (matches(p0, s0, native.target) && matches(p1, s1, native.actor))
}

pub fn superseded_by_native(end: &WarEnd, native_ends: &[NativeWarEnd]) -> Option<i32> {
    native_ends.iter().filter(|n| war_end_matches_native(end, n)).map(|n| n.observed).min()
}

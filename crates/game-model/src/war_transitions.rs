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

pub const fn war_start_sides(first_country: u32, second_country: u32, first_was_instigator: u8) -> (u32, u32) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn war_relation_ongoing_and_start_sides_follow_recorded_hours_and_instigator() {
        assert!(relation_ongoing(100, 0, 500));
        assert!(relation_ongoing(100, 300, 299));
        assert!(!relation_ongoing(100, 300, 300));
        assert_eq!(war_start_sides(10, 20, 1), (10, 20));
        assert_eq!(war_start_sides(10, 20, 0), (20, 10));
    }

    #[test]
    fn war_starts_and_capitulations_deduplicate_and_filter_before_campaign_start() {
        let mut seen_wars = HashSet::new();
        let first_pass = war_starts(
            &mut seen_wars,
            100,
            [
                WarRelation { first_country: 1, second_country: 2, start_hour: 99, end_hour: 0, first_was_instigator: 1 },
                WarRelation { first_country: 1, second_country: 3, start_hour: 100, end_hour: 0, first_was_instigator: 0 },
                WarRelation { first_country: 1, second_country: 3, start_hour: 100, end_hour: 0, first_was_instigator: 0 },
            ],
        );
        assert_eq!(first_pass, vec![WarStartEvent { hour: 100, attacking: 3, defending: 1 }]);
        assert!(war_starts(&mut seen_wars, 100, [WarRelation { first_country: 1, second_country: 3, start_hour: 100, end_hour: 0, first_was_instigator: 0 }]).is_empty());

        assert_eq!(war_start_missing::<u32>(&None, &None), None);
        assert_eq!(war_start_missing(&Some(1), &None), Some([None, Some(DEFENDING_LINK_MISSING)]));

        let mut seen_caps = HashSet::new();
        let caps = capitulations(
            &mut seen_caps,
            100,
            [
                CapitulationReading { country: 1, capitulated: 0, capitulated_hour: 101 },
                CapitulationReading { country: 2, capitulated: 1, capitulated_hour: 90 },
                CapitulationReading { country: 3, capitulated: 1, capitulated_hour: 102 },
                CapitulationReading { country: 3, capitulated: 1, capitulated_hour: 102 },
            ],
        );
        assert_eq!(caps, vec![CapitulationEvent { hour: 102, country: 3 }]);
    }

    #[test]
    fn war_ends_handles_slot_reuse_link_reassignment_ambiguity_and_native_supersession() {
        let resolve_from = |links: HashMap<u32, u32>, by_slot: HashMap<u32, Vec<u32>>| {
            move |raw: u32| resolve_war_party(raw, |r| links.get(&r).copied(), |slot, pref| by_slot.get(&slot).and_then(|ids| country_for_slot(ids, pref)))
        };

        let prev = resolve_from(HashMap::from([(9001, 7), (9002, 9)]), HashMap::from([(7, vec![9001]), (9, vec![9002])]));
        let curr = resolve_from(HashMap::from([(9001, 7), (9009, 7), (9002, 9)]), HashMap::from([(7, vec![9009]), (9, vec![9002])]));
        let reused = war_ends(101, &[(9001, 9002)], &[(9009, 9002)], &prev, &curr, |p| match p.id {
            Some(9002) => Some(9),
            _ => None,
        });
        assert!(!reused.ambiguous);
        assert_eq!(reused.ends.len(), 1);
        assert_eq!((reused.ends[0].parties[0].id, reused.ends[0].parties[1].id), (Some(9001), Some(9002)));

        let amb_prev = resolve_from(HashMap::from([(9001, 7), (9002, 9)]), HashMap::from([(7, vec![9001]), (9, vec![9002])]));
        let amb_curr = resolve_from(HashMap::from([(9001, 7), (9002, 9)]), HashMap::from([(7, vec![9001]), (9, vec![9002])]));
        let ambiguous = war_ends(101, &[(9001, 9002)], &[(9001, 9999)], &amb_prev, &amb_curr, |p| p.slot);
        assert!(ambiguous.ambiguous);
        assert!(ambiguous.ends.is_empty());

        let end = WarEnd {
            hour: 120,
            parties: [
                WarParty { raw: 9001, id: Some(9001), slot: Some(7), missing: None },
                WarParty { raw: 9002, id: Some(9002), slot: Some(9), missing: None },
            ],
            slots_at_end: [Some(8), Some(9)],
        };
        let native_late = NativeWarEnd {
            hour: 120,
            observed: 123,
            actor: NativeParty { reference: 0, id: None, slot: Some(8) },
            target: NativeParty { reference: 0, id: None, slot: Some(9) },
        };
        assert_eq!(superseded_by_native(&end, &[native_late]), Some(123));
        let native_wrong_hour = NativeWarEnd { hour: 118, ..native_late };
        assert_eq!(superseded_by_native(&end, &[native_wrong_hour]), None);
    }
}

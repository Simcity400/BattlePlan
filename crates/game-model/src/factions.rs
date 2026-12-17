use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MembershipChange {
    pub country: u32,
    pub faction: u64,
    pub joined: bool,
}

pub fn active_membership(
    members: impl IntoIterator<Item = (u32, u64)>,
    factions: &HashSet<u64>,
) -> BTreeMap<u32, u64> {
    members.into_iter().filter(|&(_, faction)| factions.contains(&faction)).collect()
}

pub fn membership_step(
    country: u32,
    prev: Option<u64>,
    curr: Option<u64>,
) -> [Option<MembershipChange>; 2] {
    if prev == curr {
        return [None, None];
    }
    [
        prev.map(|faction| MembershipChange { country, faction, joined: false }),
        curr.map(|faction| MembershipChange { country, faction, joined: true }),
    ]
}

pub fn membership_changes(
    prev: &BTreeMap<u32, u64>,
    curr: &BTreeMap<u32, u64>,
) -> Vec<MembershipChange> {
    let mut out = Vec::new();
    for (&country, &old) in prev {
        let now = curr.get(&country).copied();
        if now != Some(old) {
            out.push(MembershipChange { country, faction: old, joined: false });
            if let Some(new) = now {
                out.push(MembershipChange { country, faction: new, joined: true });
            }
        }
    }
    for (&country, &new) in curr {
        if !prev.contains_key(&country) {
            out.push(MembershipChange { country, faction: new, joined: true });
        }
    }
    out.sort_unstable();
    out
}

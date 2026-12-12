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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn faction_membership_tracks_joins_leaves_switches_and_dissolved_factions() {
        let f10 = HashSet::from([10, 20]);
        let prev = active_membership([(1, 10), (2, 10), (3, 99)], &f10);
        assert_eq!(prev, BTreeMap::from([(1, 10), (2, 10)]));
        let curr = active_membership([(2, 20), (4, 10)], &f10);
        assert_eq!(
            membership_changes(&prev, &curr),
            vec![
                MembershipChange { country: 1, faction: 10, joined: false },
                MembershipChange { country: 2, faction: 10, joined: false },
                MembershipChange { country: 2, faction: 20, joined: true },
                MembershipChange { country: 4, faction: 10, joined: true },
            ]
        );
        assert_eq!(membership_step(7, Some(10), Some(10)), [None, None]);
        assert_eq!(
            membership_step(7, Some(10), Some(20)),
            [
                Some(MembershipChange { country: 7, faction: 10, joined: false }),
                Some(MembershipChange { country: 7, faction: 20, joined: true }),
            ]
        );
    }
}

use std::collections::{BTreeMap, BTreeSet};

use game_model::land_battle::PROGRESS_NOT_RECORDED;
use game_model::land_combat_progress::land_progress;
use replay_data::rows::{DivisionRow, LandCombatDetailsRow, LandCombatRow};

pub const FORCES_NOT_RECORDED: &str = "The battle's forces were not recorded at this hour";
pub const DETAILS_NOT_RECORDED: &str = "Land combat details were not recorded at this hour";
pub const MEMBERS_NOT_RECORDED: &str = "The battle's divisions were not recorded at this hour";

pub struct HourRows<'a> {
    pub details: Result<Option<&'a LandCombatDetailsRow>, String>,
    pub combat: Result<Option<&'a LandCombatRow>, String>,
    pub divisions: Result<&'a [DivisionRow], String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SideHour {
    pub committed: Vec<u64>,
    pub reserves: Vec<u64>,
    pub organisation: Result<i64, String>,
    pub strength: Result<i64, String>,
    pub tactic: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForcesHour {
    pub hour: i32,
    pub sides: Result<[SideHour; 2], String>,
    pub members: Result<[Vec<u64>; 2], String>,
    pub progress: Result<i64, String>,
}

fn division<'a>(divisions: &'a [DivisionRow], id: u64) -> Option<&'a DivisionRow> {
    divisions.binary_search_by_key(&id, |row| row.id).ok().map(|at| &divisions[at])
}

fn summed(divisions: &Result<&[DivisionRow], String>, ids: &[u64], what: &str, value: impl Fn(&DivisionRow) -> i64) -> Result<i64, String> {
    let divisions = divisions.as_ref().map_err(|why| format!("{what} not recorded: {why}"))?;
    ids.iter().try_fold(0_i64, |total, &id| match division(divisions, id) {
        Some(row) => Ok(total.saturating_add(value(row))),
        None => Err(format!("{what} not recorded: division {id} has no row in Divisions at this hour")),
    })
}

fn tactic(token: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(token).ok()?.trim_matches(char::from(0)).trim();
    (!text.is_empty()).then(|| text.to_owned())
}

pub fn forces_at(hour: i32, rows: &HourRows<'_>) -> Option<ForcesHour> {
    let live = matches!(rows.details, Ok(Some(_))) || matches!(rows.combat, Ok(Some(_)));
    let unknown = rows.details.is_err() && rows.combat.is_err();
    if !live && !unknown {
        return None;
    }
    let sides = match &rows.details {
        Ok(Some(details)) => Ok([0, 1].map(|side| {
            let held = &details.sides[side];
            SideHour {
                committed: held.committed.clone(),
                reserves: held.reserves.clone(),
                organisation: summed(&rows.divisions, &held.committed, "Organisation", |row| row.organisation),
                strength: summed(&rows.divisions, &held.committed, "Strength", |row| row.hit_points),
                tactic: tactic(&held.tactic_token),
            }
        })),
        Ok(None) => Err(DETAILS_NOT_RECORDED.to_owned()),
        Err(why) => Err(format!("{DETAILS_NOT_RECORDED}: {why}")),
    };
    let members = match &rows.combat {
        Ok(Some(combat)) => Ok([combat.attackers.clone(), combat.defenders.clone()]),
        Ok(None) => Err(MEMBERS_NOT_RECORDED.to_owned()),
        Err(why) => Err(format!("{MEMBERS_NOT_RECORDED}: {why}")),
    };
    let progress = match (&members, &rows.divisions) {
        (Ok([attackers, defenders]), Ok(divisions)) => land_progress(attackers, defenders, |id| division(divisions, id).map(|row| row.organisation))
            .map_err(|member| format!("{PROGRESS_NOT_RECORDED}: division {member} has no recorded organisation in Divisions at this hour")),
        (Err(why), _) => Err(format!("{PROGRESS_NOT_RECORDED}: {why}")),
        (_, Err(why)) => Err(format!("{PROGRESS_NOT_RECORDED}: {why}")),
    };
    Some(ForcesHour { hour, sides, members, progress })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub hour: i32,
    pub divisions: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Low {
    pub value: i64,
    pub hour: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Share {
    pub tactic: String,
    pub hours: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LandForces {
    hours: Vec<ForcesHour>,
}

impl LandForces {
    pub fn push(&mut self, hour: ForcesHour) {
        match self.hours.binary_search_by_key(&hour.hour, |held| held.hour) {
            Ok(at) => self.hours[at] = hour,
            Err(at) => self.hours.insert(at, hour),
        }
    }

    pub fn hours(&self) -> &[ForcesHour] {
        &self.hours
    }

    pub fn upto(&self, at: i32) -> &[ForcesHour] {
        &self.hours[..self.hours.partition_point(|held| held.hour <= at)]
    }

    pub fn last_at(&self, at: i32) -> Option<&ForcesHour> {
        self.upto(at).last()
    }

    pub fn reached(&self) -> Option<i32> {
        self.hours.last().map(|held| held.hour)
    }

    fn sides(&self, at: i32, side: usize) -> impl Iterator<Item = (i32, &SideHour)> {
        self.upto(at).iter().filter_map(move |held| held.sides.as_ref().ok().map(|sides| (held.hour, &sides[side])))
    }

    pub fn joined(&self, at: i32, side: usize) -> Option<usize> {
        let mut seen = BTreeSet::new();
        let mut any = false;
        for held in self.upto(at) {
            if let Ok(members) = &held.members {
                any = true;
                seen.extend(members[side].iter().copied());
            }
        }
        any.then_some(seen.len())
    }

    pub fn committed_ever(&self, at: i32, side: usize) -> Option<usize> {
        let mut seen = BTreeSet::new();
        let mut any = false;
        for (_, held) in self.sides(at, side) {
            any = true;
            seen.extend(held.committed.iter().copied());
        }
        any.then_some(seen.len())
    }

    pub fn most_in_reserve(&self, at: i32, side: usize) -> Option<(usize, i32)> {
        self.sides(at, side).map(|(hour, held)| (held.reserves.len(), hour)).fold(None, |best, now| match best {
            Some((most, _)) if most >= now.0 => best,
            _ => Some(now),
        })
    }

    pub fn arrivals(&self, at: i32, side: usize) -> Vec<Arrival> {
        let mut seen = BTreeSet::new();
        let mut out = Vec::new();
        for (hour, held) in self.sides(at, side) {
            let first = seen.is_empty();
            let fresh = held.committed.iter().filter(|id| seen.insert(**id)).count();
            if fresh > 0 && !first {
                out.push(Arrival { hour, divisions: u32::try_from(fresh).unwrap_or(u32::MAX) });
            }
        }
        out
    }

    pub fn tactic_shares(&self, at: i32, side: usize) -> Vec<Share> {
        let mut hours: BTreeMap<&str, u32> = BTreeMap::new();
        for (_, held) in self.sides(at, side) {
            if let Some(tactic) = &held.tactic {
                *hours.entry(tactic.as_str()).or_default() += 1;
            }
        }
        let mut out: Vec<Share> = hours.into_iter().map(|(tactic, hours)| Share { tactic: tactic.to_owned(), hours }).collect();
        out.sort_by(|a, b| b.hours.cmp(&a.hours).then_with(|| a.tactic.cmp(&b.tactic)));
        out
    }

    pub fn lowest_organisation(&self, at: i32, side: usize) -> Option<Low> {
        self.sides(at, side).filter_map(|(hour, held)| held.organisation.as_ref().ok().map(|&value| Low { value, hour })).fold(None, |low: Option<Low>, now| match low {
            Some(held) if held.value <= now.value => Some(held),
            _ => Some(now),
        })
    }
}

#[cfg(test)]
mod tests {
    use replay_data::rows::LandCombatSideDetails;

    use super::*;

    fn division_row(id: u64, organisation: i64, hit_points: i64) -> DivisionRow {
        DivisionRow { id, organisation, hit_points, ..DivisionRow::default() }
    }

    fn side(committed: &[u64], reserves: &[u64], tactic: &str) -> LandCombatSideDetails {
        LandCombatSideDetails { committed: committed.to_vec(), reserves: reserves.to_vec(), tactic_token: tactic.as_bytes().to_vec(), ..LandCombatSideDetails::default() }
    }

    fn details(attacker: LandCombatSideDetails, defender: LandCombatSideDetails) -> LandCombatDetailsRow {
        LandCombatDetailsRow { combat: 7, sides: [attacker, defender], ..LandCombatDetailsRow::default() }
    }

    fn combat(attackers: &[u64], defenders: &[u64]) -> LandCombatRow {
        LandCombatRow { id: 7, attackers: attackers.to_vec(), defenders: defenders.to_vec(), ..LandCombatRow::default() }
    }

    #[test]
    fn an_hour_sums_organisation_and_strength_over_the_committed_divisions_only() {
        let divisions = [division_row(1, 3_000_000, 20_000_000), division_row(2, 1_000_000, 9_000_000), division_row(5, 4_000_000, 30_000_000), division_row(6, 7_000_000, 11_000_000)];
        let details = details(side(&[1, 2], &[], "tactic_shock"), side(&[5], &[6], "tactic_delay"));
        let combat = combat(&[1, 2], &[5, 6]);
        let rows = HourRows { details: Ok(Some(&details)), combat: Ok(Some(&combat)), divisions: Ok(&divisions) };
        let hour = forces_at(40, &rows).expect("the battle is live");
        let sides = hour.sides.expect("sides read");
        assert_eq!((sides[0].organisation.clone(), sides[0].strength.clone()), (Ok(4_000_000), Ok(29_000_000)));
        assert_eq!((sides[1].organisation.clone(), sides[1].strength.clone()), (Ok(4_000_000), Ok(30_000_000)), "a reserve's organisation is not the committed line's");
        assert_eq!(sides[1].reserves, vec![6]);
        assert_eq!(sides[0].tactic.as_deref(), Some("tactic_shock"));
        assert_eq!(hour.progress, Ok(4_000_000 * 100_000 / 15_000_000), "progress counts every member, reserves included");
    }

    #[test]
    fn a_member_without_a_divisions_row_withholds_its_figures_by_name() {
        let divisions = [division_row(1, 3_000_000, 20_000_000)];
        let details = details(side(&[1, 9], &[], ""), side(&[], &[], ""));
        let combat = combat(&[1, 9], &[]);
        let rows = HourRows { details: Ok(Some(&details)), combat: Ok(Some(&combat)), divisions: Ok(&divisions) };
        let hour = forces_at(40, &rows).unwrap();
        let sides = hour.sides.unwrap();
        assert!(sides[0].organisation.as_ref().is_err_and(|why| why.contains("division 9")), "{:?}", sides[0].organisation);
        assert_eq!(sides[1].organisation, Ok(0), "an empty side sums to zero, which is recorded");
        assert!(hour.progress.as_ref().is_err_and(|why| why.starts_with(PROGRESS_NOT_RECORDED) && why.contains("division 9")), "{:?}", hour.progress);
        assert_eq!(sides[0].tactic, None);
    }

    #[test]
    fn an_hour_the_battle_is_absent_from_is_no_hour_and_a_missing_table_is_named() {
        let divisions: [DivisionRow; 0] = [];
        let absent = HourRows { details: Ok(None), combat: Ok(None), divisions: Ok(&divisions) };
        assert_eq!(forces_at(1, &absent), None);
        let blind = HourRows { details: Err("LandCombatDetails not recorded".into()), combat: Err("LandCombats not recorded".into()), divisions: Ok(&divisions) };
        let hour = forces_at(1, &blind).expect("an unread hour stays, with its reasons");
        assert!(hour.sides.is_err_and(|why| why.contains("LandCombatDetails")));
        assert!(hour.progress.is_err());
    }

    fn hour(at: i32, committed: [&[u64]; 2], reserves: [&[u64]; 2], organisation: [i64; 2], tactics: [&str; 2]) -> ForcesHour {
        let side = |i: usize| SideHour {
            committed: committed[i].to_vec(),
            reserves: reserves[i].to_vec(),
            organisation: Ok(organisation[i]),
            strength: Ok(0),
            tactic: (!tactics[i].is_empty()).then(|| tactics[i].to_owned()),
        };
        let members = [0, 1].map(|i| committed[i].iter().chain(reserves[i]).copied().collect());
        ForcesHour { hour: at, sides: Ok([side(0), side(1)]), members: Ok(members), progress: Ok(50_000) }
    }

    #[test]
    fn the_course_counts_arrivals_reserves_tactic_shares_and_the_lowest_organisation() {
        let mut forces = LandForces::default();
        forces.push(hour(10, [&[1], &[5, 6]], [&[], &[7]], [300, 900], ["tactic_shock", "tactic_delay"]));
        forces.push(hour(12, [&[1, 2, 3], &[5, 6]], [&[], &[7, 8]], [250, 700], ["tactic_shock", "tactic_delay"]));
        forces.push(hour(11, [&[1, 2], &[5, 6]], [&[4], &[7]], [200, 800], ["tactic_infantry_charge", "tactic_delay"]));
        forces.push(hour(13, [&[2, 3], &[5, 7]], [&[], &[]], [260, 650], ["tactic_shock", "tactic_ambush"]));
        assert_eq!(forces.hours().iter().map(|held| held.hour).collect::<Vec<_>>(), [10, 11, 12, 13], "hours read out of order sit in order");
        assert_eq!(forces.arrivals(13, 0), [Arrival { hour: 11, divisions: 1 }, Arrival { hour: 12, divisions: 1 }], "the opening line is no arrival");
        assert_eq!(forces.arrivals(13, 1), [Arrival { hour: 13, divisions: 1 }], "a reserve moving into the line arrives then");
        assert_eq!(forces.committed_ever(13, 0), Some(3));
        assert_eq!(forces.committed_ever(11, 0), Some(2), "only the hours up to the playhead count");
        assert_eq!(forces.joined(13, 0), Some(4), "a division that only waited in reserve still joined");
        assert_eq!(forces.most_in_reserve(13, 1), Some((2, 12)));
        assert_eq!(forces.lowest_organisation(13, 0), Some(Low { value: 200, hour: 11 }));
        assert_eq!(forces.lowest_organisation(13, 1), Some(Low { value: 650, hour: 13 }));
        let shares = forces.tactic_shares(13, 0);
        assert_eq!(shares, [Share { tactic: "tactic_shock".into(), hours: 3 }, Share { tactic: "tactic_infantry_charge".into(), hours: 1 }]);
        assert_eq!(forces.last_at(12).map(|held| held.hour), Some(12));
        assert_eq!(LandForces::default().joined(13, 0), None, "nothing read is not zero");
    }
}

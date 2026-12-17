use std::collections::{BTreeMap, BTreeSet};

use game_model::land_battle::PROGRESS_NOT_RECORDED;
use game_model::land_combat_progress::land_progress;
use replay_data::rows::{DivisionRow, LandCombatDetailsRow, LandCombatRow};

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

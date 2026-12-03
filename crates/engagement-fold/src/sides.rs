use crate::engaged::{self, Engaged, Removal};
use crate::read::available;
use replay_data::rows::{LandCombatSideRow, tables};
use replay_frame::frame::Tables;
use std::{collections::BTreeMap, io};

pub fn land_sides<F: Tables + ?Sized>(frame: &F) -> io::Result<engaged::HourSides> {
    let sides = land_side_rows(frame)?;
    let combats = available::<tables::LandCombats, F>(frame)?;
    let mut out = engaged::HourSides {
        sides: BTreeMap::new(),
        complete: combats.is_complete(),
        removal: Removal::BothSidesUnlessRoundRetreat,
    };
    for combat in combats.rows() {
        let sets = sides.get(&combat.id);
        for (side, units, lists) in [
            (
                0,
                &combat.attackers,
                sets.map(|s| (s.attacker_primary.clone(), s.attacker_secondary.clone())),
            ),
            (
                1,
                &combat.defenders,
                sets.map(|s| (s.defender_primary.clone(), s.defender_secondary.clone())),
            ),
        ] {
            let mut units = units.clone();
            units.sort_unstable();
            out.sides.insert(
                (combat.id, side),
                engaged::Side {
                    units: Some(units),
                    added: engaged::Added::NoTrigger,
                    unit_lists: lists.clone(),
                    lists,
                },
            );
        }
    }
    Ok(out)
}

pub fn land_side_rows<F: Tables + ?Sized>(frame: &F) -> io::Result<BTreeMap<u64, &LandCombatSideRow>> {
    Ok(available::<tables::LandCombatSides, F>(frame)?
        .rows()
        .iter()
        .map(|row| (row.combat, row))
        .collect())
}

pub fn naval_sides<F: Tables + ?Sized>(frame: &F) -> io::Result<engaged::HourSides> {
    let combats = available::<tables::NavalCombats, F>(frame)?;
    let mut out = engaged::HourSides {
        sides: BTreeMap::new(),
        complete: combats.is_complete(),
        removal: Removal::BothSides,
    };
    if combats.rows().is_empty() {
        return Ok(out);
    }
    let details: BTreeMap<u64, _> = available::<tables::NavalCombatDetails, F>(frame)?
        .rows()
        .iter()
        .map(|row| (row.combat, row))
        .collect();
    let participants = available::<tables::NavalCombatParticipants, F>(frame)?;
    let mut convoys: BTreeMap<(u64, u8), Vec<u64>> = BTreeMap::new();
    if participants.is_complete() {
        for member in participants.rows().iter().filter(|member| member.ship == 0) {
            convoys
                .entry((member.combat, member.side))
                .or_default()
                .push(u64::from(member.battle_slot));
        }
        for slots in convoys.values_mut() {
            slots.sort_unstable();
        }
    }
    let forces = available::<tables::TaskForces, F>(frame)?.rows();
    let unit_lists = |units: &[u64]| {
        let mut lists = (Vec::new(), Vec::new());
        for &unit in units {
            let force = &forces[forces.binary_search_by_key(&unit, |force| force.id).ok()?];
            lists.0.push(force.logical_owner);
            if (force.roster_owner as i32) > 0 {
                lists.1.push(force.roster_owner);
            }
        }
        Some(lists)
    };
    for combat in combats.rows() {
        for side in 0..2_u8 {
            let key = (combat.id, side);
            let recorded = details
                .get(&combat.id)
                .map(|detail| &detail.sides[usize::from(side)]);
            let units = recorded.map(|recorded| {
                let mut units = recorded.units.clone();
                units.sort_unstable();
                units
            });
            out.sides.insert(
                key,
                engaged::Side {
                    unit_lists: recorded.and_then(|recorded| unit_lists(&recorded.units)),
                    units,
                    added: if participants.is_complete() {
                        engaged::Added::Observed(convoys.get(&key).cloned().unwrap_or_default())
                    } else {
                        engaged::Added::Unavailable
                    },
                    lists: recorded.map(|recorded| {
                        (
                            recorded.summary.countries.clone(),
                            recorded.summary.secondary_countries.clone(),
                        )
                    }),
                },
            );
        }
    }
    Ok(out)
}

pub fn recorded_bytes<F: Tables + ?Sized>(frame: &F) -> io::Result<BTreeMap<u64, [u8; 2]>> {
    Ok(available::<tables::NavalCombatDetails, F>(frame)?
        .rows()
        .iter()
        .map(|row| (row.combat, row.sides.each_ref().map(|side| side.engaged)))
        .collect())
}

pub fn settle(flag: Engaged, bytes: Option<&[u8; 2]>) -> Engaged {
    match (flag, bytes) {
        (Engaged::Ambiguous(_) | Engaged::Unknown, Some(bytes)) => {
            if bytes.iter().any(|&byte| byte != 0) {
                Engaged::Yes
            } else {
                Engaged::No
            }
        }
        _ => flag,
    }
}

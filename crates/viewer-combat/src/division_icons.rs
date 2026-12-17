use super::defines::LandDefines;
use replay_data::{
    rows::LandCombatDetailsRow, rows::LandCombatMember, rows::LandCombatMemberValues,
};
use std::collections::BTreeMap;

const SCALE: i64 = 100_000;

const RECORDED_KINDS: [u32; 8] = [2, 7, 10, 13, 27, 8, 17, 16];

fn guarded(numerator: i64, denominator: i64) -> Option<i64> {
    if (numerator as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd {
        numerator.wrapping_mul(SCALE).checked_div(denominator)
    } else {
        Some(0xffff_ffff)
    }
}

pub(super) fn pierce_bucket(thresholds: &[i64], armour: i64, piercing: i64) -> Option<usize> {
    let ratio = if armour == 0 {
        10_000_000
    } else {
        guarded(piercing, armour)?
    };
    Some(
        thresholds
            .iter()
            .position(|threshold| *threshold <= ratio)
            .unwrap_or(0),
    )
}

fn fixed_limit(define: f32) -> i64 {
    ((if define >= 0.0 { 1.0_f32 } else { 0.0 } + define * 100_000.0_f32) - 0.5_f32) as i64
}

fn armour_frames(
    content: &LandDefines,
    unit: &LandCombatMemberValues,
    opponents: &[&LandCombatMemberValues],
) -> Option<[Option<u32>; 2]> {
    let thresholds = &content.piercing_thresholds;
    let defines = content.armour_icons;
    let mut ours = vec![0_i32; thresholds.len()];
    let mut theirs = vec![0_i32; thresholds.len()];
    let mut armoured = 0_i32;
    for opponent in opponents {
        if opponent.armour > 0 {
            armoured += 1;
        }
        if !thresholds.is_empty() {
            ours[pierce_bucket(thresholds, opponent.armour, unit.piercing)?] += 1;
            theirs[pierce_bucket(thresholds, unit.armour, opponent.piercing)?] += 1;
        }
    }
    let piercing = (armoured > 0)
        .then(|| {
            let pierced: i32 = ours[..ours.len().saturating_sub(1)].iter().sum();
            let fraction = pierced as f32 / armoured as f32;
            if fraction >= defines[0] {
                Some(11)
            } else if fraction >= defines[1] {
                Some(10)
            } else {
                None
            }
        })
        .flatten();
    let (full, rest) =
        thresholds
            .iter()
            .zip(&theirs)
            .fold((0_i64, 0_i64), |(full, rest), (threshold, count)| {
                let count = i64::from(*count);
                (
                    full.wrapping_add(threshold.wrapping_mul(count).wrapping_mul(SCALE) / SCALE),
                    rest.wrapping_add(
                        (SCALE.wrapping_sub(*threshold))
                            .wrapping_mul(count)
                            .wrapping_mul(SCALE)
                            / SCALE,
                    ),
                )
            });
    let ratio = if full == 0 {
        SCALE
    } else {
        guarded(rest, full)?
    };
    let armour = if ratio >= fixed_limit(defines[2]) {
        Some(9)
    } else if ratio >= fixed_limit(defines[3]) {
        Some(8)
    } else {
        None
    };
    Some([piercing, armour])
}

pub(super) fn fuel_ratio([fuel, capacity, define]: [i64; 3]) -> i64 {
    let capacity = capacity.wrapping_mul(define) / SCALE;
    if capacity <= 0 {
        return SCALE;
    }
    guarded(fuel, capacity).map_or(SCALE, |ratio| ratio.clamp(0, SCALE))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Omitted {
    Details,
    Opponent,
    Values,
    ArmourTrap,
    Defines,
    AirDefense(&'static str),
    SideFlags,
    Exile(u32),
}

impl Omitted {
    pub(super) fn reason(self) -> String {
        const FROM_ARMOUR: &str =
            "armour 8 to 11, leader 12, fuel 16, anti-air 13 and the exile icons 14 and 15";
        const FROM_AIR: &str = "the anti-air icon 13 and the exile icons 14 and 15 after it";
        match self {
            Self::Details => format!(
                "the combat has no LandCombatDetails row, so every derived icon after the recorded kinds is omitted: {FROM_ARMOUR}"
            ),
            Self::Opponent => format!(
                "an opposing committed LandCombatDivisions row is missing, so every icon from armour on is omitted: {FROM_ARMOUR}"
            ),
            Self::Values => format!(
                "a committed division's values are in neither its LandCombatDivisions row nor its division's rows, so every icon from armour on is omitted: {FROM_ARMOUR}"
            ),
            Self::ArmourTrap => format!(
                "the game's armour division traps on the recorded armour and piercing, so every icon from armour on is omitted: {FROM_ARMOUR}"
            ),
            Self::Defines => format!(
                "the content's land combat defines are unavailable, so every derived icon after the recorded kinds is omitted: {FROM_ARMOUR}"
            ),
            Self::AirDefense(cause) => format!(
                "the anti-air value cannot be computed ({cause}), so {FROM_AIR} are omitted"
            ),
            Self::SideFlags => format!(
                "the combat has no LandCombatSides row, so the side flag 0x4000 that decides the anti-air icon is unknown and {FROM_AIR} are omitted"
            ),
            Self::Exile(14) => {
                "the exile icon 14 is undecided, so it and the exile icon 15 after it are omitted"
                    .into()
            }
            Self::Exile(frame) => format!("the exile icon {frame} is undecided and omitted"),
        }
    }
}

pub(super) fn frames(
    recorded: impl Iterator<Item = u32>,
    detail: Option<(&LandCombatDetailsRow, usize)>,
    own_flags: Option<u32>,
    unit: LandCombatMember<'_>,
    opponents: Option<&[LandCombatMember<'_>]>,
    content: Option<&LandDefines>,
    exile: [Option<bool>; 2],
) -> (Vec<u32>, Option<Omitted>) {
    let mut out: Vec<u32> = recorded
        .filter_map(|kind| RECORDED_KINDS.iter().position(|k| *k == kind))
        .map(|frame| frame as u32)
        .collect();
    let Some((detail, side)) = detail else {
        return (out, Some(Omitted::Details));
    };
    let Some(opponents) = opponents else {
        return (out, Some(Omitted::Opponent));
    };
    let Some(content) = content else {
        return (out, Some(Omitted::Defines));
    };
    let against: Option<Vec<_>> = opponents.iter().map(|opponent| opponent.values).collect();
    let (Some(values), Some(against)) = (unit.values, against) else {
        return (out, Some(Omitted::Values));
    };
    let Some(armour) = armour_frames(content, values, &against) else {
        return (out, Some(Omitted::ArmourTrap));
    };
    out.extend(armour.into_iter().flatten());
    let own = &detail.sides[side];
    if unit.commander != 0 && unit.commander != own.commander {
        out.push(12);
    }
    let [fuel, capacity] = values.fuel_inputs;
    if fuel_ratio([fuel, capacity, content.fuel_penalty_start_ratio]) < SCALE {
        out.push(16);
    }
    match engine_native_parts::csub_unit_definition::movement_air_defense_value(
        values.air_attack,
        content.air_superiority[0],
        content.air_superiority[1],
    ) {
        Ok(value) if value > 1000 => match own_flags {
            Some(flags) if flags & 0x4000 != 0 => out.push(13),
            Some(_) => (),
            None => return (out, Some(Omitted::SideFlags)),
        },
        Ok(_) => (),
        Err(cause) => return (out, Some(Omitted::AirDefense(cause))),
    }
    for (frame, shown) in [14, 15].into_iter().zip(exile) {
        match shown {
            Some(true) => out.push(frame),
            Some(false) => (),
            None => return (out, Some(Omitted::Exile(frame))),
        }
    }
    (out, None)
}

pub(super) fn omission_warnings(
    combat: u64,
    omitted: &BTreeMap<Omitted, usize>,
) -> impl Iterator<Item = String> + '_ {
    omitted.iter().map(move |(cause, entries)| {
        format!(
            "Land division icons: {entries} committed entries of combat {combat} end early: {}.",
            cause.reason()
        )
    })
}

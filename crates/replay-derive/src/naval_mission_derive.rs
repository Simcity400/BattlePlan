
use crate::rows::ModifierDefinitionRow;
pub use game_base::fixed5::power;
use engine_native_parts::modifier_definition::Operands;

const SCALE: i64 = 100_000;
const REFUSED: i64 = 0xffff_ffff;

fn divisible(numerator: i64) -> bool {
    (numerator as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd
}

fn fraction(numerator: i64, denominator: i64) -> i64 {
    if divisible(numerator) {
        numerator.wrapping_mul(SCALE).wrapping_div(denominator)
    } else {
        REFUSED
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Defines {
    pub convoy_defense_max_convoy_to_ship_ratio: i64,
    pub convoy_defense_max_region_to_taskforce_ratio: i64,
    pub coordination_effect_on_convoy_defense_efficiency: i64,
    pub convoy_raid_max_region_to_taskforce_ratio: i64,
    pub coordination_effect_on_convoy_raid_efficiency: i64,
    pub mission_efficiency_pow_factor: i64,
    pub convoy_escort_presence_warning_threshold: i64,
}

impl Defines {
    pub fn read<E>(
        mut fixed5: impl FnMut(&'static str, &'static str) -> Result<i64, E>,
    ) -> Result<Self, E> {
        let mut navy = |name| fixed5("NNavy", name);
        Ok(Self {
            convoy_defense_max_convoy_to_ship_ratio: navy(
                "CONVOY_DEFENSE_MAX_CONVOY_TO_SHIP_RATIO",
            )?,
            convoy_defense_max_region_to_taskforce_ratio: navy(
                "CONVOY_DEFENSE_MAX_REGION_TO_TASKFORCE_RATIO",
            )?,
            coordination_effect_on_convoy_defense_efficiency: navy(
                "COORDINATION_EFFECT_ON_CONVOY_DEFENSE_EFFICIENCY",
            )?,
            convoy_raid_max_region_to_taskforce_ratio: navy(
                "CONVOY_RAID_MAX_REGION_TO_TASKFORCE_RATIO",
            )?,
            coordination_effect_on_convoy_raid_efficiency: navy(
                "COORDINATION_EFFECT_ON_CONVOY_RAID_EFFICIENCY",
            )?,
            mission_efficiency_pow_factor: navy("MISSION_EFFICIENCY_POW_FACTOR")?,
            convoy_escort_presence_warning_threshold: fixed5(
                "NInterface",
                "CONVOY_ESCORT_PRESENCE_WARNING_THRESHOLD",
            )?,
        })
    }
}

pub fn effective(
    definition: &ModifierDefinitionRow,
    features: Option<u32>,
    raw: Option<i64>,
) -> Result<i64, &'static str> {
    let Some(raw) = raw else {
        return Ok(0);
    };
    let eligibility_flags = match (definition.feature_selector, definition.eligibility) {
        (0, _) | (_, 0) => 0,
        _ => features.ok_or("a feature-gated modifier needs the recorded DLC feature mask")?,
    };
    Ok(Operands {
        flags: definition.flags,
        selector: definition.feature_selector,
        eligibility_flags,
    }
    .effective(raw))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Location {
    pub terrain: i64,
    pub weather: i64,
    pub weather_reduction: i64,
    pub local: i64,
}

pub fn combined(
    country: i64,
    location: Option<Location>,
    leader: i64,
    headquarters: impl IntoIterator<Item = i64>,
) -> i64 {
    let mut value = country;
    if let Some(location) = location {
        value = value
            .wrapping_add(location.terrain)
            .wrapping_add(location.weather.wrapping_mul(location.weather_reduction) / SCALE)
            .wrapping_add(location.local);
    }
    let strongest = headquarters.into_iter().fold(0, i64::max);
    value.wrapping_add(leader).wrapping_add(strongest)
}

pub fn headquarters_sum(values: [i64; 4]) -> i64 {
    values
        .into_iter()
        .fold(0, |sum, value| sum.wrapping_add(value))
}

pub fn weather_reduction(modifier: i64) -> i64 {
    SCALE.wrapping_add(modifier).clamp(0, SCALE)
}

pub fn terrain_mean(classes: impl IntoIterator<Item = (i32, i64)>) -> i64 {
    let (mut count, mut sum) = (0_i32, 0_i64);
    for (ships, value) in classes {
        count = count.wrapping_add(ships);
        sum = sum.wrapping_add(i64::from(ships).wrapping_mul(value));
    }
    if count == 0 {
        0
    } else {
        fraction(sum, i64::from(count).wrapping_mul(SCALE))
    }
}

pub fn fuel_fraction(fuel: i64, requested: i64) -> i64 {
    if requested < 1 || !divisible(fuel) {
        SCALE
    } else {
        fraction(fuel, requested).clamp(0, SCALE)
    }
}

pub fn underway_bonus(numerator: i32, denominator: i32, modifier: i64, define: i64) -> i64 {
    let ratio = if denominator == 0 {
        SCALE
    } else {
        fraction(
            i64::from(numerator).wrapping_mul(SCALE),
            i64::from(denominator).wrapping_mul(SCALE),
        )
    }
    .clamp(-SCALE, SCALE);
    modifier
        .wrapping_add(SCALE)
        .wrapping_mul(define)
        .wrapping_div(SCALE)
        .wrapping_mul(ratio)
        .wrapping_div(SCALE)
}

pub fn mission_range(
    base: i64,
    additive: i64,
    factor: i64,
    fuel: i64,
    requested: i64,
    fuel_define: i64,
    underway: i64,
    distance_define: i64,
) -> i64 {
    let fuel = fuel_fraction(fuel, requested);
    let mut factor = factor;
    if fuel < SCALE {
        factor = factor.wrapping_add(
            SCALE
                .wrapping_sub(fuel)
                .wrapping_mul(fuel_define)
                .wrapping_div(SCALE),
        );
    }
    let scale = factor
        .wrapping_add(underway)
        .wrapping_add(SCALE)
        .max(10_000);
    let range = base
        .wrapping_add(additive)
        .wrapping_mul(scale)
        .wrapping_div(SCALE)
        .wrapping_mul(distance_define)
        .wrapping_div(SCALE);
    fraction(range, 200_000)
}

fn coordinated(coordination: i64, effect: i64, ratio: i64) -> i64 {
    (coordination.wrapping_mul(effect) / SCALE)
        .wrapping_add(SCALE)
        .wrapping_mul(ratio)
        / SCALE
}

pub fn escort_capacity(coordination: i64, defines: &Defines) -> i64 {
    coordinated(
        coordination,
        defines.coordination_effect_on_convoy_defense_efficiency,
        defines.convoy_defense_max_convoy_to_ship_ratio,
    )
}

pub fn escort_region_ratio(coordination: i64, defines: &Defines) -> i64 {
    coordinated(
        coordination,
        defines.coordination_effect_on_convoy_defense_efficiency,
        defines.convoy_defense_max_region_to_taskforce_ratio,
    )
}

pub fn raid_region_ratio(coordination: i64, defines: &Defines) -> i64 {
    coordinated(
        coordination,
        defines.coordination_effect_on_convoy_raid_efficiency,
        defines.convoy_raid_max_region_to_taskforce_ratio,
    )
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EscortShare {
    pub ships: u32,
    pub capacity: i64,
}

pub fn escort_efficiency(
    shares: impl IntoIterator<Item = EscortShare>,
    convoys: i32,
    escort: i64,
    region_ratio: i64,
    range: [i32; 2],
    defines: &Defines,
) -> Result<i64, &'static str> {
    let mut ships = 0_u32;
    let mut capacity = 0_i64;
    let mut count = 0_i32;
    for share in shares {
        ships = ships.wrapping_add(share.ships);
        capacity = capacity.wrapping_add(share.capacity);
        count = count.wrapping_add(1);
    }
    let forces = i64::from(count).wrapping_mul(SCALE);
    let average = if forces == 0 {
        0
    } else {
        fraction(capacity, forces)
    };
    let factor = escort.wrapping_add(SCALE);
    let covered = i64::from(ships as i32)
        .wrapping_mul(average)
        .wrapping_mul(factor)
        / SCALE;
    let convoys = i64::from(convoys).wrapping_mul(SCALE);
    let convoy = if convoys == 0 {
        0
    } else {
        fraction(covered, convoys).clamp(0, SCALE)
    };
    let region = (region_ratio.wrapping_mul(forces) / SCALE).wrapping_mul(factor) / SCALE;
    let span = i64::from(range[1].wrapping_sub(range[0])).wrapping_mul(SCALE);
    let coverage = if span == 0 {
        0
    } else {
        fraction(region, span).clamp(0, SCALE)
    };
    power(
        coverage.wrapping_mul(convoy) / SCALE,
        defines.mission_efficiency_pow_factor,
    )
}

pub fn raiding_efficiency(
    fleet: bool,
    range: [i32; 2],
    raiders: i32,
    region_ratio: i64,
    raiding_factor: i64,
    raiding: i64,
    defines: &Defines,
) -> Result<i64, &'static str> {
    let span = range[1].wrapping_sub(range[0]);
    if !fleet || span == 0 {
        return Ok(SCALE);
    }
    let strength = (i64::from(raiders)
        .wrapping_mul(SCALE)
        .wrapping_mul(region_ratio)
        / SCALE)
        .wrapping_mul(raiding_factor.wrapping_add(SCALE))
        / SCALE;
    let coverage = fraction(strength, i64::from(span).wrapping_mul(SCALE));
    let value = (raiding.wrapping_add(SCALE).wrapping_mul(coverage) / SCALE).clamp(0, SCALE);
    power(value, defines.mission_efficiency_pow_factor)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Registration {
    pub kind: u32,
    pub fleet: u64,
    pub convoys: i32,
}

pub fn escort_ledger(
    registrations: &[Registration],
    mut efficiency: impl FnMut(usize) -> Result<i64, &'static str>,
) -> Result<i64, &'static str> {
    if registrations.is_empty() {
        return Ok(-SCALE);
    }
    let mut best = -SCALE;
    let mut convoys = -1_i32;
    let mut fleets = std::collections::HashSet::new();
    for (index, registration) in registrations.iter().enumerate() {
        if registration.kind != 4 || !fleets.insert(registration.fleet) {
            continue;
        }
        best = best.max(efficiency(index)?);
        convoys = convoys.max(registration.convoys);
    }
    Ok(if best == -SCALE || convoys == -1 {
        -SCALE
    } else {
        best
    })
}

pub fn raiding_ledger(efficiencies: impl IntoIterator<Item = i64>) -> i64 {
    let mut sum = 0_u64;
    let mut count = 0_i32;
    for efficiency in efficiencies {
        sum = sum.wrapping_add(efficiency as u64);
        count = count.wrapping_add(1);
    }
    let count = i64::from(count).wrapping_mul(SCALE);
    if count == 0 {
        0
    } else if sum.wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd {
        (sum.wrapping_mul(SCALE as u64) as i64).wrapping_div(count)
    } else {
        REFUSED
    }
}

pub fn presence(tracked: bool, positive: i32, total: i32) -> i64 {
    if !tracked {
        return -SCALE;
    }
    let total = i64::from(total).wrapping_mul(SCALE);
    if total == 0 {
        SCALE
    } else if i64::from(positive).wrapping_mul(SCALE) < -0x7fff_ffff_ffff_fffe {
        REFUSED
    } else {
        i64::from(positive)
            .wrapping_mul(SCALE * SCALE)
            .wrapping_div(total)
    }
}

pub fn escort_shown(escort: i64, presence: i64) -> i64 {
    let presence = if presence == -SCALE { SCALE } else { presence };
    escort.wrapping_mul(presence) / SCALE
}

pub fn escort_alert(escort: i64, presence: i64, defines: &Defines) -> bool {
    (escort as u64) < SCALE as u64
        || (0..defines.convoy_escort_presence_warning_threshold).contains(&presence)
}

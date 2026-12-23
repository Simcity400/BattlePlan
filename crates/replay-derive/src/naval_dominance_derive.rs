use game_base::naval_supremacy::ShipPower;

const SCALE: i64 = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Defines {
    pub range_neutral: i64,
    pub speed_neutral: i64,
    pub carrier_size: i64,
    pub heavy_gun_attack: i64,
    pub strike_force_fraction: i64,
    pub strike_multiregion_decay: i64,
    pub naval_base: i64,
    pub air_base: i64,
    pub radar: i64,
}

impl Defines {
    pub fn read<E>(
        mut fixed: impl FnMut(&'static str, &'static str) -> Result<i64, E>,
    ) -> Result<Self, E> {
        Ok(Self {
            range_neutral: fixed("NNavy", "DOMINANCE_PER_SHIP_PER_RANGE_NEUTRAL")?.max(0),
            speed_neutral: fixed("NNavy", "DOMINANCE_PER_SHIP_PER_SPEED_NEUTRAL")?.max(0),
            carrier_size: fixed("NNavy", "DOMINANCE_PER_SHIP_PER_CARRIER_SIZE")?.max(0),
            heavy_gun_attack: fixed("NNavy", "DOMINANCE_PER_SHIP_PER_HEAVY_GUN_ATTACK")?.max(0),
            strike_force_fraction: fixed("NNavy", "NAVAL_DOMINANCE_STRIKE_FORCE_FRACTION")?,
            strike_multiregion_decay: fixed(
                "NNavy",
                "NAVAL_DOMINANCE_STRIKE_FORCE_MULTIREGION_DECAY",
            )?
            .clamp(0, SCALE),
            naval_base: fixed("NNavy", "NAVAL_BASE_DOMINANCE_FACTOR")?.max(0),
            air_base: fixed("NNavy", "AIR_BASE_DOMINANCE_FACTOR")?.max(0),
            radar: fixed("NNavy", "RADAR_DOMINANCE_FACTOR")?.max(0),
        })
    }
}

pub fn ship_power(raw: [i64; 5], defines: Defines) -> i64 {
    let Defines { range_neutral, speed_neutral, carrier_size, heavy_gun_attack, .. } = defines;
    ShipPower { range_neutral, speed_neutral, carrier_size, heavy_gun_attack }.of(raw)
}

pub fn strike_effect(power: i64, accessible_regions: i32, defines: Defines) -> i64 {
    let power = power.wrapping_mul(defines.strike_force_fraction) / SCALE;
    let decay = i64::from(accessible_regions.wrapping_sub(1))
        .wrapping_mul(SCALE)
        .wrapping_mul(defines.strike_multiregion_decay)
        / SCALE;
    SCALE.wrapping_sub(decay).wrapping_mul(power) / SCALE
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildingCounts {
    pub naval_base: i32,
    pub air_base: i32,
    pub radar: i32,
}

impl BuildingCounts {
    pub fn modifiers(self, defines: Defines) -> [i64; 3] {
        [
            i64::from(self.naval_base).wrapping_mul(defines.naval_base),
            i64::from(self.air_base).wrapping_mul(defines.air_base),
            i64::from(self.radar).wrapping_mul(defines.radar),
        ]
    }
}

pub fn building_factor(modifiers: [i64; 3]) -> i64 {
    let [naval, air, radar] = modifiers;
    naval.wrapping_add(SCALE).wrapping_mul(
        radar
            .wrapping_add(SCALE)
            .wrapping_mul(air.wrapping_add(SCALE).wrapping_mul(SCALE) / SCALE)
            / SCALE,
    ) / SCALE
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub patrol: i64,
    pub strike_multiplier: i64,
    pub enemy_raiding: i64,
    pub building_multiplier: i64,
    pub target: i64,
}

pub fn sources(
    patrol: i64,
    friendly_strike: i64,
    enemy_raiding: i64,
    enemy_strike: i64,
    building_multiplier: i64,
) -> Sources {
    let enemy_raiding = SCALE.wrapping_add(enemy_strike).wrapping_mul(enemy_raiding) / SCALE;
    let target = building_multiplier
        .wrapping_add(friendly_strike)
        .wrapping_mul(patrol)
        / SCALE;
    Sources {
        patrol,
        strike_multiplier: SCALE.wrapping_add(friendly_strike),
        enemy_raiding,
        building_multiplier,
        target: target.wrapping_sub(enemy_raiding).max(target),
    }
}

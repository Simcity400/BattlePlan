use crate::movement::unit::eta_ratio;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RailwayBuildingHealth {
    pub level: i16,
    pub healthy: i16,
    pub partial: Option<i64>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RailwayBuildingState {
    pub building: Option<RailwayBuildingHealth>,
}

fn exceptional(value: i64) -> bool {
    (value as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd
}

pub fn level_efficiency(level: i16, healthy: i16, partial: i64) -> Result<i64, &'static str> {
    if level == 0 {
        return Ok(0);
    }
    if level == healthy {
        return Ok(100_000);
    }
    let partial = if exceptional(partial) {
        0xffff_ffff
    } else {
        partial.wrapping_mul(100_000) / 10_000_000
    };
    eta_ratio(
        partial.wrapping_add(i64::from(healthy) * 100_000),
        i64::from(level) * 100_000,
    )
}

pub fn building_efficiency(health: RailwayBuildingHealth) -> Result<i64, &'static str> {
    let partial = if health.level != 0 && health.level != health.healthy {
        health
            .partial
            .ok_or("fresh railway partial health unavailable")?
    } else {
        0
    };
    level_efficiency(health.level, health.healthy, partial)
}

pub fn directed_percentage(
    cooldown: i32,
    edge_level: Option<i32>,
    health: Option<RailwayBuildingState>,
    maximum: i32,
) -> Result<i64, &'static str> {
    let weighted = match edge_level.filter(|_| cooldown <= 0) {
        None => 0,
        Some(level) => {
            let health = health.ok_or("fresh railway building health unavailable")?;
            let efficiency = match health.building {
                None => 0,
                Some(health) => building_efficiency(health)?,
            };
            i64::from(level).wrapping_mul(efficiency)
        }
    };
    let denominator = i64::from(maximum) * 100_000;
    if denominator == 0 {
        Ok(0)
    } else {
        eta_ratio(weighted, denominator)
    }
}

pub fn road_or_rail_speed(infrastructure: i64, railway: i64, defines: [i64; 4]) -> i64 {
    let [road_base, road_scale, rail_base, rail_scale] = defines;
    let road = road_base.wrapping_add(infrastructure.wrapping_mul(road_scale) / 100_000);
    let rail = rail_base.wrapping_add(railway.wrapping_mul(rail_scale) / 100_000);
    road.max(rail)
}

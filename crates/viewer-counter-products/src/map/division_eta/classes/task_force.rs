
use super::fresh_search::{Inputs, available};
use game_base::movement::unit::eta_ratio;
use content_reader_unit_path::unit_path::Fact;
use replay_data::{
    rows::FreshTaskForceCounterEta, rows::TaskForceMapMotionRow, rows::TaskForceRow,
};
use dashboard_text::table_access::TokenError;

const P: i64 = 100_000;

pub(super) const ADMISSION_UNRECORDED: &str = "task-force route admission inputs (owner navy range, theatres and nearest-base caches) are not recorded";

pub(super) fn derive(
    inputs: &Inputs<'_>,
    motion: &TaskForceMapMotionRow,
    ours: bool,
    source_region: impl Fn(u32) -> Fact<u32>,
) -> Fact<i64> {
    let naval = inputs.naval();
    let motion = naval.motion(motion.task_force)?;
    let force = naval.tf(motion.task_force)?;
    let route = stored_route(force, motion, ours)?;
    let profile = naval.fresh(force.id)?;
    remaining(inputs, force, motion, profile, route, source_region)
}

fn stored_route<'m>(
    force: &TaskForceRow,
    motion: &'m TaskForceMapMotionRow,
    ours: bool,
) -> Fact<&'m [u32]> {
    if force.route_count <= 0 {
        return Err("task force has no ordinary route".into());
    }
    if !ours {
        return motion
            .path
            .get(..1)
            .ok_or_else(|| "task force next province is not recorded".into());
    }
    if motion.path.len() != force.route_count as usize {
        return Err("task force destination route is incomplete".into());
    }
    Ok(&motion.path)
}

fn speed(
    inputs: &Inputs<'_>,
    force: &TaskForceRow,
    fresh: &FreshTaskForceCounterEta,
    region: u32,
) -> Fact<i64> {
    replay_derive::fixed_layout::validate_recording(
        inputs.frame(),
        replay_derive::fixed_layout::Family {
            keys: &[
                engine_executable::modifier_keys::NAVAL_SPEED_FACTOR,
                engine_executable::modifier_keys::NAVY_WEATHER_PENALTY,
            ],
            ..replay_derive::fixed_layout::TASK_FORCE_COUNTER_ETA
        },
    )?;
    let base = fresh
        .base_speed
        .ok_or("fresh naval ETA base speed was refused")?;
    let modifier = fresh
        .speed_modifier
        .ok_or("fresh naval ETA common speed modifier was refused")?;
    let selector = fresh
        .terrain_class
        .ok_or("fresh naval ETA terrain class selector was refused")?;
    let terrain = available(&inputs.content.task_force_terrain)?;
    let naval = inputs.naval();
    let adjustment = |token| {
        terrain.movement(region, || {
            match naval.tokens()?.name(token) {
                Ok(name) => Ok(Some(name)),
                Err(TokenError::Rejected | TokenError::Absent(_)) => Ok(None),
                Err(error) => Err(error.to_string()),
            }
        })
    };
    let adjustment = if selector >= 0 {
        adjustment(selector as u32)?
    } else {
        let ships = naval.ships(force.id)?;
        let count = i32::try_from(ships.len())
            .map_err(|_| "fresh naval ETA ship count exceeds the native signed representation")?;
        let sum = ships.iter().try_fold(0_i64, |sum, ship| {
            Ok::<_, String>(sum.wrapping_add(adjustment(ship.class_id as u32)?))
        })?;
        class_mean(sum, count)
    };
    Ok(evaluate_speed(
        base,
        modifier,
        adjustment,
        inputs.content.defines.transport_scale,
    ))
}

fn class_mean(sum: i64, count: i32) -> i64 {
    if count == 0 {
        return 0;
    }
    if (sum as u64).wrapping_add(0x7fff_ffff_ffff_fffe) >= 0xffff_ffff_ffff_fffd {
        return 0xffff_ffff;
    }
    sum.wrapping_mul(P) / (i64::from(count) * P)
}

fn evaluate_speed(base: i64, modifier: i64, terrain: i64, outer: i64) -> i64 {
    let factor = P.wrapping_add(modifier).wrapping_add(terrain).max(10_000);
    (base.wrapping_mul(factor) / P).wrapping_mul(outer) / P
}

fn remaining(
    inputs: &Inputs<'_>,
    force: &TaskForceRow,
    motion: &TaskForceMapMotionRow,
    fresh: &FreshTaskForceCounterEta,
    route: &[u32],
    source_region: impl Fn(u32) -> Fact<u32>,
) -> Fact<i64> {
    if route.is_empty() {
        return Ok(0);
    }
    let mut from = force.province;
    let mut duration = 0_i64;
    let mut actual_speed = None;
    for &to in route {
        if to == 0 {
            return Err("fresh naval ETA route contains a null province".into());
        }
        if from == to {
            continue;
        }
        let distance =
            inputs.content.map.distance(from, to).ok_or_else(|| {
                format!("fresh naval ETA edge {from}->{to} distance is unavailable")
            })?;
        let speed = speed(inputs, force, fresh, source_region(from)?)?;
        if speed == 0 {
            return Ok(0);
        }
        if from == force.province && actual_speed.is_none() {
            actual_speed = Some(speed);
        }
        duration = duration.wrapping_add(eta_ratio(distance, speed).map_err(str::to_owned)?);
        from = to;
    }
    if !route.is_empty() && route.first() == motion.path.first() {
        let numerator = motion
            .movement_numerator
            .require("TaskForceMapMotion.movement_numerator")?
            .ok_or("fresh naval ETA movement numerator was refused")?;
        let actual_speed = match actual_speed {
            Some(speed) => speed,
            None => speed(inputs, force, fresh, source_region(force.province)?)?,
        };
        duration =
            duration.wrapping_sub(eta_ratio(numerator, actual_speed).map_err(str::to_owned)?);
    }
    Ok(duration)
}

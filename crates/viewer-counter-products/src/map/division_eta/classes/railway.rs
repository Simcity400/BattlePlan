
use super::fresh_search::Inputs;
use game_base::movement::{army::MovementSpeedInputs, unit::eta_ratio};
use content_reader_unit_path::{unit_path::CounterRequest, unit_path::Fact, unit_path::MoveWorld};
use replay_data::{rows::FreshRailwayCounterEta, rows::RailwayGunCounterInputRow, rows::tables};
use viewer_unit_reads::movement_reads::Moves;

const NOT_RECORDED: &str = "fresh railway ETA sea-leg transport speed is not recorded for the leg's region: capture records only the regions the owner's guns stand in or route through";

fn transport(inputs: &Inputs<'_>, owner: u32, region: u32) -> Fact<i64> {
    let rows = inputs
        .frame()
        .complete::<tables::OwnerTransportSpeeds>()
        .map_err(|error| format!("fresh railway ETA sea-crossing speed: {error}"))?;
    let index = rows
        .binary_search_by_key(&(owner, region), |row| (row.owner, row.region))
        .map_err(|_| NOT_RECORDED.to_owned())?;
    rows[index]
        .speed
        .ok_or_else(|| "fresh railway ETA sea-leg transport speed was refused at capture (collector status railway_gun_owner_transport)".to_owned())
}

pub(super) fn derive(
    inputs: &Inputs<'_>,
    moves: &Moves<'_, '_>,
    gun: &RailwayGunCounterInputRow,
    ours: bool,
    local_option: bool,
) -> Fact<i64> {
    let gun = inputs.railway(gun.gun)?;
    let endpoint = target(gun, ours)?;
    derive_to(inputs, moves, gun.gun, endpoint, local_option).and_then(|preview| preview.duration)
}

pub(super) fn derive_to(
    inputs: &Inputs<'_>,
    moves: &Moves<'_, '_>,
    handle: u64,
    target: u32,
    local_option: bool,
) -> Fact<super::CounterPreview> {
    let gun = inputs.railway(handle)?;
    inputs.route_identities()?;
    let route = moves.railway_counter_route(
        gun,
        target,
        CounterRequest {
            strategic: gun.strategic_redeployment != 0,
            local_option,
            ..Default::default()
        },
    )?;
    let duration = if route.is_empty() {
        Ok(0)
    } else {
        fresh(gun, inputs.hour).and_then(|fresh| {
            remaining(inputs, gun, fresh, &route, |from| {
                moves.strategic_region(from).ok_or_else(|| {
                    format!("fresh railway ETA source {from} has no strategic region")
                })
            })
        })
    };
    Ok(super::CounterPreview { duration, route })
}

fn target(gun: &RailwayGunCounterInputRow, ours: bool) -> Fact<u32> {
    if ours {
        gun.ordinary_path.last()
    } else {
        gun.ordinary_path.first()
    }
    .copied()
    .filter(|&id| id != 0)
    .ok_or_else(|| "fresh railway ETA ordinary route endpoint is unavailable".into())
}

fn fresh(gun: &RailwayGunCounterInputRow, hour: i32) -> Fact<&FreshRailwayCounterEta> {
    let fresh = gun
        .fresh
        .require("RailwayGunCounterInputs.fresh")?
        .as_ref()
        .ok_or("fresh railway ETA inputs were refused")?;
    if !fresh.sample_hour.fresh_at(hour) {
        return Err(format!(
            "fresh railway ETA inputs sampled at {}, frame is {hour}",
            fresh.sample_hour
        ));
    }
    Ok(fresh)
}

fn remaining(
    inputs: &Inputs<'_>,
    gun: &RailwayGunCounterInputRow,
    fresh: &FreshRailwayCounterEta,
    route: &[u32],
    source_region: impl Fn(u32) -> Fact<u32>,
) -> Fact<i64> {
    if route.is_empty() {
        return Ok(0);
    }
    let map = &inputs.content.map;
    let defines = &inputs.content.defines;
    let terrain = |id| {
        map.terrain(id)
            .ok_or_else(|| format!("fresh railway ETA province {id} has no content terrain"))
    };
    let mut from = gun.province;
    let mut duration = 0_i64;
    for &to in route {
        if to == 0 {
            return Err("fresh railway ETA searched route contains a null province".into());
        }
        if from == to {
            continue;
        }
        let source = terrain(from)?;
        let target = terrain(to)?;
        let distance = if source.flags & 3 == 0 && target.flags & 1 != 0 {
            defines.embark_distance
        } else {
            map.distance(from, to).ok_or_else(|| {
                format!("fresh railway ETA edge {from}->{to} distance is unavailable")
            })?
        };
        let speed = if gun.naval_transfer != 0 || source.flags & 1 == 0 || target.flags & 1 == 0 {
            MovementSpeedInputs::Scaled {
                speed: transport(inputs, gun.logical_owner, source_region(from)?)?,
                scale: defines.transport_scale,
            }
            .evaluate()
        } else {
            let maximum = fresh
                .maximum_speed
                .ok_or("fresh railway ETA equipment maximum speed was refused")?;
            let percentage = inputs.directed_rail_percentage(from, to)?;
            let rail = inputs.content.rail.as_ref().map_err(Clone::clone)?;
            let bonus = MovementSpeedInputs::Scaled {
                speed: percentage,
                scale: rail.speed[3],
            }
            .evaluate();
            let scaled = MovementSpeedInputs::Scaled {
                speed: maximum.wrapping_add(bonus),
                scale: defines.outer_scale,
            }
            .evaluate();
            MovementSpeedInputs::Scaled {
                speed: scaled,
                scale: fresh
                    .land_supply_factor
                    .ok_or("fresh railway ETA land supply factor was refused")?,
            }
            .evaluate()
        };
        if speed == 0 {
            return Ok(0);
        }
        duration = duration.wrapping_add(eta_ratio(distance, speed).map_err(str::to_owned)?);
        from = to;
    }
    if route.first() == gun.ordinary_path.first() {
        let actual = gun
            .eta
            .require("RailwayGunCounterInputs.eta")?
            .as_ref()
            .ok_or("fresh railway ETA actual first-edge inputs were refused")?;
        Ok(duration.wrapping_sub(
            eta_ratio(actual.numerator, actual.current_speed).map_err(str::to_owned)?,
        ))
    } else {
        Ok(duration)
    }
}

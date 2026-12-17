
use super::{Arg, Class, Context, Localisation, Tooltip, Unit, line, localise, refuse};
use crate::map::division_eta::{CounterPreview, CounterQueries, CounterUnit};
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;

pub(super) struct SelectionTravel {
    pub(super) hours: Result<i32, String>,
    pub(super) route: Result<Vec<u32>, String>,
}

pub(super) fn source(frame: &DecodedFrame, unit: Unit) -> Result<Option<u32>, String> {
    let province = match unit {
        Unit::Division(handle) => {
            let rows = frame
                .complete::<tables::Divisions>()
                .map_err(|e| e.to_string())?;
            let index = rows
                .binary_search_by_key(&handle, |row| row.id)
                .map_err(|_| format!("Divisions member {handle} is absent"))?;
            rows[index].province
        }
        Unit::TaskForce(handle) => {
            let rows = frame
                .complete::<tables::TaskForces>()
                .map_err(|e| e.to_string())?;
            let index = rows
                .binary_search_by_key(&handle, |row| row.id)
                .map_err(|_| format!("TaskForces member {handle} is absent"))?;
            rows[index].province
        }
        Unit::RailwayGun(handle) => {
            let rows = frame
                .complete::<tables::RailwayGunCounterInputs>()
                .map_err(|e| e.to_string())?;
            let index = rows
                .binary_search_by_key(&handle, |row| row.gun)
                .map_err(|_| format!("RailwayGunCounterInputs member {handle} is absent"))?;
            rows[index].province
        }
    };
    Ok((province != 0).then_some(province))
}

fn matches_class(class: Class, unit: Unit) -> bool {
    matches!(
        (class, unit),
        (Class::Army, Unit::Division(_)) | (Class::Railway, Unit::RailwayGun(_))
    )
}

fn counter_unit(unit: Unit) -> CounterUnit {
    match unit {
        Unit::Division(handle) => CounterUnit::Division(handle),
        Unit::TaskForce(handle) => CounterUnit::TaskForce(handle),
        Unit::RailwayGun(handle) => CounterUnit::Railway(handle),
    }
}

fn selection_travel(
    class: Class,
    selected: &[Unit],
    mut source: impl FnMut(Unit) -> Result<Option<u32>, String>,
    mut land: impl FnMut(u32) -> Result<bool, String>,
    mut query: impl FnMut(Unit) -> Result<CounterPreview, String>,
) -> SelectionTravel {
    let mut matching = selected
        .iter()
        .copied()
        .filter(|unit| matches_class(class, *unit));
    let mut result = SelectionTravel {
        hours: Ok(-1),
        route: Ok(Vec::new()),
    };
    let Some(first) = matching.next() else {
        return result;
    };
    let first_land = source(first).and_then(|source| match source {
        Some(province) => land(province),
        None => Ok(false),
    });
    match first_land {
        Ok(true) => match query(first) {
            Ok(preview) => {
                result.route = Ok(preview.route);
                result.hours = preview
                    .duration
                    .map(|duration| game_base::movement::unit::eta_hours(duration) as i32);
            }
            Err(reason) => {
                result.route = Err(reason.clone());
                result.hours = Err(reason);
            }
        },
        Ok(false) => {}
        Err(reason) => {
            result.route = Err(reason.clone());
            result.hours = Err(reason);
        }
    }
    if matching.next().is_some() {
        result.hours = fallback_hours(selected, &mut source, &mut query);
    }
    result
}

fn fallback_hours(
    selected: &[Unit],
    source: &mut impl FnMut(Unit) -> Result<Option<u32>, String>,
    query: &mut impl FnMut(Unit) -> Result<CounterPreview, String>,
) -> Result<i32, String> {
    let mut sources = [0_u32; 12];
    let mut occupied = 0;
    let mut best = None;
    let mut unavailable = None;
    for &unit in selected {
        let Some(province) = source(unit)? else {
            continue;
        };
        if sources[..occupied].contains(&province) {
            continue;
        }
        sources[occupied] = province;
        occupied += 1;
        match query(unit)
            .and_then(|preview| preview.duration)
            .map(|duration| game_base::movement::unit::eta_hours(duration) as i32)
        {
            Ok(1) => return Ok(1),
            Ok(hours) if hours > 0 => best = Some(best.map_or(hours, |old: i32| old.min(hours))),
            Ok(_) => {}
            Err(reason) if unavailable.is_none() => unavailable = Some(reason),
            Err(_) => {}
        }
        if occupied == sources.len() {
            break;
        }
    }
    if let Some(reason) = unavailable {
        return Err(reason);
    }
    Ok(best.unwrap_or(-1))
}

pub(super) fn build(
    context: &Context<'_>,
    class: Class,
    selected: &[Unit],
    queries: &CounterQueries<'_>,
) -> SelectionTravel {
    selection_travel(
        class,
        selected,
        |unit| source(context.frame, unit),
        |province| {
            let movement = context
                .content
                .movement
                .as_deref()
                .ok_or("prospective source terrain content is unavailable")?;
            movement
                .map
                .terrain(province)
                .map(|terrain| terrain.flags & 1 != 0)
                .ok_or_else(|| format!("prospective source terrain {province} is unavailable"))
        },
        |unit| queries.preview(counter_unit(unit), context.province.id, false),
    )
}

fn sentence(loc: &Localisation, class: Class, hours: i32) -> Result<String, String> {
    let singular = localise(
        loc,
        match class {
            Class::Army => "DIVISION",
            Class::Railway => "RAILWAY_GUN",
        },
        &[],
    )?;
    let days = hours / 24;
    if days == 0 {
        localise(
            loc,
            "PROVINCE_UNIT_MOVE_HOURS",
            &[
                ("UNIT_TYPE", Arg::Text(&singular)),
                ("HOURS", Arg::Int32(hours)),
            ],
        )
    } else {
        localise(
            loc,
            "PROVINCE_UNIT_MOVE_DAYS_HOURS",
            &[
                ("UNIT_TYPE", Arg::Text(&singular)),
                ("DAYS", Arg::Int32(days)),
                ("HOURS", Arg::Int32(hours % 24)),
            ],
        )
    }
}

pub(super) fn append(
    out: &mut Tooltip,
    loc: &Localisation,
    class: Class,
    travel: &SelectionTravel,
) {
    match &travel.hours {
        Ok(hours) if *hours > 0 => line(out, "travel", 1, sentence(loc, class, *hours)),
        Err(reason) => refuse(out, "travel", reason.clone()),
        Ok(_) => {}
    }
}

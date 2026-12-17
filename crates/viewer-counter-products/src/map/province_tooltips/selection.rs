mod movement;
mod travel;

use super::{Arg, Context, Localisation, Tooltip, localise, units};
use replay_data::{rows::Recorded, rows::tables};
use replay_frame::frame::DecodedFrame;
use crate::map::division_eta::CounterQueries;
use viewer_runtime::unit_handle::Unit;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Army,
    Railway,
}

impl Class {
    fn plural(self) -> &'static str {
        match self {
            Self::Army => "DIVISION_PLURAL",
            Self::Railway => "RAILWAY_GUN_PLURAL",
        }
    }
}

fn gather(selected: &[Unit]) -> Option<(Class, Vec<u64>)> {
    let class = match selected.first()? {
        Unit::Division(_) => Class::Army,
        Unit::RailwayGun(_) => Class::Railway,
        Unit::TaskForce(_) => return None,
    };
    let members = selected
        .iter()
        .filter_map(|unit| match (class, unit) {
            (Class::Army, Unit::Division(handle)) | (Class::Railway, Unit::RailwayGun(handle)) => {
                Some(*handle)
            }
            _ => None,
        })
        .collect();
    Some((class, members))
}

pub(super) fn refuse(out: &mut Tooltip, name: &str, reason: String) {
    *out.refused
        .entry(format!("province selected {name}: {reason}"))
        .or_default() += 1;
}

pub(super) fn line(out: &mut Tooltip, name: &str, indent: usize, value: Result<String, String>) {
    match value {
        Ok(value) => {
            if !out.title.is_empty() && !out.title.ends_with('\n') {
                out.title.push('\n');
            }
            out.title.extend(std::iter::repeat_n(' ', indent * 4));
            out.title.push_str(&value);
        }
        Err(reason) => refuse(out, name, reason),
    }
}

fn count_text(loc: &Localisation, class: Class, key: &str, count: i32) -> Result<String, String> {
    let plural = localise(loc, class.plural(), &[])?;
    localise(
        loc,
        key,
        &[
            ("UNIT_TYPE_PLURAL", Arg::Text(&plural)),
            ("NUM", Arg::Int32(count)),
        ],
    )
}

fn add_count(count: &mut Result<i32, String>, present: Result<bool, String>) {
    match present {
        Ok(true) => {
            if let Ok(value) = count {
                *count = value
                    .checked_add(1)
                    .ok_or_else(|| "selected count exceeds i32".into());
            }
        }
        Ok(false) => {}
        Err(reason) if count.is_ok() => *count = Err(reason),
        Err(_) => {}
    }
}

fn border_presence(frame: &DecodedFrame, handle: u64) -> Result<bool, String> {
    let divisions = frame
        .complete::<tables::Divisions>()
        .map_err(|e| e.to_string())?;
    let index = divisions
        .binary_search_by_key(&handle, |row| row.id)
        .map_err(|_| format!("Divisions member {handle} is absent"))?;
    let group = divisions[index].orders_group;
    if group == 0 {
        return Ok(false);
    }
    let groups = frame
        .complete::<tables::OrdersGroupCounterInputs>()
        .map_err(|e| e.to_string())?;
    let index = groups
        .binary_search_by_key(&group, |row| row.group)
        .map_err(|_| format!("OrdersGroupCounterInputs group {group} is absent"))?;
    let present = groups[index]
        .border_war_presence
        .require("OrdersGroupCounterInputs.border_war_presence")?
        .ok_or("OrdersGroupCounterInputs.border_war_presence was unreadable when recorded")?;
    Ok(present != 0)
}

fn border(out: &mut Tooltip, frame: &DecodedFrame, members: &[u64], loc: &Localisation) {
    let mut count = Ok(0);
    let mut positive = false;
    for &handle in members {
        let present = border_presence(frame, handle);
        positive |= present.as_ref().is_ok_and(|present| *present);
        add_count(&mut count, present);
    }
    match &count {
        Ok(count) if *count > 0 => line(
            out,
            "border-war count",
            1,
            localise(
                loc,
                "SOME_UNITS_IN_BORDER_WAR",
                &[("NUM", Arg::Int32(*count))],
            ),
        ),
        Err(reason) => refuse(out, "border-war count", reason.clone()),
        Ok(_) => {}
    }
    if positive {
        line(
            out,
            "border-war description",
            1,
            localise(loc, "SOME_UNITS_IN_BORDER_WAR_DESC", &[]),
        );
    } else if let Err(reason) = count {
        refuse(out, "border-war description", reason);
    }
}

fn status(
    frame: &DecodedFrame,
    class: Class,
    handle: u64,
) -> Result<(u8, &Recorded<Option<u8>>, &'static str), String> {
    match class {
        Class::Army => {
            let rows = frame
                .complete::<tables::DivisionMovement>()
                .map_err(|e| e.to_string())?;
            let index = rows
                .binary_search_by_key(&handle, |row| row.division)
                .map_err(|_| format!("DivisionMovement member {handle} is absent"))?;
            Ok((
                rows[index].retreat,
                &rows[index].withdrawal,
                "DivisionMovement.withdrawal",
            ))
        }
        Class::Railway => {
            let rows = frame
                .complete::<tables::RailwayGunCounterInputs>()
                .map_err(|e| e.to_string())?;
            let index = rows
                .binary_search_by_key(&handle, |row| row.gun)
                .map_err(|_| format!("RailwayGunCounterInputs member {handle} is absent"))?;
            Ok((
                rows[index].retreat,
                &rows[index].withdrawal,
                "RailwayGunCounterInputs.withdrawal",
            ))
        }
    }
}

fn statuses(
    out: &mut Tooltip,
    frame: &DecodedFrame,
    class: Class,
    members: &[u64],
    loc: &Localisation,
) {
    let mut retreat = Ok(0);
    let mut withdrawal = Ok(0);
    for &handle in members {
        match status(frame, class, handle) {
            Ok((byte, _, _)) if byte != 0 => add_count(&mut retreat, Ok(true)),
            Ok((_, byte, field)) => {
                let present = byte
                    .require(field)
                    .and_then(|byte| {
                        byte.ok_or_else(|| format!("{field} was unreadable when recorded"))
                    })
                    .map(|byte| byte != 0);
                add_count(&mut withdrawal, present);
            }
            Err(reason) => {
                add_count(&mut retreat, Err(reason.clone()));
                add_count(&mut withdrawal, Err(reason));
            }
        }
    }
    for (name, key, count) in [
        ("retreat count", "PROV_TOOLTIP_DIVS_RETREATING", retreat),
        (
            "withdrawal count",
            "PROV_TOOLTIP_DIVS_WITHDRAWING",
            withdrawal,
        ),
    ] {
        match count {
            Ok(count) if count > 0 => line(out, name, 1, count_text(loc, class, key, count)),
            Err(reason) => refuse(out, name, reason),
            Ok(_) => {}
        }
    }
}

fn location(frame: &DecodedFrame, class: Class, handle: u64) -> Result<u32, String> {
    travel::source(
        frame,
        match class {
            Class::Army => Unit::Division(handle),
            Class::Railway => Unit::RailwayGun(handle),
        },
    )
    .map(|province| province.unwrap_or(0))
}

fn preview_gaps(
    out: &mut Tooltip,
    frame: &DecodedFrame,
    class: Class,
    members: &[u64],
    target: u32,
    travel: &travel::SelectionTravel,
) {
    if class == Class::Railway {
        return;
    }
    let locations: Vec<_> = members
        .iter()
        .map(|&handle| location(frame, class, handle))
        .collect();
    let at_target = locations
        .iter()
        .any(|source| source.as_ref().is_ok_and(|source| *source == target));
    let positive = travel.hours.as_ref().is_ok_and(|hours| *hours > 0);
    if !at_target && !positive {
        if !travel.route.as_ref().is_ok_and(|route| !route.is_empty()) {
            let notice = match class {
                Class::Army => "no-time notice",
                Class::Railway => "no-railway notice",
            };
            refuse(
                out,
                notice,
                "prospective rejection/route gate is unavailable".into(),
            );
        }
        if class == Class::Army {
            refuse(
                out,
                "neutral-attack notice",
                "prospective travel/relation gate is unavailable".into(),
            );
        }
    }
}

struct RailwaySecondGate<'a> {
    travel: &'a travel::SelectionTravel,
    rejection: &'a Result<bool, String>,
}

fn railway_second(
    out: &mut Tooltip,
    members: &[u64],
    target: u32,
    gate: RailwaySecondGate<'_>,
    loc: &Localisation,
    mut source: impl FnMut(u64) -> Result<u32, String>,
    query: impl FnOnce() -> Result<content_reader_unit_path::unit_path::selected_transport::Outputs, String>,
) {
    let RailwaySecondGate { travel, rejection } = gate;
    let needed = (|| {
        if *rejection.as_ref().map_err(Clone::clone)? {
            return Ok(false);
        }
        if *travel.hours.as_ref().map_err(Clone::clone)? > 0
            || !travel.route.as_ref().map_err(Clone::clone)?.is_empty()
        {
            return Ok(false);
        }
        for &handle in members {
            if source(handle)? == target {
                return Ok(false);
            }
        }
        Ok::<_, String>(true)
    })();
    match needed {
        Ok(false) => {}
        Err(reason) => refuse(out, "railway second transport gate", reason),
        Ok(true) => {
            line(
                out,
                "no-railway notice",
                1,
                localise(loc, "PROVINCE_UNIT_MOVE_NO_RAILWAY", &[]),
            );
            match query() {
                Ok(outputs) => {
                    let mut bytes = std::mem::take(&mut out.title).into_bytes();
                    content_reader_unit_path::unit_path::selected_transport::append_railway_second(
                        &mut bytes, &outputs,
                    );
                    out.title =
                        String::from_utf8(bytes).expect("transport localisation preserves UTF-8");
                }
                Err(reason) => refuse(out, "railway second transport", reason),
            }
        }
    }
}

pub(super) fn build(context: &Context<'_>, selected: &[Unit], nato: bool) -> Tooltip {
    let mut out = Tooltip::default();
    let Some((class, members)) = gather(selected) else {
        return out;
    };
    let loc = &context.content.localisation;
    let header = localise(loc, "PROV_TOOLTIP_SELECTION", &[])
        .and_then(|header| localise(loc, "HEADER", &[("KEY", Arg::Text(&header))]));
    line(&mut out, "header", 0, header);
    let count = i32::try_from(members.len())
        .map_err(|_| "selected count exceeds i32".into())
        .and_then(|count| count_text(loc, class, "PROV_TOOLTIP_SELECTION_NUM_DIVS", count));
    line(&mut out, "count", 1, count);
    if class == Class::Army {
        let canonical = |raw| context.links.get(&raw).copied();
        let composition = context
            .content
            .province_hover
            .units
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|content| {
                let prepared =
                    units::prepare_members(context.frame, &members, &canonical, context.vision)?;
                units::summary_prepared(
                    content,
                    context.frame,
                    &prepared,
                    &canonical,
                    context.vision,
                    loc,
                    nato,
                )
            });
        match composition {
            Ok(value) if !value.is_empty() => line(
                &mut out,
                "composition",
                1,
                Ok(format!("\u{11}Y{value}\u{11}! \n")),
            ),
            Err(reason) => refuse(&mut out, "composition", reason),
            Ok(_) => {}
        }
    }
    let queries = CounterQueries::new(context.content, context.reads, context.frame);
    let travel = travel::build(context, class, selected, &queries);
    travel::append(&mut out, loc, class, &travel);
    if class == Class::Army {
        border(&mut out, context.frame, &members, loc);
    }
    preview_gaps(
        &mut out,
        context.frame,
        class,
        &members,
        context.province.id,
        &travel,
    );
    match queries.selected_transport_message(selected, context.province.id) {
        Ok(outputs) => {
            let mut bytes = std::mem::take(&mut out.title).into_bytes();
            content_reader_unit_path::unit_path::selected_transport::append_first(&mut bytes, &outputs);
            out.title = String::from_utf8(bytes).expect("transport localisation preserves UTF-8");
        }
        Err(reason) => refuse(&mut out, "transport", reason),
    }
    let rejection = movement::append(&mut out, class, &members, context.province.id, &queries);
    if class == Class::Railway {
        railway_second(
            &mut out,
            &members,
            context.province.id,
            RailwaySecondGate {
                travel: &travel,
                rejection: &rejection,
            },
            loc,
            |handle| location(context.frame, Class::Railway, handle),
            || queries.selected_transport_message(selected, context.province.id),
        );
    }
    statuses_then_attack(&mut out, context.frame, class, &members, loc, |out| {
        super::selected_attack::append(out, context, &members, &travel.route, &queries);
    });
    out
}

fn statuses_then_attack(
    out: &mut Tooltip,
    frame: &DecodedFrame,
    class: Class,
    members: &[u64],
    loc: &Localisation,
    attack: impl FnOnce(&mut Tooltip),
) {
    statuses(out, frame, class, members, loc);
    if class == Class::Army {
        attack(out);
    }
}

pub(super) fn append(out: &mut Tooltip, selected: Tooltip, loc: &Localisation) {
    for (name, count) in selected.refused {
        *out.refused.entry(name).or_default() += count;
    }
    if out.title.is_empty() || selected.title.is_empty() {
        return;
    }
    match localise(loc, "SEPARATION_LINE", &[]) {
        Ok(separator) => {
            if !out.title.trim_end_matches(' ').ends_with('\n') {
                out.title.push('\n');
            }
            out.title.push_str(&separator);
            out.title.push_str(&selected.title);
        }
        Err(reason) => refuse(out, "separator", reason),
    }
}

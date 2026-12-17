
use super::*;
use viewer_unit_reads::{counter_action, railway_gun_counter};
use viewer_native_gui::counter_hovers::land::CounterControl;

pub(super) fn specific(context: &Context<'_>, input: &CounterHover) -> Option<Tooltip> {
    if input.coarse {
        return None;
    }
    let mut out = Tooltip::default();
    match input.control {
        CounterControl::Ability { country, ordinal } => {
            super::ability::append(context, input, country, ordinal, &mut out);
        }
        CounterControl::DefendingArea => super::append(
            &mut out,
            context,
            false,
            "defending area",
            localise(context.loc, "UNITS_DEFENDING_AREA", &[]),
        ),
        CounterControl::Action => {
            super::append(&mut out, context, false, "actions", actions(context, input))
        }
        CounterControl::Attrition if input.ours => {
            if input.members.len() == 1 {
                super::attrition::append(context, input.members[0], &mut out);
            } else {
                super::append(
                    &mut out,
                    context,
                    false,
                    "attrition",
                    stack_attrition(context, input),
                );
            }
        }
        CounterControl::DigIn => {
            super::append(&mut out, context, false, "dig in", dig_in(context, input))
        }
        CounterControl::NoOrders => no_orders(context, input, &mut out),
        CounterControl::LeaderEnroute if !input.railway_gun => {
            match leader_enroute_eligible(context, input) {
                Ok(false) => return None,
                Ok(true) => super::append(
                    &mut out,
                    context,
                    false,
                    "leader withdrawing",
                    leader_enroute(context, input),
                ),
                Err(reason) => {
                    refuse(&mut out, "leader withdrawing", reason);
                    if input.authored.is_some() {
                        refuse(
                            &mut out,
                            "authored tooltip dispatch",
                            "leader withdrawing operands are unavailable, so the native handled result is unknown",
                        );
                    }
                }
            }
        }
        _ => return None,
    }
    Some(out)
}

fn dig_in(context: &Context<'_>, input: &CounterHover) -> Result<String, String> {
    let define = || {
        context
            .dig_in_factor
            .as_ref()
            .copied()
            .map_err(Clone::clone)
    };
    let factor = |status: &DivisionStatusRow| {
        status
            .dig_in_factor
            .require("DivisionStatus.dig_in_factor")?
            .ok_or_else(|| "DivisionStatus.dig_in_factor was unreadable when recorded".to_owned())
    };
    if input.members.len() == 1 {
        let status = context.status(input.members[0])?;
        let factor = factor(status)?;
        let define = define()?;
        let bonus =
            |value: i64| (value.wrapping_mul(define) / 100_000).wrapping_mul(factor) / 100_000;
        return localise(
            context.loc,
            "DIG_IN_UNIT",
            &[
                ("DIG", Arg::Fixed5(bonus(status.entrenchment))),
                ("MAX", Arg::Fixed5(bonus(status.entrenchment_cap))),
            ],
        );
    }
    let divisions = context
        .frame
        .complete::<tables::Divisions>()
        .map_err(|error| error.to_string())?;
    let mut values = Vec::with_capacity(input.members.len());
    for &id in input.members.iter() {
        if divisions.binary_search_by_key(&id, |row| row.id).is_err() {
            values.push(0);
            continue;
        }
        let status = context.status(id)?;
        values.push(if status.entrenchment > 0 {
            (status.entrenchment.wrapping_mul(factor(status)?) / 100_000).wrapping_mul(define()?)
                / 100_000
        } else {
            0
        });
    }
    let value = counter_inputs::member_mean(values).unwrap_or(0xffff_ffff);
    localise(context.loc, "DIG_IN_AVG", &[("DIG", Arg::Fixed5(value))])
}

fn leader_enroute_eligible(context: &Context<'_>, input: &CounterHover) -> Result<bool, String> {
    let Some(&id) = input.members.first() else {
        return Ok(false);
    };
    let icons = context
        .frame
        .complete::<tables::ArmyIconInputs>()
        .map_err(|error| error.to_string())?;
    let icon = icons
        .binary_search_by_key(&id, |row| row.division)
        .map(|index| &icons[index])
        .map_err(|_| format!("ArmyIconInputs division {id} is absent"))?;
    Ok(icon.separate_counter != 0)
}

fn leader_enroute(context: &Context<'_>, input: &CounterHover) -> Result<String, String> {
    let id = *input
        .members
        .first()
        .ok_or("leader withdrawing counter has no member")?;
    let group = context.division(id)?.orders_group;
    let group = context.orders_group(group)?;
    let operands = context.group_input(group.handle)?;
    let days = operands
        .leader_enroute_days
        .require("OrdersGroupCounterInputs.leader_enroute_days")?
        .ok_or("OrdersGroupCounterInputs.leader_enroute_days was unreadable when recorded")?;
    let name = context.leader_name(group.leader)?;
    localise(
        context.loc,
        if days == 1 {
            "LEADER_WITHDRAWING_HEADER_SINGULAR"
        } else {
            "LEADER_WITHDRAWING_HEADER"
        },
        &[("NAME", Arg::Text(&name)), ("DAYS", Arg::Int32(days))],
    )
}

fn no_orders(context: &Context<'_>, input: &CounterHover, out: &mut Tooltip) {
    if input.railway_gun {
        super::append(
            out,
            context,
            false,
            "railway gun location warning",
            railway_warning(context, input),
        );
        return;
    }
    let mut border = false;
    let mut missing = false;
    let mut border_unknown = None;
    let mut orders_unknown = None;
    let divisions = context.frame.complete::<tables::Divisions>();
    for &id in input.members.iter() {
        if divisions
            .as_ref()
            .is_ok_and(|rows| rows.binary_search_by_key(&id, |row| row.id).is_err())
        {
            refuse(
                out,
                "no-orders native callback",
                format!("unresolved full reference {id} reaches the native invalid-pointer path"),
            );
            return;
        }
        let result: Result<Option<bool>, String> = (|| {
            let group = context.division(id)?.orders_group;
            if group == 0 {
                return Ok(None);
            }
            let present = context
                .group_input(group)?
                .border_war_presence
                .require("OrdersGroupCounterInputs.border_war_presence")?
                .ok_or(
                    "OrdersGroupCounterInputs.border_war_presence was unreadable when recorded",
                )?;
            Ok(Some(present != 0))
        })();
        match result {
            Ok(Some(true)) => border = true,
            Ok(Some(false)) => match context.status(id) {
                Ok(status) => missing |= status.has_order == 0,
                Err(reason) => orders_unknown = Some(reason),
            },
            Ok(None) => (),
            Err(reason) => {
                border_unknown = Some(reason.clone());
                orders_unknown = Some(reason);
            }
        }
    }
    for (shown, unknown, key, line) in [
        (
            border,
            border_unknown,
            "SOME_UNITS_IN_BORDER_WAR",
            "border-war orders warning",
        ),
        (
            missing,
            orders_unknown,
            "UNITS_HAS_NO_ORDERS_WARNING",
            "orders warning",
        ),
    ] {
        if shown {
            super::append(out, context, false, line, localise(context.loc, key, &[]));
        } else if let Some(reason) = unknown {
            refuse(out, line, reason);
        }
    }
}

fn railway_warning(context: &Context<'_>, input: &CounterHover) -> Result<String, String> {
    let rows = context
        .frame
        .complete::<tables::RailwayGunCounterInputs>()
        .map_err(|error| error.to_string())?;
    let mut unknown = None;
    for &id in input.members.iter() {
        let Ok(index) = rows.binary_search_by_key(&id, |row| row.gun) else {
            continue;
        };
        let row = &rows[index];
        let warning: Result<bool, String> = (|| {
            if !row.ordinary_path.is_empty() || row.naval_transfer != 0 || row.exiled != 0 {
                return Ok(false);
            }
            let land = context
                .content
                .ok_or("matching province topology is unavailable")?
                .province_is_land(row.province)
                .ok_or_else(|| {
                    format!("province {} is absent from matching content", row.province)
                })?;
            if let Some(result) = railway_gun_counter::location_warning(row, land, None) {
                return Ok(result);
            }
            let cooldowns = context
                .frame
                .complete::<tables::RailCooldowns>()
                .map_err(|error| error.to_string())?;
            let rail = cooldowns
                .binary_search_by_key(&row.province, |row| row.province)
                .map(|index| &cooldowns[index])
                .map_err(|_| format!("RailCooldowns province {} is absent", row.province))?;
            railway_gun_counter::location_warning(
                row,
                land,
                Some(railway_gun_counter::RailStatus::read(
                    rail,
                    context.frame.hour,
                )?),
            )
            .ok_or_else(|| "railway gun location eligibility is unavailable".to_owned())
        })();
        match warning {
            Ok(true) => {
                return localise(
                    context.loc,
                    "ARMY_RAILWAY_GUN_INVALID_LOCATION_NO_RAILWAYS",
                    &[],
                )
                .map(|text| format!("\n{text}"));
            }
            Ok(false) => (),
            Err(reason) => unknown = Some(reason),
        }
    }
    unknown.map_or_else(|| Ok(String::new()), Err)
}

fn stack_attrition(context: &Context<'_>, input: &CounterHover) -> Result<String, String> {
    let divisions = context
        .frame
        .complete::<tables::Divisions>()
        .map_err(|error| error.to_string())?;
    let mut count = 0_i32;
    let mut maximum = 0_i64;
    for &id in input.members.iter() {
        if divisions.binary_search_by_key(&id, |row| row.id).is_err() {
            continue;
        }
        let status = context.status(id)?;
        if status.attrition_value > status.attrition_threshold {
            count = count.wrapping_add(1);
            maximum = maximum.max(status.attrition_value);
        }
    }
    localise(
        context.loc,
        "ATTRITION_SOME_UNITS",
        &[("COUNT", Arg::Int32(count)), ("MAX", Arg::Fixed5(maximum))],
    )
}

fn actions(context: &Context<'_>, input: &CounterHover) -> Result<String, String> {
    let links = context
        .links
        .as_ref()
        .map_err(Clone::clone)?
        .iter()
        .map(|row| (row.id, row.canonical_slot))
        .collect::<BTreeMap<_, _>>();
    let hostility = counter_action::DestinationHostility::read(context.frame, &links)
        .map_err(|e| e.to_string())?;
    let mut counts = [0_i32; 13];
    if input.railway_gun {
        let rows = context
            .frame
            .complete::<tables::RailwayGunCounterInputs>()
            .map_err(|e| e.to_string())?;
        for &id in input.members.iter() {
            let Ok(index) = rows.binary_search_by_key(&id, |row| row.gun) else {
                continue;
            };
            let row = &rows[index];
            let enemy = hostility.destination_enemy(
                &row.ordinary_path,
                row.ordinary_path.len() as u32,
                Some(row.logical_owner),
            );
            let code = railway_gun_counter::action_code(row, enemy).map_err(str::to_owned)?;
            counts[usize::from(code)] = counts[usize::from(code)].wrapping_add(1);
        }
    } else {
        let divisions = context
            .frame
            .complete::<tables::Divisions>()
            .map_err(|error| error.to_string())?;
        let actions = counter_action::Actions::read(context.frame, &hostility, None)
            .map_err(|e| e.to_string())?;
        for &id in input.members.iter() {
            if divisions.binary_search_by_key(&id, |row| row.id).is_err() {
                continue;
            }
            let code = actions.get(id).map_err(str::to_owned)?;
            counts[usize::from(code)] = counts[usize::from(code)].wrapping_add(1);
        }
    }
    action_text(context.loc, &counts)
}

fn action_text(loc: &Localisation, counts: &[i32; 13]) -> Result<String, String> {
    const KEYS: [&str; 12] = [
        "ACTION_UNIT_STANDING_STILL",
        "ACTION_UNIT_DEFENDING",
        "ACTION_UNIT_SUPPORT",
        "ACTION_UNIT_MOVE",
        "ACTION_UNIT_ATTACK",
        "ACTION_UNIT_STRATEGIC",
        "ACTION_UNIT_NAVAL_TRANSFER",
        "ACTION_UNIT_INVASION",
        "ACTION_UNIT_NAVAL_TRANSFER_INTERCEPTED",
        "ACTION_UNIT_RETREAT",
        "ACTION_UNIT_STRATEGIC_DISABLED",
        "ACTION_UNIT_SUPPORT_BOMBARDMENT",
    ];
    let mut text = String::new();
    let mut groups = 0;
    for (code, &count) in counts.iter().enumerate() {
        if count > 0 {
            groups += 1;
            if code != 0 {
                text.push_str(&localise(
                    loc,
                    KEYS[code - 1],
                    &[("COUNT", Arg::Int32(count))],
                )?);
            }
            text.push('\n');
        }
    }
    if !text.is_empty() && groups > 1 {
        text.insert_str(
            0,
            &format!("{}\n", localise(loc, "ACTIONS_MIXED_HEADER", &[])?),
        );
    }
    Ok(text)
}

pub(super) fn append(context: &Context<'_>, input: &CounterHover, out: &mut Tooltip) {
    if input.coarse {
        return;
    }
    match input.control {
        CounterControl::InvalidOrders if !input.railway_gun => {
            let warning = invalid_orders(context, input);
            super::append(out, context, false, "invalid orders", warning);
        }
        CounterControl::Supply => {
            let reached = (|| {
                let first = *input
                    .members
                    .first()
                    .ok_or("supply counter has no members")?;
                let owner = if input.railway_gun {
                    let rows = context
                        .frame
                        .complete::<tables::RailwayGunCounterInputs>()
                        .map_err(|e| e.to_string())?;
                    rows.binary_search_by_key(&first, |row| row.gun)
                        .map(|i| rows[i].roster_owner)
                        .map_err(|_| format!("RailwayGunCounterInputs gun {first} is absent"))?
                } else {
                    context.division(first)?.roster_owner
                };
                context
                    .vision
                    .shares_vision_proven(context.slot(owner)?)
                    .map_err(|e| e.describe())
            })();
            match reached {
                Ok(false) => (),
                Ok(true) => super::supply::append(context, input, out),
                Err(reason) => refuse(out, "supply detail", reason),
            }
        }
        _ => (),
    }
}

fn invalid_orders(context: &Context<'_>, input: &CounterHover) -> Result<String, String> {
    let divisions = context
        .frame
        .complete::<tables::Divisions>()
        .map_err(|error| error.to_string())?;
    for &id in input.members.iter() {
        if divisions.binary_search_by_key(&id, |row| row.id).is_err() {
            continue;
        }
        let status = context.status(id)?;
        if status.invalid_orders == 0 {
            continue;
        }
        let raw = status
            .invalid_orders_reason
            .require("DivisionStatus.invalid_orders_reason")?
            .ok_or("DivisionStatus.invalid_orders_reason was unreadable when recorded")?;
        let key = match raw {
            1 => "UNITS_HAS_INVALID_MOVE_IN_PATH_WARNING",
            2 => "UNITS_INVALID_ATTACK_WARNING",
            3 => "UNITS_HAS_LOW_SUPPLY_MOVE_WARNING",
            4 => "UNITS_HAS_INVALID_TRANSPORT_WARNING",
            5 => "UNITS_HAS_INVALID_PATH_WARNING",
            6 => "UNITS_HAS_LOST_ITS_WAY",
            7 => "UNITS_TOO_WEAK_TO_ATTACK",
            _ => return Ok("\n".into()),
        };
        return localise(context.loc, key, &[]).map(|text| format!("\n{text}"));
    }
    Ok(String::new())
}

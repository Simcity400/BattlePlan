
use super::*;
use replay_data::rows::RailwayGunCounterInputRow;

fn newline(text: &mut String) {
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
}

fn members<'a>(
    context: &Context<'a>,
    input: &CounterHover,
) -> Result<Vec<&'a RailwayGunCounterInputRow>, String> {
    let rows = context
        .frame
        .complete::<tables::RailwayGunCounterInputs>()
        .map_err(|error| error.to_string())?;
    Ok(input
        .members
        .iter()
        .filter_map(|id| {
            rows.binary_search_by_key(id, |row| row.gun)
                .map(|index| &rows[index])
                .ok()
        })
        .collect())
}

fn known<'a>(
    context: &Context<'_>,
    members: &[&'a RailwayGunCounterInputRow],
) -> Result<Vec<&'a RailwayGunCounterInputRow>, String> {
    let mut known = Vec::new();
    for &gun in members {
        let slot = context.slot(gun.roster_owner)?;
        let intel = context
            .vision
            .land_byte_known(gun.gun, slot, gun.province)
            .ok_or_else(|| format!("railway gun {} GetUnitIntelLevel is unavailable", gun.gun))?;
        if intel >= 250 {
            known.push(gun);
        }
    }
    Ok(known)
}

fn header(
    context: &Context<'_>,
    first: &RailwayGunCounterInputRow,
    count: i32,
) -> Result<String, String> {
    let country = context.country_name(context.slot(first.roster_owner)?)?;
    if count == 1 {
        let bytes = first
            .name
            .require("RailwayGunCounterInputs.name")?
            .as_ref()
            .ok_or("RailwayGunCounterInputs.name was unreadable when recorded")?;
        let name = dashboard_text::scripted_text::stored_text(
            context.loc,
            context.recorded_language,
            bytes,
            "railway gun name",
        )?;
        localise(
            context.loc,
            "RAILWAY_GUN_HEADER_SINGLE",
            &[("NAME", Arg::Text(&name)), ("COUNTRY", Arg::Text(&country))],
        )
    } else {
        localise(
            context.loc,
            "RAILWAY_GUN_HEADER_MULTIPLE",
            &[
                ("COUNT", Arg::Int32(count)),
                ("COUNTRY", Arg::Text(&country)),
            ],
        )
    }
}

fn counts(context: &Context<'_>, out: &mut Tooltip, known: i32, unknown: bool, coarse: bool) {
    if unknown {
        let key = match (coarse, known > 0) {
            (false, _) => "UNKNOWN_RAILWAY_GUN_DESC",
            (true, false) => "COARSE_COUNTER_UNKNOWN_UNITS",
            (true, true) => "COARSE_COUNTER_KNOWN_UNITS",
        };
        append(
            out,
            context,
            false,
            "railway gun intel header",
            localise(context.loc, key, &[]),
        );
        if coarse {
            out.title.push('\n');
        } else {
            newline(&mut out.title);
        }
        if !coarse && known > 0 {
            append(
                out,
                context,
                false,
                "railway gun known count",
                localise(
                    context.loc,
                    "KNOWN_RAILWAY_GUN_DESC",
                    &[("KNOWN", Arg::Int32(known))],
                ),
            );
            newline(&mut out.title);
        }
    }
    if coarse && known > 0 {
        append(
            out,
            context,
            false,
            "railway gun coarse count",
            localise(
                context.loc,
                "COARSE_COUNTER_RAILWAY_GUNS_DESC",
                &[("RAILWAY_GUNS", Arg::Int32(known))],
            ),
        );
        out.title.push('\n');
    }
}

pub(super) fn build(
    context: &Context<'_>,
    input: &CounterHover,
    arrival_remaining: impl FnOnce(&RailwayGunCounterInputRow, bool) -> Result<i64, String>,
) -> (Tooltip, Result<bool, String>) {
    let mut out = Tooltip::default();
    if input.members.is_empty() {
        return (out, Ok(false));
    }
    let members = match members(context, input) {
        Ok(members) => members,
        Err(reason) => {
            refuse(&mut out, "railway gun inputs", reason.clone());
            return (out, Err(reason));
        }
    };
    let known = known(context, &members);
    let mut handled = Ok(input.coarse);
    if !input.coarse && !members[0].ordinary_path.is_empty() && members[0].target == 0 {
        let arrival: Result<Option<counter_eta::Arrival>, String> = (|| {
            if !input.ours && input.hidden {
                return Ok(None);
            }
            if !ordinary_destination(
                context,
                &members[0].ordinary_path,
                members[0].ordinary_path.len() as u32,
            )? {
                return Ok(None);
            }
            let remaining = arrival_remaining(members[0], input.ours)?;
            Ok(Some(counter_eta::map_arrival(remaining)))
        })();
        match arrival {
            Ok(Some(arrival)) => {
                handled = Ok(true);
                append(
                    &mut out,
                    context,
                    true,
                    "railway gun arrival",
                    counter_eta::sentence(context.loc, &arrival, input.ours)
                        .map(|text| format!("{text}\n")),
                );
            }
            Ok(None) => (),
            Err(reason) => {
                refuse(&mut out, "railway gun arrival", reason.clone());
                handled = Err(reason);
            }
        }
        let next = (|| {
            if input.timing.len() != input.members.len() {
                return Err("railway gun member timing is unavailable".into());
            }
            let rows = context
                .frame
                .complete::<tables::RailwayGunCounterInputs>()
                .map_err(|error| error.to_string())?;
            let timed: Vec<_> = input
                .members
                .iter()
                .zip(input.timing.iter())
                .filter_map(|(id, timing)| {
                    let gun = &rows[rows.binary_search_by_key(id, |row| row.gun).ok()?];
                    Some((
                        gun.gun,
                        gun.province,
                        gun.ordinary_path.len() as u32,
                        timing,
                    ))
                })
                .collect();
            next_location(context.loc, next_hours(&timed)?, false)
        })();
        append(&mut out, context, true, "railway gun next location", next);
    }
    let known = match known {
        Ok(known) => known,
        Err(reason) => {
            refuse(
                &mut out,
                "railway gun intel header/stat eligibility",
                reason,
            );
            return (out, handled);
        }
    };
    let count = known.len() as i32;
    counts(
        context,
        &mut out,
        count,
        known.len() < members.len(),
        input.coarse,
    );
    if input.coarse {
        return (out, handled);
    }
    if count > 0 {
        newline(&mut out.title);
        append(
            &mut out,
            context,
            false,
            "railway gun name",
            header(context, members[0], count),
        );
        let strength = counter_inputs::member_mean(known.iter().map(|gun| {
            viewer_unit_reads::railway_gun_counter::strength_ratio(
                gun.current_strength,
                gun.maximum_strength,
            )
        }))
        .expect("known railway guns are nonempty");
        append(
            &mut out,
            context,
            true,
            "railway gun strength",
            localise(
                context.loc,
                "UNIT_AVERAGE_STR",
                &[("VALUE", Arg::Fixed5(strength))],
            ),
        );
    }
    (out, handled)
}


use super::{Arg, Context, Localisation, Tooltip, append, localise, refuse};
use replay_data::{
    rows::AirBaseRegistrationRow, rows::AirBaseRow, rows::AirWingRow, rows::CarrierAirPool,
    rows::tables,
};
use std::collections::BTreeMap;
use viewer_foundation::tooltip_text::displayable_flags;
use viewer_foundation::tooltip_text::ensure_newlines;
use viewer_foundation::tooltip_text::wing_short_name;

fn mission_key(mask: u32) -> Option<&'static str> {
    Some(match mask {
        0x1 => "AIRWING_MISSION_TYPE_AIR_SUPERIORITY",
        0x2 => "AIRWING_MISSION_TYPE_CAS",
        0x4 => "AIRWING_MISSION_TYPE_INTERCEPTION",
        0x8 => "AIRWING_MISSION_TYPE_STRATEGIC_BOMBER",
        0x10 => "AIRWING_MISSION_TYPE_NAVAL_BOMBER",
        0x20 => "AIRWING_MISSION_TYPE_DROP_NUKE",
        0x40 => "AIRWING_MISSION_TYPE_PARADROP",
        0x80 => "AIRWING_MISSION_TYPE_NAVAL_KAMIKAZE",
        0x100 => "AIRWING_MISSION_TYPE_PORT_STRIKE",
        0x200 => "AIRWING_MISSION_TYPE_ATTACK_LOGISTICS",
        0x400 => "AIRWING_MISSION_TYPE_AIR_SUPPLY",
        0x800 => "AIRWING_MISSION_TYPE_TRAINING",
        0x1000 => "AIRWING_MISSION_TYPE_NAVAL_MINE_PLANTING",
        0x2000 => "AIRWING_MISSION_TYPE_NAVAL_MINE_SWEEPING",
        0x4000 => "AIRWING_MISSION_TYPE_RECON",
        0x8000 => "AIRWING_MISSION_TYPE_NAVAL_PATROL",
        0x10000 => "AIRWING_MISSION_TYPE_BARRAGE",
        0x20000 => "AIRWING_MISSION_TYPE_SAM",
        _ => return None,
    })
}

pub(super) fn wing_groups<'a>(
    loc: &Localisation,
    kind: i32,
    carrier_mission: bool,
    wings: impl IntoIterator<Item = &'a AirWingRow>,
    mut pool_name: impl FnMut(&AirWingRow) -> Result<String, String>,
) -> Result<String, String> {
    let mut groups = BTreeMap::<(String, String), i32>::new();
    for wing in wings {
        if wing.planes < 1 {
            continue;
        }
        let status = if wing.mission_mask == 0
            || ((wing.mission_region.is_none() || wing.mission_active == 0)
                && wing.mission_mask & 0x800 == 0)
        {
            localise(
                loc,
                match (kind == 1, carrier_mission) {
                    (true, true) => "ROCKET_WING_STATUS_EQUIPMENT_MISSION",
                    (false, true) => "AIRWING_MISSION_WING_STATUS_CARRIER_MISSION",
                    _ => "AIRWING_MISSION_WING_STATUS_IDLE",
                },
                &[],
            )?
        } else {
            let mission = mission_key(wing.mission_mask)
                .map(|key| localise(loc, key, &[]))
                .transpose()?
                .unwrap_or_default();
            localise(
                loc,
                "AIRWING_MISSION_WING_STATUS_MISSION",
                &[("MIS", Arg::Text(&mission))],
            )?
        };
        let count = groups.entry((pool_name(wing)?, status)).or_default();
        *count = count.wrapping_add(1);
    }
    let mut text = String::new();
    for ((name, status), count) in groups {
        let key = if kind == 1 {
            "ROCKET_MISSION_WING_STATUS_1"
        } else if count == 1 {
            "AIRWING_MISSION_WINGS_STATUS_1"
        } else {
            "AIRWING_MISSION_WINGS_STATUS_2"
        };
        text.push_str(&localise(
            loc,
            key,
            &[
                ("NUM", Arg::Int32(count)),
                ("NAME", Arg::Text(&name)),
                ("STATUS", Arg::Text(&status)),
            ],
        )?);
        text.push('\n');
    }
    Ok(text)
}

pub(super) fn full_header(
    loc: &Localisation,
    kind: i32,
    host_name: &str,
    planes: i32,
    capacity: i32,
    countries: &str,
) -> Result<String, String> {
    let mut text = base_header(loc, kind, host_name)?;
    text.push_str(&occupancy(loc, kind, planes, capacity)?);
    if planes > 0 {
        text.push_str(countries);
    }
    text.push('\n');
    Ok(text)
}

fn base_header(loc: &Localisation, kind: i32, host_name: &str) -> Result<String, String> {
    let key = match kind {
        0 => "AIR_BASE_LEVEL_UNKNOWN",
        1 => "ROCKET_SITE_LEVEL_UNKNOWN",
        2 => "GUN_EMPLACEMENT_LEVEL_UNKNOWN",
        _ => return Err(format!("air base kind {kind} has no native summary header")),
    };
    let mut text = localise(loc, key, &[("NAME", Arg::Text(host_name))])?;
    ensure_newlines(&mut text, 2);
    Ok(text)
}

fn occupancy(loc: &Localisation, kind: i32, planes: i32, capacity: i32) -> Result<String, String> {
    let key = match kind {
        0 | 2 => "AIRBASE_AIRPLANES_KNOWN",
        1 => "ROCKETBASE_ROCKETS_KNOWN",
        _ => {
            return Err(format!(
                "air base kind {kind} has no native occupancy header"
            ));
        }
    };
    let colour = if capacity < planes { 'R' } else { 'G' };
    let value = format!("\u{11}{colour}{planes}\u{11}!");
    let capacity = format!("\u{11}{colour}{capacity}\u{11}!");
    let mut text = localise(
        loc,
        key,
        &[
            ("VALUE", Arg::Text(&value)),
            ("CAPACITY", Arg::Text(&capacity)),
        ],
    )?;
    text.push('\n');
    Ok(text)
}

pub(super) fn low_header(
    loc: &Localisation,
    kind: i32,
    host_name: &str,
    estimate: Option<([i32; 2], bool)>,
    countries: &str,
) -> Result<String, String> {
    let mut text = if let Some((range, known)) = estimate {
        let value = count_text(range, known);
        localise(
            loc,
            "AIRBASE_AIRPLANES_ESTIMATED",
            &[("BASE", Arg::Text(host_name)), ("VALUE", Arg::Text(&value))],
        )?
    } else {
        let key = match kind {
            0 => "AIR_BASE_LEVEL_UNKNOWN",
            1 => "ROCKET_SITE_LEVEL_UNKNOWN",
            2 => "GUN_EMPLACEMENT_LEVEL_UNKNOWN",
            _ => return Err(format!("air base kind {kind} has no native summary header")),
        };
        localise(loc, key, &[("NAME", Arg::Text(host_name))])?
    };
    ensure_newlines(&mut text, 2);
    text.push('\n');
    if estimate.is_none() {
        text.push_str(&localise(loc, "NO_INTEL", &[])?);
    }
    if !countries.is_empty() {
        text.push_str("\n\n");
        text.push_str(countries);
    }
    Ok(text)
}

pub(super) fn full_country_header(tag: &str, name: &str) -> String {
    format!("\u{12}{tag}\u{11}H{name}\u{11}!:\n")
}

fn fuel_amount(raw: i64) -> String {
    use content_reader_parser::fixed5::format_fixed5;
    let (add, divisor, precision, suffix) = match raw {
        value if value < 0x5f51db0 => return format_fixed5(value, false, 0),
        value if value < 0x1748291620 => (100_000, 100_000_000, 1, 'K'),
        value if value < 0xe8d15c4da0 => (5_100_000, 100_000_000_000, 3, 'M'),
        _ => (55_100_000, 100_000_000_000, 2, 'M'),
    };
    let rounded = raw.wrapping_add(add);
    let value = if (rounded as u64).wrapping_add(0x7fff_ffff_ffff_fffe) < 0xffff_ffff_ffff_fffd {
        rounded.wrapping_mul(100_000) / divisor
    } else {
        0xffff_ffff
    };
    format!("{}{suffix}", format_fixed5(value, false, precision))
}

pub(super) fn fuel_header(
    loc: &Localisation,
    allocated: i64,
    required: i64,
) -> Result<String, String> {
    let mut text = localise(loc, "FUEL_TITLE", &[])?;
    text.push('\n');
    let allocated_raw = allocated.wrapping_mul(24);
    let required_raw = required.wrapping_mul(24);
    let required = fuel_amount(required_raw);
    if required_raw < allocated_raw {
        let allocated = fuel_amount(allocated_raw);
        text.push_str(&localise(
            loc,
            "FUEL_DAILY_REQUIRED_AND_RECEIVED",
            &[
                ("REQUIRED", Arg::Text(&required)),
                ("RECEIVED", Arg::Text(&allocated)),
            ],
        )?);
    } else {
        text.push_str(&localise(
            loc,
            "FUEL_DAILY_REQUIRED",
            &[("NUM", Arg::Text(&required))],
        )?);
    }
    text.push('\n');
    Ok(text)
}

fn maximum_header(loc: &Localisation, maximum: i64) -> Result<String, String> {
    let maximum = fuel_amount(maximum.wrapping_mul(24));
    let mut title = localise(
        loc,
        "FUEL_DAILY_REQUIRED_MAX",
        &[("NUM", Arg::Text(&maximum))],
    )?;
    title.push('\n');
    Ok(title)
}

pub(super) fn count_text([lower, upper]: [i32; 2], known: bool) -> String {
    if !known {
        "?".into()
    } else if lower == upper {
        lower.to_string()
    } else {
        format!("{lower}-{upper}")
    }
}

pub(super) fn fuel_line(
    loc: &Localisation,
    planes: i32,
    subtype: &str,
    category: u64,
    nato: bool,
    hourly: i64,
) -> Result<String, String> {
    let amount = fuel_amount(hourly.wrapping_mul(24));
    let amount = format!("\u{11}H{amount}\u{11}!");
    let fuel = localise(loc, "FUEL_DAILY", &[("AMOUNT", Arg::Text(&amount))])?;
    let icon = super::units::subunit_icon(subtype, category, nato);
    Ok(format!(" {planes}  {icon} {fuel}\n"))
}

fn registration<'a>(
    context: &Context<'a>,
    base: u64,
    slot: u32,
) -> Result<&'a AirBaseRegistrationRow, String> {
    optional_registration(context, base, slot)?
        .ok_or_else(|| format!("AirBaseRegistrations base {base} slot {slot} is absent"))
}

fn optional_registration<'a>(
    context: &Context<'a>,
    base: u64,
    slot: u32,
) -> Result<Option<&'a AirBaseRegistrationRow>, String> {
    let rows = context
        .frame
        .complete::<tables::AirBaseRegistrations>()
        .map_err(|e| e.to_string())?;
    Ok(rows
        .binary_search_by_key(&(base, slot), |row| (row.base, row.slot))
        .ok()
        .map(|index| &rows[index]))
}

pub(super) fn wing<'a>(context: &Context<'a>, id: u64) -> Result<&'a AirWingRow, String> {
    let rows = context
        .frame
        .complete::<tables::AirWings>()
        .map_err(|e| e.to_string())?;
    rows.binary_search_by_key(&id, |row| row.id)
        .map(|index| &rows[index])
        .map_err(|_| format!("AirWings wing {id} is absent"))
}

fn planes(context: &Context<'_>, ids: &[u64]) -> Result<i32, String> {
    ids.iter().try_fold(0_i32, |sum, &id| {
        Ok(sum.wrapping_add(wing(context, id)?.planes))
    })
}

fn slot(context: &Context<'_>, raw: u32) -> Result<u32, String> {
    if raw == 0 { Ok(0) } else { context.slot(raw) }
}

fn tag<'a>(context: &Context<'a>, raw: u32) -> Result<&'a str, String> {
    if raw == 0 {
        return content_reader_country_names::country_names::reserved_zero_tag(context.frame);
    }
    let rows = context
        .frame
        .complete::<tables::Countries>()
        .map_err(|e| e.to_string())?;
    let country = rows
        .binary_search_by_key(&raw, |row| row.id)
        .map(|index| &rows[index])
        .map_err(|_| format!("Countries country {raw} is absent"))?;
    std::str::from_utf8(&country.tag)
        .map_err(|_| format!("Countries country {raw} tag is not UTF-8"))
}

fn seed(context: &Context<'_>, numeric_id: u32) -> Result<u32, String> {
    let [clock] = context
        .frame
        .complete::<tables::Clock>()
        .map_err(|e| e.to_string())?
    else {
        return Err("Clock singleton is unavailable for carrier count estimate".into());
    };
    Ok((clock.seed as u32).wrapping_add(numeric_id))
}

fn host(context: &Context<'_>, base: &AirBaseRow) -> Result<(u32, u32, bool), String> {
    if let Some(id) = base.state {
        let state = context
            .frame
            .complete::<tables::States>()
            .map_err(|e| e.to_string())?
            .iter()
            .find(|state| state.id == id)
            .ok_or("air-base state is unavailable")?;
        return Ok((slot(context, state.controller)?, id, false));
    }
    if base.host == 0 {
        return Err(format!(
            "air base {} null host reaches the native-invalid mission pretest",
            base.id
        ));
    }
    let ships = context
        .frame
        .complete::<tables::Ships>()
        .map_err(|e| e.to_string())?;
    let ship = ships
        .binary_search_by_key(&base.host, |row| row.id)
        .map(|index| &ships[index])
        .map_err(|_| {
            format!(
                "air base {} stale host {} reaches the native-invalid mission pretest",
                base.id, base.host
            )
        })?;
    let forces = context
        .frame
        .complete::<tables::TaskForces>()
        .map_err(|e| e.to_string())?;
    let force = match forces.binary_search_by_key(&ship.task_force, |row| row.id) {
        Ok(index) if ship.task_force != 0 => &forces[index],
        _ => {
            return Err(format!(
                "air base {} live host {} has a native-invalid task force {}",
                base.id, base.host, ship.task_force
            ));
        }
    };
    Ok((
        slot(context, force.roster_owner)?,
        (ship.id >> 32) as u32,
        force.mission != 0,
    ))
}

fn host_name(context: &Context<'_>, base: &AirBaseRow) -> Result<String, String> {
    if let Some(id) = base.state {
        let state = context
            .frame
            .complete::<tables::States>()
            .map_err(|e| e.to_string())?
            .iter()
            .find(|state| state.id == id)
            .ok_or("air-base state is unavailable")?;
        return viewer_foundation::tooltip_text::state_name(
            context.loc,
            context.recorded_language,
            id,
            &state.custom_name,
            &state.owner_name,
            || {
                let key = context
                    .content
                    .ok_or("air-base content unavailable")?
                    .state_name_keys
                    .get(&id)
                    .ok_or("air-base state content name absent")?
                    .as_ref()
                    .map_err(Clone::clone)?;
                localise(context.loc, key, &[])
            },
        );
    }
    let inputs = base
        .carrier
        .require("AirBases.carrier")?
        .as_ref()
        .ok_or_else(|| {
            format!(
                "air base {} carrier inputs were unreadable when recorded",
                base.id
            )
        })?;
    let name = inputs.host_name.as_ref().ok_or_else(|| {
        format!(
            "air base {} host name was unreadable when recorded",
            base.id
        )
    })?;
    dashboard_text::scripted_text::stored_text(
        context.loc,
        context.recorded_language,
        name,
        "carrier host retained name",
    )
}

fn pools(registration: &AirBaseRegistrationRow) -> Result<&[CarrierAirPool], String> {
    let inputs = registration
        .carrier
        .require("AirBaseRegistrations.carrier")?
        .as_ref()
        .ok_or_else(|| {
            format!(
                "carrier registration {}:{} inputs were unreadable when recorded",
                registration.base, registration.slot
            )
        })?;
    let pools = inputs.pools.as_deref().ok_or_else(|| {
        format!(
            "carrier registration {}:{} pool inventory was unreadable when recorded",
            registration.base, registration.slot
        )
    })?;
    let mut end = 0_usize;
    for pool in pools {
        if pool.wing_start as usize != end {
            return Err(
                "carrier pool ranges do not partition the registered wings in order".into(),
            );
        }
        end = end
            .checked_add(pool.wing_count as usize)
            .filter(|&end| end <= registration.wings.len())
            .ok_or("carrier pool range exceeds the registered wings")?;
    }
    if end != registration.wings.len() {
        return Err("carrier pool ranges leave registered wings unconsumed".into());
    }
    Ok(pools)
}

fn pool_ids<'a>(registration: &'a AirBaseRegistrationRow, pool: &CarrierAirPool) -> &'a [u64] {
    let start = pool.wing_start as usize;
    &registration.wings[start..start + pool.wing_count as usize]
}

fn country_groups(
    context: &Context<'_>,
    registration: &AirBaseRegistrationRow,
    raw: u32,
    kind: i32,
    mission: bool,
    state_base: bool,
) -> Result<String, String> {
    if state_base {
        let wings = registration
            .wings
            .iter()
            .map(|&id| wing(context, id))
            .collect::<Result<Vec<_>, _>>()?;
        return wing_groups(context.loc, kind, false, wings, |wing| {
            if slot(context, wing.owner)? != registration.slot {
                return Err(
                    "state air-base registered wing country disagrees with its container".into(),
                );
            }
            let index = wing
                .pool_subunit
                .require("AirWings.pool_subunit")?
                .as_ref()
                .ok_or("state air-base wing pool definition unavailable")?;
            let (name, _) = context
                .units
                .as_ref()
                .map_err(Clone::clone)?
                .subunit(*index)?;
            wing_short_name(context.loc, tag(context, raw)?, name)
        });
    }
    let pools = pools(registration)?;
    let inputs = registration
        .carrier
        .require("AirBaseRegistrations.carrier")?
        .as_ref()
        .expect("pools checked");
    if inputs.country != raw || slot(context, raw)? != registration.slot {
        return Err(
            "carrier registered-country occurrence disagrees with its indexed container".into(),
        );
    }
    let mut wings = Vec::new();
    for pool in pools {
        for &id in pool_ids(registration, pool) {
            let wing = wing(context, id)?;
            if wing.planes > 0 {
                let subtype = wing
                    .pool_subunit
                    .require("AirWings.pool_subunit")?
                    .as_ref()
                    .ok_or_else(|| {
                        format!("AirWings wing {id} pool subtype was unreadable when recorded")
                    })?;
                if *subtype != pool.subunit_index || slot(context, wing.owner)? != registration.slot
                {
                    return Err(format!(
                        "AirWings wing {id} does not authenticate its registered pool"
                    ));
                }
            }
            wings.push(wing);
        }
    }
    wing_groups(context.loc, kind, mission, wings, |wing| {
        let index = wing
            .pool_subunit
            .require("AirWings.pool_subunit")?
            .as_ref()
            .expect("positive wing checked");
        let (name, _) = context
            .units
            .as_ref()
            .map_err(Clone::clone)?
            .subunit(*index)?;
        wing_short_name(context.loc, tag(context, raw)?, name)
    })
}

fn append_country(out: &mut Tooltip, context: &Context<'_>, text: String) {
    match displayable_flags(context.icons, text) {
        Ok(text) => out.title.push_str(&text),
        Err(reason) => refuse(out, "carrier country text", reason),
    }
}

pub(super) fn summary(context: &Context<'_>, id: u64, out: &mut Tooltip) {
    if context
        .frame
        .complete::<tables::AirBases>()
        .ok()
        .and_then(|rows| rows.iter().find(|row| row.id == id))
        .is_some_and(|base| base.kind == 1 && base.state.is_some())
    {
        return rocket_summary(context, id, out);
    }
    let reached = (|| {
        let rows = context
            .frame
            .complete::<tables::AirBases>()
            .map_err(|e| e.to_string())?;
        let base = rows
            .binary_search_by_key(&id, |row| row.id)
            .map(|index| &rows[index])
            .map_err(|_| format!("AirBases base {id} is absent"))?;
        let (controller, numeric_id, mission) = host(context, base)?;
        context
            .vision
            .shares_vision_or_fog(controller)
            .map_err(|reason| reason.describe())?;
        let tier = context.vision.air_port_level(controller).ok_or_else(|| {
            format!("air base {id} controller {controller} air intel tier is unavailable")
        })?;
        Ok::<_, String>((base, controller, numeric_id, mission, tier))
    })();
    let (base, controller, numeric_id, mission, tier) = match reached {
        Ok(value) => value,
        Err(reason) => {
            refuse(out, "carrier summary", reason);
            return;
        }
    };
    let name = host_name(context, base);
    if tier == 0 {
        append(
            out,
            context,
            false,
            "carrier no-intel header",
            name.and_then(|name| low_header(context.loc, base.kind, &name, None, "")),
        );
        return;
    }
    let mut countries = Vec::new();
    let totals = (|| {
        let inputs = base
            .carrier
            .require("AirBases.carrier")?
            .as_ref()
            .ok_or_else(|| format!("air base {id} carrier inputs were unreadable when recorded"))?;
        let occurrences = inputs.registered_countries.as_deref().ok_or_else(|| {
            format!("air base {id} registered countries were unreadable when recorded")
        })?;
        let mut total = Ok(0_i32);
        for occurrence in occurrences {
            let country = (|| {
                if slot(context, occurrence.country)? != occurrence.slot {
                    return Err("carrier occurrence country and native slot disagree".into());
                }
                let row = registration(context, id, occurrence.slot)?;
                Ok::<_, String>((row, planes(context, &row.wings)?))
            })();
            match country {
                Ok((row, count)) => {
                    total = total.map(|total| total.wrapping_add(count));
                    if tier > 2 {
                        let text = country_groups(
                            context,
                            row,
                            occurrence.country,
                            base.kind,
                            mission,
                            base.state.is_some(),
                        )
                        .and_then(|groups| {
                            if groups.is_empty() {
                                return Ok(groups);
                            }
                            let tag = tag(context, occurrence.country)?;
                            let name = context.country_name(occurrence.slot)?;
                            Ok(full_country_header(tag, &name) + &groups)
                        });
                        match text {
                            Ok(text) if !text.is_empty() => countries.push(text),
                            Ok(_) => (),
                            Err(reason) => refuse(out, "carrier country wing groups", reason),
                        }
                    } else {
                        let text = (|| {
                            let estimate = context
                                .vision
                                .air_count_range(
                                    controller,
                                    count,
                                    seed(context, occurrence.slot)?,
                                    context.frame.hour,
                                )
                                .ok_or("carrier country count estimate is unavailable")?;
                            if estimate.0[1] <= 0 {
                                return Ok(String::new());
                            }
                            let amount = count_text(estimate.0, true);
                            let name = context.country_name(occurrence.slot)?;
                            let mut text = localise(
                                context.loc,
                                "AIRWING_COUNTRY_HIDDEN",
                                &[
                                    ("COUNTRY", Arg::Text(&name)),
                                    ("AMOUNT", Arg::Text(&amount)),
                                ],
                            )?;
                            text.push('\n');
                            Ok::<_, String>(text)
                        })();
                        match text {
                            Ok(text) if !text.is_empty() => countries.push(text),
                            Ok(_) => (),
                            Err(reason) => refuse(out, "carrier country count estimate", reason),
                        }
                    }
                }
                Err(reason) => {
                    refuse(out, "carrier registered-country planes", reason.clone());
                    total = Err(reason);
                }
            }
        }
        total
    })();
    if tier < 3 {
        let title = (|| {
            let estimate = context
                .vision
                .air_count_range(
                    controller,
                    totals?,
                    seed(context, numeric_id)?,
                    context.frame.hour,
                )
                .ok_or("carrier total count estimate is unavailable")?;
            low_header(context.loc, base.kind, &name?, Some(estimate), "")
        })();
        append(out, context, false, "carrier estimated header", title);
        if !countries.is_empty() {
            out.title.push_str("\n\n");
            for country in countries {
                append_country(out, context, country);
            }
        }
        return;
    }
    let positive_total = totals.as_ref().is_ok_and(|&total| total > 0);
    match (name, totals) {
        (Ok(name), Ok(total)) => {
            let title = if base.state.is_some() {
                state_header(context, base, &name, total)
            } else {
                full_header(context.loc, base.kind, &name, total, base.capacity, "")
            }
            .map(|mut title| {
                title.pop();
                title
            });
            append(out, context, false, "carrier full header", title);
        }
        (name, total) => {
            append(
                out,
                context,
                false,
                "carrier base header",
                name.and_then(|name| base_header(context.loc, base.kind, &name)),
            );
            append(
                out,
                context,
                false,
                "carrier occupancy",
                total
                    .map_err(|reason| format!("carrier total planes are unknown: {reason}"))
                    .and_then(|total| occupancy(context.loc, base.kind, total, base.capacity)),
            );
        }
    }
    if positive_total {
        for country in countries {
            append_country(out, context, country);
        }
    }
    out.title.push('\n');
    if base.kind == 1 {
        return;
    }
    match context.vision.shares_vision_or_fog(controller) {
        Ok(true) if base.state.is_some() => state_fuel(context, id, out),
        Ok(true) => footer(context, id, out),
        Ok(false) => (),
        Err(reason) => refuse(out, "carrier fuel gate", reason.describe()),
    }
}

fn state_header(
    context: &Context<'_>,
    base: &AirBaseRow,
    name: &str,
    planes: i32,
) -> Result<String, String> {
    let (level, damaged) = state_levels(context, base, false)?;
    state_header_text(
        context.loc,
        base.kind,
        name,
        level,
        damaged,
        planes,
        base.capacity,
    )
}

fn state_levels(
    context: &Context<'_>,
    base: &AirBaseRow,
    rocket: bool,
) -> Result<(i32, i32), String> {
    let state = base.state.ok_or("state air-base has no state")?;
    let content = context
        .content
        .ok_or("air-base building content unavailable")?;
    let rows = context
        .frame
        .complete::<tables::StateBuildings>()
        .map_err(|e| e.to_string())?;
    let tokens = dashboard_text::table_access::TokenNames::new(context.frame)
        .map_err(|e| e.to_string())?;
    let mut level = 0_i32;
    let mut damaged = 0_i32;
    for kind in content.building_facts.ordered.iter().filter(|kind| {
        if rocket {
            kind.rocket_launch_capacity > 0
        } else {
            kind.air_base
        }
    }) {
        for row in rows.iter().filter(|row| row.location == state) {
            let spelling = tokens.name(row.building_type).map_err(|e| e.to_string())?;
            let keys = content.building_facts.keys.keys(spelling);
            if !keys.iter().any(|key| key == &kind.name) {
                continue;
            }
            if keys.len() != 1
                || content
                    .building_facts
                    .ordered
                    .iter()
                    .filter(|other| other.name == kind.name)
                    .count()
                    != 1
            {
                return Err(format!(
                    "air-base building {} has ambiguous recorded template identity",
                    kind.name
                ));
            }
            level = level.wrapping_add(i32::from(row.level));
            damaged = damaged.wrapping_add(i32::from(row.level.wrapping_sub(row.healthy_level)));
        }
    }
    Ok((level, damaged))
}

fn state_header_text(
    loc: &Localisation,
    kind: i32,
    name: &str,
    level: i32,
    damaged: i32,
    planes: i32,
    capacity: i32,
) -> Result<String, String> {
    let mut text = localise(
        loc,
        "AIR_BASE_LEVEL",
        &[("NAME", Arg::Text(name)), ("VAL", Arg::Int32(level))],
    )?;
    ensure_newlines(&mut text, 2);
    text.push_str(&occupancy(loc, kind, planes, capacity)?);
    if damaged > 0 {
        text.push_str(&localise(loc, "AIRBASE_CAPACITY_LIMITED_BY_DAMAGE", &[])?);
        text.push('\n');
    }
    text.push('\n');
    Ok(text)
}

fn rocket_summary(context: &Context<'_>, id: u64, out: &mut Tooltip) {
    let base = context
        .frame
        .complete::<tables::AirBases>()
        .ok()
        .and_then(|rows| rows.iter().find(|row| row.id == id));
    let Some(base) = base else {
        return refuse(out, "rocket-site summary", "rocket base unavailable");
    };
    let title = host_name(context, base).and_then(|name| {
        state_levels(context, base, true).and_then(|(level, _)| {
            localise(
                context.loc,
                "ROCKET_SITE_LEVEL",
                &[("NAME", Arg::Text(&name)), ("VAL", Arg::Int32(level))],
            )
        })
    });
    append(
        out,
        context,
        false,
        "rocket-site header",
        title.map(|text| text + "\n"),
    );
    let inventory = (|| {
        let order = base
            .carrier
            .require("AirBases.carrier")?
            .as_ref()
            .and_then(|value| value.registered_countries.as_deref())
            .ok_or("rocket-site dense country order unavailable")?;
        let mut countries = Vec::new();
        let mut total = 0_i32;
        for occurrence in order {
            if slot(context, occurrence.country)? != occurrence.slot {
                return Err(
                    "rocket-site dense country reference differs from its indexed slot".to_owned(),
                );
            }
            let registered = registration(context, id, occurrence.slot)?;
            let count = planes(context, &registered.wings)?;
            total = total.wrapping_add(count);
            countries.push((occurrence, registered));
        }
        Ok((total, countries))
    })();
    let (total, countries) = match inventory {
        Ok(value) => value,
        Err(why) => return refuse(out, "rocket-site occupancy and groups", why),
    };
    let colour = if base.capacity < total { 'R' } else { 'G' };
    let value = format!("\u{11}{colour}{total}\u{11}!");
    let maximum = format!("\u{11}{colour}{}\u{11}!", base.capacity);
    append(
        out,
        context,
        false,
        "rocket-site capacity",
        localise(
            context.loc,
            "ROCKET_SITE_CAPACITY",
            &[("VAL", Arg::Text(&value)), ("MAX", Arg::Text(&maximum))],
        )
        .map(|text| text + "\n"),
    );
    if total <= 0 {
        return;
    }
    for (occurrence, registered) in countries {
        let groups = (|| {
            let mut groups = BTreeMap::<(String, String), i32>::new();
            for &id in &registered.wings {
                let wing = wing(context, id)?;
                let status = if wing.mission_mask != 0 {
                    let mission = mission_key(wing.mission_mask)
                        .map(|key| localise(context.loc, key, &[]))
                        .transpose()?
                        .unwrap_or_default();
                    localise(
                        context.loc,
                        "AIRWING_MISSION_WING_STATUS_MISSION",
                        &[("MIS", Arg::Text(&mission))],
                    )?
                } else {
                    let raid = wing
                        .assigned_to_raid()
                        .ok_or("rocket-site wing raid liveness unavailable")?;
                    localise(
                        context.loc,
                        if raid {
                            "AIRWING_MISSION_WING_STATUS_RAID"
                        } else {
                            "AIRWING_MISSION_WING_STATUS_IDLE"
                        },
                        &[],
                    )?
                };
                if slot(context, wing.owner)? != occurrence.slot {
                    return Err("rocket-site wing pool owner differs from its container".into());
                }
                let index = wing
                    .pool_subunit
                    .require("AirWings.pool_subunit")?
                    .as_ref()
                    .ok_or("rocket-site wing pool definition unavailable")?;
                let (name, _) = context
                    .units
                    .as_ref()
                    .map_err(Clone::clone)?
                    .subunit(*index)?;
                let name = wing_short_name(context.loc, tag(context, occurrence.country)?, name)?;
                let count = groups.entry((name, status)).or_default();
                *count = count.wrapping_add(1);
            }
            let mut text = String::new();
            for ((name, status), count) in groups {
                text.push_str(&localise(
                    context.loc,
                    if count == 1 {
                        "AIRWING_MISSION_WINGS_STATUS_1"
                    } else {
                        "AIRWING_MISSION_WINGS_STATUS_2"
                    },
                    &[
                        ("NUM", Arg::Int32(count)),
                        ("NAME", Arg::Text(&name)),
                        ("STATUS", Arg::Text(&status)),
                    ],
                )?);
            }
            Ok::<_, String>(text)
        })();
        append(
            out,
            context,
            false,
            "rocket-site wing status groups",
            groups,
        );
    }
}

fn state_fuel(context: &Context<'_>, base: u64, out: &mut Tooltip) {
    fuel_footer(context, base, true, out);
}

fn footer(context: &Context<'_>, base: u64, out: &mut Tooltip) {
    fuel_footer(context, base, false, out);
}

fn fuel_footer(context: &Context<'_>, base: u64, state: bool, out: &mut Tooltip) {
    let label = |carrier, land| if state { land } else { carrier };
    let row = match optional_registration(context, base, context.vision.ours()) {
        Ok(Some(row)) => row,
        Ok(None) => return,
        Err(reason) => {
            refuse(
                out,
                label(
                    "carrier viewer fuel container",
                    "state air-base fuel container",
                ),
                reason,
            );
            return;
        }
    };
    if state {
        let header = (|| {
            let allocated = row
                .fuel_allocated_raw
                .require("AirBaseRegistrations.fuel_allocated_raw")?
                .ok_or("state air-base allocated fuel unavailable")?;
            let demand = row
                .fuel_demand_raw
                .require("AirBaseRegistrations.fuel_demand_raw")?
                .ok_or("state air-base demanded fuel unavailable")?;
            fuel_header(context.loc, allocated, demand)
        })();
        append(out, context, false, "state air-base fuel header", header);
    }
    let inputs = row
        .carrier
        .require("AirBaseRegistrations.carrier")
        .and_then(|value| {
            let inputs = value.as_ref().ok_or_else(|| {
                "carrier viewer fuel inputs were unreadable when recorded".to_owned()
            })?;
            if slot(context, inputs.country)? != row.slot {
                return Err("carrier viewer fuel country disagrees with its indexed slot".into());
            }
            Ok(inputs)
        });
    let inputs = match inputs {
        Ok(inputs) => inputs,
        Err(reason) => {
            refuse(
                out,
                label("carrier viewer fuel inputs", "state air-base fuel inputs"),
                reason,
            );
            fuel_description(context, out);
            return;
        }
    };
    if !state {
        let header = (|| {
            let allocated = inputs
                .fuel_allocated_raw
                .ok_or("carrier allocated fuel was unreadable when recorded")?;
            let demand = inputs
                .fuel_demand_raw
                .ok_or("carrier demanded fuel was unreadable when recorded")?;
            fuel_header(context.loc, allocated, demand)
        })();
        append(out, context, false, "carrier fuel header", header);
    }
    let inventory = match pools(row) {
        Ok(pools) => pools,
        Err(reason) => {
            refuse(
                out,
                label(
                    "carrier fuel pool inventory",
                    "state air-base fuel pool inventory",
                ),
                reason,
            );
            fuel_description(context, out);
            return;
        }
    };
    let mut groups = BTreeMap::<i32, Vec<&CarrierAirPool>>::new();
    let mut state_fuel = super::air_fuel::Reader::new(context);
    let mut amount = |pool: &CarrierAirPool, maximum: bool| -> Result<i64, String> {
        if state {
            if pool.wing_count == 0 {
                return Ok(0);
            }
            let bases = context
                .frame
                .complete::<tables::AirBases>()
                .map_err(|e| e.to_string())?;
            let base = bases
                .binary_search_by_key(&base, |row| row.id)
                .ok()
                .map(|index| &bases[index])
                .ok_or("state Air fuel base unavailable")?;
            return state_fuel.pool(base, row, pool, maximum);
        }
        (if maximum {
            pool.maximum_fuel_raw
        } else {
            pool.current_fuel_raw
        })
        .ok_or_else(|| {
            format!(
                "carrier subtype {} {} fuel was unreadable when recorded",
                pool.type_index,
                if maximum { "maximum" } else { "current" }
            )
        })
    };
    for pool in inventory {
        groups.entry(pool.type_index).or_default().push(pool);
    }
    for maximum in [false, true] {
        if maximum {
            ensure_newlines(&mut out.title, 2);
            let total = inventory.iter().try_fold(0_i64, |sum, pool| {
                amount(pool, true).map(|value| sum.wrapping_add(value))
            });
            append(
                out,
                context,
                false,
                label(
                    "carrier maximum fuel total",
                    "state air-base maximum fuel total",
                ),
                total.and_then(|total| maximum_header(context.loc, total)),
            );
        }
        for pools in groups.values() {
            let line = (|| {
                let first = pools[0];
                let mut count = 0_i32;
                let mut fuel = 0_i64;
                for pool in pools {
                    count = count.wrapping_add(planes(context, pool_ids(row, pool))?);
                    let value = amount(pool, maximum)?;
                    fuel = fuel.wrapping_add(value);
                }
                let (name, category) = context
                    .units
                    .as_ref()
                    .map_err(Clone::clone)?
                    .subunit(first.subunit_index)?;
                fuel_line(context.loc, count, name, category, context.nato, fuel)
            })();
            append(
                out,
                context,
                false,
                if maximum {
                    label(
                        "carrier pool maximum fuel",
                        "state air-base pool maximum fuel",
                    )
                } else {
                    label(
                        "carrier pool current fuel",
                        "state air-base pool current fuel",
                    )
                },
                line,
            );
        }
    }
    fuel_description(context, out);
}

fn fuel_description(context: &Context<'_>, out: &mut Tooltip) {
    ensure_newlines(&mut out.title, 2);
    append(
        out,
        context,
        true,
        "carrier maximum fuel description",
        localise(context.loc, "FUEL_DAILY_REQUIRED_MAX_DESC_NAVY", &[]),
    );
}


use super::*;
use replay_data::{
    rows::CountryCounterInputRow, rows::FleetCounterInputRow, rows::TaskForceCounterInputRow,
    rows::TaskForceRow,
};
use viewer_native_gui::counter_hovers::task_force::{Control, Hover};
use viewer_unit_reads::counter_order;
use viewer_foundation::tooltip_text::ensure_newlines;

fn force<'a>(context: &Context<'a>, id: u64) -> Result<Option<&'a TaskForceRow>, String> {
    let rows = context
        .frame
        .complete::<tables::TaskForces>()
        .map_err(|e| e.to_string())?;
    Ok(rows
        .binary_search_by_key(&id, |row| row.id)
        .ok()
        .map(|index| &rows[index]))
}

fn inputs<'a>(context: &Context<'a>, id: u64) -> Result<&'a TaskForceCounterInputRow, String> {
    let rows = context
        .frame
        .complete::<tables::TaskForceCounterInputs>()
        .map_err(|e| e.to_string())?;
    rows.binary_search_by_key(&id, |row| row.task_force)
        .map(|index| &rows[index])
        .map_err(|_| format!("TaskForceCounterInputs task force {id} is absent"))
}

fn fleet<'a>(context: &Context<'a>, id: u64) -> Result<&'a FleetCounterInputRow, String> {
    let rows = context
        .frame
        .complete::<tables::FleetCounterInputs>()
        .map_err(|e| e.to_string())?;
    rows.binary_search_by_key(&id, |row| row.fleet)
        .map(|index| &rows[index])
        .map_err(|_| format!("FleetCounterInputs fleet {id} is absent"))
}

#[derive(Default)]
struct Any {
    found: bool,
    unknown: Option<String>,
}

impl Any {
    fn add(&mut self, term: Result<bool, String>) {
        match term {
            Ok(value) => self.found |= value,
            Err(reason) => {
                self.unknown.get_or_insert(reason);
            }
        }
    }

    fn result(self) -> Result<bool, String> {
        if self.found {
            Ok(true)
        } else {
            self.unknown.map_or(Ok(false), Err)
        }
    }
}

pub(super) fn specific(context: &Context<'_>, input: &Hover) -> Option<Tooltip> {
    let mut out = Tooltip::default();
    match input.control {
        Control::NoOrders => {
            let mut missing = Any::default();
            for &id in input.members.iter() {
                missing.add((|| {
                    let Some(force) = force(context, id)? else {
                        return Ok(false);
                    };
                    if !counter_inputs::needs_regions(force.mission) {
                        return Ok(false);
                    }
                    Ok(inputs(context, id)?.mission_region_count == 0)
                })());
                if missing.found {
                    break;
                }
            }
            let text = missing.result().and_then(|missing| {
                if missing {
                    localise(context.loc, "ARMY_NAVIES_MISSION_NO_REGIONS", &[])
                } else {
                    Ok(String::new())
                }
            });
            super::append(&mut out, context, false, "task force no orders", text);
        }
        Control::Carrier => carrier(context, &input.members, &mut out),
        Control::Pride => {
            if !pride(context, input, &mut out) {
                return None;
            }
        }
        _ => return None,
    }
    Some(out)
}

fn invalid_orders<'a>(
    context: &Context<'_>,
    input: &Hover,
    mut aggression: impl FnMut() -> Result<&'a [i64], String>,
    out: &mut Tooltip,
) {
    let mut hold_fire = Any::default();
    let mut idle = Any::default();
    for &id in input.members.iter() {
        let member = force(context, id).and_then(|force| {
            let Some(force) = force else { return Ok(None) };
            if !matches!(force.mission, 2 | 3) && (force.mission != 0 || force.fleet == 0) {
                return Ok(None);
            }
            Ok(Some((force, inputs(context, id)?)))
        });
        let (force, operands) = match member {
            Ok(Some(member)) => member,
            Ok(None) => continue,
            Err(reason) => {
                hold_fire.add(Err(reason.clone()));
                idle.add(Err(reason));
                continue;
            }
        };
        if operands.repair_parent != 0 {
            continue;
        }
        if !hold_fire.found {
            hold_fire.add(if !matches!(force.mission, 2 | 3) {
                Ok(false)
            } else if operands.running_away != 0 {
                Ok(true)
            } else {
                aggression().and_then(|values| {
                    counter_inputs::engagement_refused(
                        0,
                        operands.engagement_rule,
                        force.mission,
                        values,
                    )
                    .ok_or_else(|| {
                        format!(
                            "NNavy.AGGRESSION_SETTINGS_VALUES has no engagement rule {}",
                            operands.engagement_rule
                        )
                    })
                })
            });
        }
        if !idle.found {
            idle.add(if force.mission != 0 || force.fleet == 0 {
                Ok(false)
            } else {
                fleet(context, force.fleet).map(|fleet| fleet.mission_region_count != 0)
            });
        }
    }
    match hold_fire.result() {
        Ok(true) => {
            for key in [
                "SHIP_ENGAGEMENT_MAP_ICON",
                "SHIP_ENGAGEMENT_BUTTON_HOLD_FIRE_DESC",
            ] {
                super::append(
                    out,
                    context,
                    false,
                    "task force engagement",
                    localise(context.loc, key, &[]),
                );
            }
        }
        Ok(false) => (),
        Err(reason) => refuse(out, "task force engagement", reason),
    }
    match idle.result() {
        Ok(true) => super::append(
            out,
            context,
            false,
            "task force idle mission",
            localise(context.loc, "ARMY_NAVIES_MISSION_IDLE", &[]),
        ),
        Ok(false) => (),
        Err(reason) => refuse(out, "task force idle mission", reason),
    }
}

fn pride(context: &Context<'_>, input: &Hover, out: &mut Tooltip) -> bool {
    for &id in input.members.iter() {
        let chosen: Result<Option<&CountryCounterInputRow>, String> = (|| {
            let Some(force) = force(context, id)? else {
                return Ok(None);
            };
            let slot = context.slot(force.roster_owner)?;
            let roster = context
                .frame
                .complete::<tables::Countries>()
                .map_err(|e| e.to_string())?;
            let raw = roster
                .iter()
                .find(|country| country.canonical_slot == slot)
                .map(|country| country.id)
                .ok_or_else(|| format!("Countries canonical slot {slot} is absent"))?;
            let countries = context
                .frame
                .complete::<tables::CountryCounterInputs>()
                .map_err(|e| e.to_string())?;
            let country = countries
                .binary_search_by_key(&raw, |row| row.country)
                .map(|index| &countries[index])
                .map_err(|_| format!("CountryCounterInputs country {raw} is absent"))?;
            if country.pride_of_the_fleet == 0 {
                return Ok(None);
            }
            let ships = context
                .frame
                .complete::<tables::Ships>()
                .map_err(|e| e.to_string())?;
            let ship = ships
                .binary_search_by_key(&country.pride_of_the_fleet, |row| row.id)
                .ok()
                .map(|index| &ships[index]);
            let present = counter_inputs::pride(
                id,
                Some(country.pride_of_the_fleet),
                |_| ship.map(|ship| ship.task_force),
                true,
            )
            .expect("complete ship census");
            Ok(present.then_some(country))
        })();
        match chosen {
            Ok(None) => (),
            Ok(Some(country)) => {
                super::append(
                    out,
                    context,
                    false,
                    "task force pride name",
                    pride_name(context, country, id),
                );
                return true;
            }
            Err(reason) => {
                refuse(out, "task force pride", reason);
                return true;
            }
        }
    }
    false
}

pub(super) fn pride_name(
    context: &Context<'_>,
    country: &CountryCounterInputRow,
    task_force: u64,
) -> Result<String, String> {
    let bytes = country
        .pride_name
        .require("CountryCounterInputs.pride_name")?
        .as_ref()
        .ok_or_else(|| {
            format!(
                "CountryCounterInputs.pride_name for ship {} was unreadable when recorded",
                country.pride_of_the_fleet
            )
        })?;
    let name = dashboard_text::scripted_text::stored_text(
        context.loc,
        context.recorded_language,
        bytes,
        "pride ship retained name",
    )?;
    let navy_name = dashboard_text::unit_names::task_force_name(
        inputs(context, task_force)?,
        context.loc,
        context.recorded_language,
    )?;
    localise(
        context.loc,
        "SPECIFIC_NAVY_CONTAINS_PRIDE_OF_FLEET",
        &[
            ("NAVY_NAME", Arg::Text(&navy_name)),
            ("NAME", Arg::Text(&name)),
        ],
    )
}

pub(super) fn carrier(context: &Context<'_>, members: &[u64], out: &mut Tooltip) {
    let ships = context
        .frame
        .complete::<tables::Ships>()
        .map_err(|e| e.to_string());
    let models = context
        .frame
        .complete::<tables::ShipModels>()
        .map_err(|e| e.to_string());
    let registrations = context
        .frame
        .complete::<tables::AirBaseRegistrations>()
        .map_err(|e| e.to_string());
    for &id in members {
        let bases = (|| {
            if force(context, id)?.is_none() {
                return Ok(Vec::new());
            }
            let ships = ships.as_ref().map_err(Clone::clone)?;
            let mut roster = Vec::new();
            for ship in ships.iter().filter(|ship| ship.task_force == id) {
                let models = models.as_ref().map_err(Clone::clone)?;
                let model = models
                    .binary_search_by_key(&ship.id, |row| row.ship)
                    .map(|index| &models[index])
                    .map_err(|_| format!("ShipModels ship {} is absent", ship.id))?;
                let operands = model.counter.as_ref().ok_or_else(|| {
                    format!(
                        "ShipModels ship {} carrier and roster operands were not recorded",
                        ship.id
                    )
                })?;
                roster.push((operands.roster_ordinal, model));
            }
            roster.sort_by_key(|(ordinal, _)| *ordinal);
            let mut bases = Vec::new();
            for (_, ship) in roster {
                if !counter_order::is_carrier(ship).expect("counter operands checked") {
                    continue;
                }
                let base = ship
                    .counter
                    .as_ref()
                    .expect("counter operands checked")
                    .carrier_air_base;
                if base == 0 {
                    continue;
                }
                let registrations = registrations.as_ref().map_err(Clone::clone)?;
                let key = (base, context.vision.ours());
                if registrations
                    .binary_search_by_key(&key, |row| (row.base, row.slot))
                    .is_ok()
                {
                    bases.push(base);
                }
            }
            Ok::<_, String>(bases)
        })();
        match bases {
            Ok(bases) => {
                for base in bases {
                    super::carrier_summary::summary(context, base, out);
                }
            }
            Err(reason) => refuse(out, "task force carrier admission", reason),
        }
    }
}

pub(super) fn append(context: &Context<'_>, input: &Hover, out: &mut Tooltip) {
    match input.control {
        Control::InvalidOrders => {
            invalid_orders(
                context,
                input,
                || {
                    context
                        .content
                        .map(|content| content.aggression.as_slice())
                        .ok_or_else(|| "recorded counter content is unavailable".into())
                },
                out,
            );
        }
        Control::Supply if !input.coarse => {
            let permitted = (|| {
                let Some(&first) = input.members.first() else {
                    return Ok(false);
                };
                let Some(force) = force(context, first)? else {
                    return Ok(false);
                };
                let owner = context.slot(force.roster_owner)?;
                context
                    .vision
                    .shares_vision_proven(owner)
                    .map_err(|e| e.describe())
            })();
            match permitted {
                Ok(true) => {
                    let members = input.members.iter().filter_map(|&id| match force(context, id) {
                        Ok(None) => None,
                        Err(reason) => Some(Err(reason)),
                        Ok(Some(_)) => Some((|| {
                            inputs(context, id)?.supply.require("TaskForceCounterInputs.supply")?
                                .as_ref().ok_or_else(|| format!(
                                    "TaskForceCounterInputs.supply task force {id} was unreadable when recorded"))
                        })()),
                    }).collect::<Vec<_>>();
                    let mut result = Tooltip::default();
                    super::supply::member_footer(context, &members, &mut result);
                    if !result.body.is_empty() {
                        ensure_newlines(&mut out.title, 2);
                        out.title.push_str(&result.body);
                    }
                    for (reason, count) in result.refused {
                        *out.refused.entry(reason).or_default() += count;
                    }
                }
                Ok(false) => (),
                Err(reason) => refuse(out, "task force supply detail", reason),
            }
        }
        _ => (),
    }
}

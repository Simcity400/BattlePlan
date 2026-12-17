
use super::*;
use content_reader_script::sub_units::SubUnits;
use replay_data::{rows::ShipModelRow, rows::ShipRow, rows::TaskForceRow};
use viewer_unit_reads::counter_order;
use viewer_runtime::msvc_stable_sort::sort;
use viewer_unit_reads::naval_count_approx;

struct Member<'a> {
    force: &'a TaskForceRow,
    owner: u32,
    visibility: u16,
}

fn members<'a>(context: &Context<'a>, ids: &[u64]) -> Result<Vec<Member<'a>>, String> {
    let rows = context
        .frame
        .complete::<tables::TaskForces>()
        .map_err(|e| e.to_string())?;
    ids.iter()
        .filter_map(|&id| {
            rows.binary_search_by_key(&id, |row| row.id)
                .ok()
                .map(|index| (id, &rows[index]))
        })
        .map(|(id, force)| {
            let owner = context.slot(force.roster_owner)?;
            let visibility = context
                .vision
                .navy_byte_known(id, owner)
                .ok_or_else(|| format!("task force {id} naval intel is unavailable"))?;
            Ok(Member {
                force,
                owner,
                visibility,
            })
        })
        .collect()
}

fn line(context: &Context<'_>, key: &str, args: &[(&str, Arg<'_>)]) -> Result<String, String> {
    localise(context.loc, key, args).map(|text| format!("{text}\n"))
}

pub(super) fn append(context: &Context<'_>, ids: &[u64], coarse: bool, out: &mut Tooltip) {
    if ids.is_empty() {
        return;
    }
    let members = match members(context, ids) {
        Ok(members) => members,
        Err(reason) => {
            refuse(out, "task force summary admission", reason);
            return;
        }
    };
    if coarse {
        append_coarse(context, &members, out);
    } else {
        append_detail(context, &members, out);
    }
}

fn append_coarse(context: &Context<'_>, members: &[Member<'_>], out: &mut Tooltip) {
    let known = members
        .iter()
        .filter(|member| member.visibility >= 250)
        .collect::<Vec<_>>();
    if known.len() < members.len() {
        super::append(
            out,
            context,
            false,
            "coarse naval unknown",
            line(
                context,
                if known.is_empty() {
                    "COARSE_COUNTER_UNKNOWN_UNITS"
                } else {
                    "COARSE_COUNTER_KNOWN_UNITS"
                },
                &[],
            ),
        );
    }
    if known.is_empty() {
        return;
    }
    let text = (|| {
        let ships = context
            .frame
            .complete::<tables::Ships>()
            .map_err(|e| e.to_string())?;
        let count = known.iter().fold(0_i32, |total, member| {
            total.wrapping_add(
                ships
                    .iter()
                    .filter(|ship| ship.task_force == member.force.id)
                    .count() as i32,
            )
        });
        line(
            context,
            "COARSE_COUNTER_NAVIES_DESC",
            &[
                ("SHIPS", Arg::Int32(count)),
                ("NAVIES", Arg::Int32(known.len() as i32)),
            ],
        )
    })();
    super::append(out, context, false, "coarse naval counts", text);
}

fn name(context: &Context<'_>, id: u64) -> Result<String, String> {
    let rows = context
        .frame
        .complete::<tables::TaskForceCounterInputs>()
        .map_err(|e| e.to_string())?;
    let row = rows
        .binary_search_by_key(&id, |row| row.task_force)
        .map(|index| &rows[index])
        .map_err(|_| format!("TaskForceCounterInputs task force {id} is absent"))?;
    dashboard_text::unit_names::task_force_name(row, context.loc, context.recorded_language)
}

fn models<'a>(
    context: &Context<'a>,
    ships: &[&'a ShipRow],
) -> Result<Vec<(&'a ShipRow, &'a ShipModelRow)>, String> {
    if ships.is_empty() {
        return Ok(Vec::new());
    }
    let rows = context
        .frame
        .complete::<tables::ShipModels>()
        .map_err(|e| e.to_string())?;
    ships
        .iter()
        .map(|&ship| {
            let model = rows
                .binary_search_by_key(&ship.id, |row| row.ship)
                .map(|index| &rows[index])
                .map_err(|_| format!("ShipModels ship {} is absent", ship.id))?;
            if model.counter.is_none() {
                return Err(format!("ship {} counter operands are unrecorded", ship.id));
            }
            Ok((ship, model))
        })
        .collect()
}

fn header(
    context: &Context<'_>,
    member: &Member<'_>,
    total: i32,
    ships: &Result<Vec<(&ShipRow, &ShipModelRow)>, String>,
) -> Result<String, String> {
    let capitals = ships
        .as_ref()
        .map_err(Clone::clone)?
        .iter()
        .fold(0_i32, |count, (_, model)| {
            count.wrapping_add(i32::from(
                counter_order::is_capital(model).expect("counter operands admitted"),
            ))
        });
    let (count, capital_count) = if member.visibility >= 250 {
        (total.to_string(), capitals.to_string())
    } else {
        let defines = &context
            .content
            .ok_or("naval count content is unavailable")?
            .naval_counts;
        (
            naval_count_approx::format_count(
                total,
                member.force.id,
                member.visibility,
                false,
                total,
                defines,
            ),
            naval_count_approx::format_count(
                capitals,
                member.force.id,
                member.visibility,
                true,
                total,
                defines,
            ),
        )
    };
    let navy = name(context, member.force.id)?;
    let country = context.country_name(member.owner)?;
    line(
        context,
        "MAP_ICON_NAVY_SHIPS",
        &[
            ("NAVY", Arg::Text(&navy)),
            ("COUNTRY", Arg::Text(&country)),
            ("VALUE", Arg::Text(&count)),
            ("VALUE2", Arg::Text(&capital_count)),
        ],
    )
}

fn ship_type(sub_units: &SubUnits, model: &ShipModelRow) -> Result<(i32, String), String> {
    let index = model
        .subunit_index
        .require("ShipModels.subunit_index")?
        .ok_or_else(|| format!("ship {} copied sub-unit index is unreadable", model.ship))?;
    let name = if index == 0 {
        String::new()
    } else {
        sub_units
            .name(index as u32)
            .ok_or_else(|| format!("ship {} sub-unit index {index} has no name", model.ship))??
            .to_owned()
    };
    Ok((index, name))
}

fn type_database(sub_units: &SubUnits) -> Result<&SubUnits, String> {
    if sub_units.registered().any(|name| name.contains(&0)) {
        return Err("sub-unit registration with embedded-NUL keys is unsupported".into());
    }
    Ok(sub_units)
}

struct Group<'a> {
    hull: counter_order::Hull<'a>,
    name: String,
    lower: i32,
    upper: i32,
}

fn grouped<'a>(
    context: &Context<'a>,
    member: &Member<'_>,
    ships: &[(&'a ShipRow, &'a ShipModelRow)],
) -> Result<BTreeMap<i32, Group<'a>>, String> {
    if ships.is_empty() {
        return Ok(BTreeMap::new());
    }
    let content = context.content.ok_or("ship type content is unavailable")?;
    let sub_units = type_database(content.sub_units.as_deref().map_err(Clone::clone)?)?;
    let mut roster = ships.to_vec();
    roster.sort_by_key(|(_, model)| model.counter.as_ref().expect("admitted").roster_ordinal);
    let mut groups = BTreeMap::<i32, Group<'a>>::new();
    for (ship, model) in roster {
        let (index, name) = ship_type(sub_units, model)?;
        let group = groups.entry(index).or_insert_with(|| Group {
            hull: counter_order::Hull {
                strength: ship.strength,
                model,
            },
            name,
            lower: 0,
            upper: 0,
        });
        group.lower = group.lower.wrapping_add(1);
    }
    for group in groups.values_mut() {
        (group.lower, group.upper) = type_range(
            group.lower,
            member.visibility,
            member.force.id,
            group.hull.model.formation_flags,
            ships.len() as i32,
            &content.naval_counts,
        );
    }
    Ok(groups)
}

fn type_range(
    count: i32,
    visibility: u16,
    force: u64,
    flags: u64,
    total_ships: i32,
    defines: &naval_count_approx::Defines,
) -> (i32, i32) {
    if visibility >= 250 {
        return (count, count);
    }
    let minimum = if flags & counter_order::CAPITAL_FLAG != 0 {
        if total_ships > 3 {
            defines.medium_min_capitals
        } else {
            0
        }
    } else {
        defines.medium_min_ships
    };
    naval_count_approx::count_range(
        count,
        defines.medium_half_range_percent,
        minimum,
        (force >> 32) as u32,
    )
}

fn merge_groups<'a>(all: &mut BTreeMap<i32, Group<'a>>, groups: BTreeMap<i32, Group<'a>>) {
    for (index, next) in groups {
        if let Some(group) = all.get_mut(&index) {
            group.lower = group.lower.wrapping_add(next.lower);
            group.upper = group.upper.wrapping_add(next.upper);
        } else {
            all.insert(index, next);
        }
    }
}

fn composition(
    groups: &BTreeMap<i32, Group<'_>>,
    equipment: Result<&content_reader_key_names::equipment::Database, &str>,
) -> Result<String, String> {
    let mut ordered = groups.values().collect::<Vec<_>>();
    let mut missing = None;
    sort(&mut ordered, |a, b| {
        if missing.is_some() {
            return false;
        }
        match counter_order::better_hull(&a.hull, &b.hull, equipment) {
            Ok(less) => less,
            Err(reason) => {
                missing = Some(format!(
                    "ship types {} and {} comparison: {reason}",
                    a.name, b.name
                ));
                false
            }
        }
    });
    if let Some(reason) = missing {
        return Err(reason);
    }
    Ok(ordered
        .into_iter()
        .map(|group| {
            let count = if group.lower == group.upper {
                group.lower.to_string()
            } else {
                format!("{}-{}", group.lower, group.upper)
            };
            format!("{count} \u{13}ship_{}_icon_small|1    ", group.name)
        })
        .collect())
}

fn mean(values: Vec<Result<i64, String>>) -> Result<i64, String> {
    let values = values.into_iter().collect::<Result<Vec<_>, _>>()?;
    Ok(counter_inputs::member_mean(values).expect("exact members are nonempty"))
}

fn append_detail(context: &Context<'_>, members: &[Member<'_>], out: &mut Tooltip) {
    let unknown = members.iter().any(|member| member.visibility < 100);
    let visible = members
        .iter()
        .filter(|member| member.visibility >= 100)
        .collect::<Vec<_>>();
    if visible.is_empty() {
        if unknown {
            super::append(
                out,
                context,
                false,
                "unknown navy",
                localise(context.loc, "UNKNOWN_NAVY_DESC", &[]),
            );
        }
        return;
    }
    let ships = context
        .frame
        .complete::<tables::Ships>()
        .map_err(|e| e.to_string());
    let mut organisations = Vec::new();
    let mut strengths = Vec::new();
    let mut groups = BTreeMap::new();
    let mut composition_error = None;
    for member in visible {
        let roster = ships.as_ref().map_err(Clone::clone).map(|rows| {
            rows.iter()
                .filter(|ship| ship.task_force == member.force.id)
                .collect::<Vec<_>>()
        });
        let hulls = roster
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|ships| models(context, ships));
        let title = roster
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|ships| header(context, member, ships.len() as i32, &hulls));
        super::append(out, context, false, "naval task force header", title);
        if member.visibility >= 250 {
            organisations.push(hulls.as_ref().map_err(Clone::clone).map(|ships| {
                counter_inputs::organisation_ratio(ships.iter().map(|(ship, model)| {
                    (
                        ship.organisation,
                        model
                            .counter
                            .as_ref()
                            .expect("admitted")
                            .maximum_organisation,
                    )
                }))
            }));
            strengths.push(hulls.as_ref().map_err(Clone::clone).map(|ships| {
                counter_inputs::strength_ratio(ships.iter().map(|(ship, model)| {
                    (
                        ship.strength,
                        model.counter.as_ref().expect("admitted").maximum_strength,
                    )
                }))
            }));
        }
        if member.visibility >= 150 {
            match hulls
                .as_ref()
                .map_err(Clone::clone)
                .and_then(|ships| grouped(context, member, ships))
            {
                Ok(next) => merge_groups(&mut groups, next),
                Err(reason) => {
                    composition_error.get_or_insert(reason);
                }
            }
        }
    }
    if !organisations.is_empty() {
        if unknown {
            super::append(
                out,
                context,
                false,
                "additional unknown navy",
                line(context, "ADDITIONAL_UNKNOWN_NAVY_DESC", &[]),
            );
        }
        let org = mean(organisations).and_then(|value| {
            line(
                context,
                "UNIT_AVERAGE_ORG",
                &[("VALUE", Arg::Fixed5(value))],
            )
        });
        super::append(out, context, true, "naval average organisation", org);
        let strength = mean(strengths).and_then(|value| {
            line(
                context,
                "UNIT_AVERAGE_STR",
                &[("VALUE", Arg::Fixed5(value))],
            )
        });
        super::append(out, context, true, "naval average strength", strength);
    }
    if unknown {
        super::append(
            out,
            context,
            true,
            "known ships",
            line(context, "KNOWN_SHIPS", &[]),
        );
    }
    super::append(
        out,
        context,
        true,
        "naval ship composition",
        match composition_error {
            Some(reason) => Err(reason),
            None => composition(
                &groups,
                context
                    .content
                    .map(|content| content.equipment.as_ref())
                    .ok_or("equipment content is unavailable"),
            ),
        },
    );
}

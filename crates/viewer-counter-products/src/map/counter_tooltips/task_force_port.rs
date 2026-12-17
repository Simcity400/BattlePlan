
use super::*;
use viewer_native_gui::counter_hovers::task_force_port::{Control, Hover, Metadata};

fn append_flag(
    context: &Context<'_>,
    out: &mut Tooltip,
    value: Option<bool>,
    body: bool,
    line: &str,
    key: &str,
) {
    match value {
        Some(true) => super::append(out, context, body, line, localise(context.loc, key, &[])),
        Some(false) => (),
        None => refuse(out, line, "retained naval mission operands are unavailable"),
    }
}

fn resolved(context: &Context<'_>, members: &[u64]) -> Result<Vec<u64>, String> {
    if members.is_empty() {
        return Ok(Vec::new());
    }
    let rows = context
        .frame
        .complete::<tables::TaskForces>()
        .map_err(|e| e.to_string())?;
    Ok(members
        .iter()
        .copied()
        .filter(|id| *id != 0 && rows.binary_search_by_key(id, |row| row.id).is_ok())
        .collect())
}

pub(super) fn build(context: &Context<'_>, input: &Hover) -> Tooltip {
    let mut out = Tooltip::default();
    if input.control == Control::Unbound {
        if let Some(authored) = &input.authored {
            authored.fallback(context.loc, context.icons, &mut out);
        }
        return out;
    }
    let members = match resolved(context, &input.members) {
        Ok(members) if members.is_empty() => {
            if let Some(authored) = &input.authored {
                authored.fallback(context.loc, context.icons, &mut out);
            }
            return out;
        }
        Ok(members) => members,
        Err(reason) => {
            refuse(&mut out, "port task force callback admission", reason);
            return out;
        }
    };
    match input.control {
        Control::NoOrders => {
            append_flag(
                context,
                &mut out,
                input.metadata.no_regions,
                false,
                "port task force no orders",
                "ARMY_NAVIES_MISSION_NO_REGIONS",
            );
            return out;
        }
        Control::InvalidOrders => {
            append_flag(
                context,
                &mut out,
                input.metadata.hold_fire,
                false,
                "port task force engagement",
                "SHIP_ENGAGEMENT_MAP_ICON",
            );
            if input.metadata.hold_fire == Some(true) {
                super::append(
                    &mut out,
                    context,
                    true,
                    "port task force engagement description",
                    localise(context.loc, "SHIP_ENGAGEMENT_BUTTON_HOLD_FIRE_DESC", &[]),
                );
            }
            append_flag(
                context,
                &mut out,
                input.metadata.idle,
                false,
                "port task force idle",
                "ARMY_NAVIES_MISSION_IDLE",
            );
            return out;
        }
        Control::Carrier => {
            super::task_force_children::carrier(context, &members, &mut out);
            return out;
        }
        Control::Pride if pride(context, &input.metadata, &mut out) => return out,
        _ => (),
    }
    super::task_force_port_mission::append_searching(
        context,
        members[0],
        input.metadata.visibility,
        &mut out,
    );
    super::task_force_summary::append(context, &members, false, &mut out);
    if context.diagnostics
        && context
            .slot(input.metadata.country)
            .is_ok_and(|slot| slot == context.vision.ours())
    {
        super::naval_management::append(context, &members, &mut out);
    }
    if members.len() == 1 {
        match &input.metadata.enemy {
            Ok(true) => super::task_force_port_mission::append(
                context,
                members[0],
                input.metadata.visibility,
                &mut out,
            ),
            Ok(false) => (),
            Err(reason) => refuse(
                &mut out,
                "port task force mission admission",
                reason.clone(),
            ),
        }
    }
    out
}

fn pride(context: &Context<'_>, metadata: &Metadata, out: &mut Tooltip) -> bool {
    if metadata.pride == Some(false) {
        return false;
    }
    let chosen: Result<Option<(&replay_data::rows::CountryCounterInputRow, u64)>, String> =
        (|| {
            if metadata.pride.is_none() {
                return Err("retained naval mission pride flag is unavailable".to_owned());
            }
            let slot = context.slot(metadata.country)?;
            let countries = context
                .frame
                .complete::<tables::Countries>()
                .map_err(|e| e.to_string())?;
            let raw = countries
                .iter()
                .find(|row| row.canonical_slot == slot)
                .map(|row| row.id)
                .ok_or_else(|| format!("Countries canonical slot {slot} is absent"))?;
            let inputs = context
                .frame
                .complete::<tables::CountryCounterInputs>()
                .map_err(|e| e.to_string())?;
            let country = inputs
                .binary_search_by_key(&raw, |row| row.country)
                .map(|index| &inputs[index])
                .map_err(|_| format!("CountryCounterInputs country {raw} is absent"))?;
            if country.pride_of_the_fleet == 0 {
                return Ok(None);
            }
            let ships = context
                .frame
                .complete::<tables::Ships>()
                .map_err(|e| e.to_string())?;
            Ok(ships
                .binary_search_by_key(&country.pride_of_the_fleet, |row| row.id)
                .ok()
                .map(|index| (country, ships[index].task_force)))
        })();
    match chosen {
        Ok(None) => false,
        Ok(Some((country, task_force))) => {
            super::append(
                out,
                context,
                false,
                "port task force pride name",
                super::task_force_children::pride_name(context, country, task_force),
            );
            true
        }
        Err(reason) => {
            refuse(out, "port task force pride", reason);
            true
        }
    }
}

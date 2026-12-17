
use super::*;
use replay_data::rows::TaskForceMapMotionRow;
use viewer_native_gui::counter_hovers::task_force::Hover;

fn motion<'a>(context: &Context<'a>, id: u64) -> Result<&'a TaskForceMapMotionRow, String> {
    let rows = context
        .frame
        .complete::<tables::TaskForceMapMotion>()
        .map_err(|e| e.to_string())?;
    rows.binary_search_by_key(&id, |row| row.task_force)
        .map(|index| &rows[index])
        .map_err(|_| format!("TaskForceMapMotion task force {id} is absent"))
}

fn append_arrival(
    context: &Context<'_>,
    input: &Hover,
    out: &mut Tooltip,
    query: impl FnOnce(&TaskForceMapMotionRow, bool) -> Result<i64, String>,
) -> Result<bool, String> {
    if input.coarse || (!input.ours && input.hidden) {
        return Ok(false);
    }
    let Some(&first) = input.members.first() else {
        return Ok(false);
    };
    let arrival = (|| {
        let forces = context
            .frame
            .complete::<tables::TaskForces>()
            .map_err(|e| e.to_string())?;
        let force = forces
            .binary_search_by_key(&first, |row| row.id)
            .map(|index| &forces[index])
            .map_err(|_| format!("TaskForces task force {first} is absent"))?;
        if force.route_count < 1 {
            return Ok(None);
        }
        let movement = motion(context, first)?;
        if movement.target != 0 {
            return Ok(None);
        }
        if movement.path.len() != force.route_count as usize {
            return Err(format!(
                "task force {first} ordinary route count does not match its captured path"
            ));
        }
        let last = *movement.path.last().expect("positive matching route count");
        if last == 0 {
            return Ok(None);
        }
        let provinces = context
            .frame
            .complete::<tables::Provinces>()
            .map_err(|e| e.to_string())?;
        if provinces.binary_search_by_key(&last, |row| row.id).is_err() {
            return Ok(None);
        }
        let remaining = query(movement, input.ours)?;
        Ok(Some(counter_eta::map_arrival(remaining)))
    })();
    match arrival {
        Ok(Some(arrival)) => {
            append(
                out,
                context,
                true,
                "task force arrival",
                counter_eta::sentence(context.loc, &arrival, input.ours)
                    .map(|text| format!("{text}\n")),
            );
            Ok(true)
        }
        Ok(None) => Ok(false),
        Err(reason) => {
            refuse(out, "task force arrival", reason.clone());
            Err(reason)
        }
    }
}

pub(super) fn build(
    context: &Context<'_>,
    input: &Hover,
    query: impl FnOnce(&TaskForceMapMotionRow, bool) -> Result<i64, String>,
) -> Tooltip {
    let mut out = Tooltip::default();
    let resolved = input.members.first().map_or(Ok(false), |first| {
        context
            .frame
            .complete::<tables::TaskForces>()
            .map(|rows| rows.binary_search_by_key(first, |row| row.id).is_ok())
            .map_err(|e| e.to_string())
    });
    match resolved {
        Ok(false) => {
            if let Some(authored) = &input.authored {
                authored.fallback(context.loc, context.icons, &mut out);
            }
            return out;
        }
        Err(reason) => {
            refuse(&mut out, "task force representative", reason);
            return out;
        }
        Ok(true) => (),
    }
    if let Some(out) = super::task_force_children::specific(context, input) {
        return out;
    }
    let handled = append_arrival(context, input, &mut out, query);
    super::task_force_summary::append(context, &input.members, input.coarse, &mut out);
    super::task_force_children::append(context, input, &mut out);
    if input.ours && !input.coarse && context.diagnostics {
        super::naval_management::append(context, &input.members, &mut out);
    }
    if !input.coarse
        && let Some(authored) = &input.authored
    {
        match handled {
            Ok(false) => authored.fallback(context.loc, context.icons, &mut out),
            Err(_) => refuse(
                &mut out,
                "authored tooltip dispatch",
                "task force arrival operands are unavailable, so the native handled result is unknown",
            ),
            Ok(true) => (),
        }
    }
    out
}

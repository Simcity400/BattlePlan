use super::*;
fn policy_text(
    row: &replay_data::rows::NavalRepairTaskForceRow,
    loc: &Localisation,
) -> Result<String, String> {
    let key = format!("NAVY_REPAIR_POLICY_{}", row.repair_mode);
    loc.get(&key)
        .ok_or_else(|| format!("Naval repair policy label {key} is unavailable"))?;
    localise(loc, &key, &[]).map(|text| format!("{text}\n"))
}
fn on_off(loc: &Localisation, on: bool) -> Result<String, String> {
    localise(loc, if on { "ENABLED" } else { "DISABLED" }, &[])
}
fn split_text(row: &replay_data::rows::NavalRepairTaskForceRow, loc: &Localisation) -> Result<String, String> {
    let state = on_off(loc, row.repair_split != 0)?;
    localise(loc, "NAVY_REPAIR_POLICY_SPLIT", &[("ON_OFF", Arg::Text(&state))])
}
fn home_base_text(automated: bool, loc: &Localisation) -> Result<String, String> {
    let state = on_off(loc, automated)?;
    localise(loc, "AUTOMATE_HOME_BASE", &[("VALUE", Arg::Text(&state))]).map(|text| format!("{text}\n"))
}
pub(super) fn append(context: &Context<'_>, members: &[u64], out: &mut Tooltip) {
    let settings = match context.frame.complete::<tables::NavalRepairTaskForces>() {
        Ok(rows) => rows,
        Err(why) => {
            refuse(out, "naval repair settings", why.to_string());
            return;
        }
    };
    let tasks = context.frame.complete::<tables::TaskForces>();
    let fleets = context.frame.complete::<tables::NavalRepairFleets>();
    for id in members {
        let setting = settings
            .binary_search_by_key(id, |row| row.task_force)
            .map(|index| &settings[index])
            .map_err(|_| "Naval repair settings are absent for this task force".to_owned());
        match setting {
            Ok(row) => {
                super::append(out, context, true, "naval repair priority", policy_text(row, context.loc));
                super::append(out, context, true, "naval repair split", split_text(row, context.loc));
            }
            Err(why) => refuse(out, "naval repair settings", why),
        }
        if let (Ok(tasks), Ok(fleets)) = (&tasks, &fleets)
            && let Ok(index) = tasks.binary_search_by_key(id, |row| row.id)
            && let Ok(fleet) = fleets.binary_search_by_key(&tasks[index].fleet, |row| row.fleet)
        {
            super::append(out, context, true, "naval home base", home_base_text(fleets[fleet].automated_homebase != 0, context.loc));
        }
        match context
            .frame
            .complete::<tables::NavalTaskForceComposition>()
        {
            Err(why) => refuse(out, "naval intended composition", why.to_string()),
            Ok(rows) => {
                for row in rows
                    .iter()
                    .filter(|row| row.task_force == *id && row.kind == 0)
                {
                    let class = context
                        .content
                        .ok_or_else(|| "Naval class content unavailable".to_owned())
                        .and_then(|content| content.sub_units.as_ref().map_err(Clone::clone))
                        .and_then(|units| {
                            units
                                .name(row.sub_unit as u32)
                                .ok_or_else(|| "Naval class definition unavailable".to_owned())
                        })
                        .and_then(|name| name)
                        .and_then(|name| localise(context.loc, name, &[]));
                    super::append(
                        out,
                        context,
                        true,
                        "naval intended composition",
                        class.map(|class| {
                            format!(
                                "Intended {class}: {} (role preference {})\n",
                                row.amount, row.role
                            )
                        }),
                    );
                }
            }
        }
    }
}

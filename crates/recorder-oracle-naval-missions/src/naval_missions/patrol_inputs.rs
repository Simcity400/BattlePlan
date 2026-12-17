use super::*;
use content_reader_save::{SaveDocument, naval_missions::PatrolMissionFields};
use replay_data::rows::NavalPatrolMissionInputRow;

pub(super) fn bind(
    frame: &DecodedFrame,
    document: &SaveDocument,
    save: &mut Save,
) -> io::Result<()> {
    let rows = frame.complete::<tables::NavalPatrolMissionInputs>()?;
    if rows.is_empty() {
        return Ok(());
    }
    let lexical = frame.complete::<tables::LexicalTokens>()?;
    let keys = |tokens: &[FixedToken]| -> io::Result<Vec<&[u8]>> {
        tokens
            .iter()
            .map(|token| {
                let mut matches = lexical.iter().filter(|row| row.token == token.id());
                let key = matches
                    .next()
                    .filter(|row| !row.literal.is_empty())
                    .ok_or_else(|| invalid("patrol mission save token unavailable"))?;
                if matches.next().is_some() {
                    return Err(invalid("patrol mission save token duplicated"));
                }
                token.verify(&key.literal).map_err(invalid)?;
                Ok(key.literal.as_slice())
            })
            .collect()
    };
    let patrol = keys(&engine_native_naval::naval_patrol_inputs::SAVE_TOKENS)?;
    let patrol = [patrol[0], patrol[1], patrol[2]];
    save.naval_missions.patrol_inputs = Some(match country_emission_layout(frame) {
        Ok(Some(layout)) => document.project(&layout)?.mission_patrol_inputs(patrol)?,
        _ => document.mission_patrol_inputs(patrol)?,
    });
    if rows
        .iter()
        .any(|row| row.radar_cache.is_some() || row.air_cache.is_some())
    {
        let caches = keys(&engine_native_naval::naval_patrol_inputs::CACHE_SAVE_TOKENS)?;
        let caches = [caches[0], caches[1]];
        save.naval_missions.spotting_caches = Some(match country_emission_layout(frame) {
            Ok(Some(layout)) => document.project(&layout)?.mission_spotting_caches(caches)?,
            _ => document.mission_spotting_caches(caches)?,
        });
    }
    Ok(())
}

fn required<T>(value: Option<T>, label: &str, field: &str) -> io::Result<T> {
    value.ok_or_else(|| invalid(format!("{label}.{field}: demanded native read unavailable")))
}

fn saved_words(
    row: &NavalPatrolMissionInputRow,
    expected: &PatrolMissionFields,
    convoy: bool,
    r: &mut Report,
) -> io::Result<u64> {
    let label = format!("NavalPatrolMissionInputs {}", row.task_force);
    let target = required(row.target, &label, "target")?;
    eq(
        r,
        &format!("{label}.target"),
        target,
        expected.target.unwrap_or(0),
    );
    let live = required(row.target_live, &label, "target_live")?;
    if target == 0 {
        eq(r, &format!("{label}.null target liveness"), live, 0);
    }
    if target != 0 || convoy {
        eq(
            r,
            &format!("{label}.progress"),
            required(row.progress, &label, "progress")?,
            expected.progress.as_ref().map_or(0, |value| value.raw),
        );
        eq(
            r,
            &format!("{label}.chance"),
            required(row.chance, &label, "chance")?,
            expected.chance.as_ref().map_or(0, |value| value.raw),
        );
    }
    Ok(target)
}

pub(super) fn compare(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::NavalPatrolMissionInputs>()?;
    let demanded: BTreeSet<_> = frame
        .complete::<tables::NavalMissionLedgers>()?
        .iter()
        .flat_map(|row| row.task_forces.iter().copied())
        .collect();
    let actual: BTreeSet<_> = rows.iter().map(|row| row.task_force).collect();
    if actual.len() != rows.len() {
        return Err(invalid(
            "duplicate full task force in patrol mission inputs",
        ));
    }
    eq(
        r,
        "NavalPatrolMissionInputs distinct actual ledger census",
        actual,
        demanded,
    );
    let tasks: BTreeMap<_, _> = frame
        .complete::<tables::TaskForces>()?
        .iter()
        .map(|row| (row.id, row))
        .collect();
    let missions: BTreeMap<_, _> = frame
        .complete::<tables::NavalMissionTaskForces>()?
        .iter()
        .map(|row| (row.task_force, row))
        .collect();
    for row in rows {
        let label = format!("NavalPatrolMissionInputs {}", row.task_force);
        let Some(task) = tasks.get(&row.task_force) else {
            r.difference(format!("{label} TaskForces identity"), "present", "absent");
            continue;
        };
        let convoy = task.mission == 3
            && missions
                .get(&row.task_force)
                .and_then(|mission| mission.raiding_targets)
                .is_some_and(|targets| {
                    targets[0] == Some(true)
                        || targets[0] == Some(false) && targets[1] == Some(true)
                });
        let saved = save.naval_missions.patrol_inputs.as_ref().ok_or_else(|| {
            invalid("patrol mission save fields were not bound to recorded lexical keys")
        })?;
        let Some(expected) = saved.get(&row.task_force) else {
            r.difference(format!("{label} saved identity"), "present", "absent");
            continue;
        };
        let target = saved_words(row, expected, convoy, r)?;
        eq(
            r,
            &format!("{label}.target_live current task-force census"),
            row.target_live,
            Some(u32::from(target != 0 && tasks.contains_key(&target))),
        );
        for (field, value) in [
            ("surface_detection", row.surface_detection),
            ("carrier_detection", row.carrier_detection),
            ("submarine_detection", row.submarine_detection),
            (
                "carrier_submarine_detection",
                row.carrier_submarine_detection,
            ),
        ] {
            required(value, &label, field)?;
        }
        if convoy {
            required(row.surface_visibility, &label, "surface_visibility")?;
            required(row.submarine_visibility, &label, "submarine_visibility")?;
            required(row.formation_class, &label, "formation_class")?;
            let cached = save
                .naval_missions
                .spotting_caches
                .as_ref()
                .and_then(|cache| cache.get(&row.task_force))
                .ok_or_else(|| {
                    invalid(format!(
                        "{label}: retained spotting cache save fields unavailable"
                    ))
                })?;
            for ((field, value), expected) in [
                ("radar_cache", row.radar_cache),
                ("air_cache", row.air_cache),
            ]
            .into_iter()
            .zip(cached)
            {
                let value = required(value, &label, field)?;
                eq(
                    r,
                    &format!("{label}.{field} positive serializer projection"),
                    (value > 0).then_some(value),
                    expected.as_ref().map(|value| value.raw),
                );
                if value <= 0 {
                    r.limitation("the mission writer omits every nonpositive cached value; exact nonpositive values require matched native observation",format!("{label}.{field}"));
                }
            }
        }
    }
    r.compared("NavalPatrolMissionInputs", rows.len());
    r.limitation("the save has no regional mission registration ledger or its order; the distinct census is checked against recorded actual ledger members, and requires matched native observation for independent membership","NavalPatrolMissionInputs.task_force census");
    r.limitation("the save retains full target references without registry resolution; liveness is checked against the complete current hourly task-force census, not inferred from save presence","NavalPatrolMissionInputs.target_live independent saved representation");
    r.limitation("the save stores no current task-force statistic cache; requires matched native observation","NavalPatrolMissionInputs.surface_detection, carrier_detection, submarine_detection, carrier_submarine_detection, surface_visibility, submarine_visibility, formation_class");
    r.limitation("modifier accumulators, contextual read certificates and source-character joins are not serialized; requires matched native observation","NavalPatrolMissionInputs.local_detection_known, local_detection, weather_detection_known, weather_detection, leader, headquarters_known, headquarters, mission_owner, targeted_spotting_known, targeted_spotting");
    Ok(())
}

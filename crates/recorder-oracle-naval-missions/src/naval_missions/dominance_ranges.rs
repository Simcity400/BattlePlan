use super::*;

pub(super) fn compare(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::NavalDominanceTaskForceRanges>()?;
    let forces = frame.complete::<tables::TaskForces>()?;
    let forces: BTreeMap<_, _> = forces.iter().map(|row| (row.id, row)).collect();
    let registered: BTreeSet<_> = frame
        .complete::<tables::NavalMissionLedgers>()?
        .iter()
        .flat_map(|ledger| ledger.task_forces.iter().copied())
        .collect();
    let mut fleets = BTreeSet::new();
    let mut saved_fleets = BTreeSet::new();
    for handle in registered {
        let force = forces.get(&handle).ok_or_else(|| {
            invalid("dominance range registration lacks an authenticated task force")
        })?;
        if force.mission == 2 {
            fleets.insert(force.fleet);
        }
        if let Some(force) = save.naval_missions.task_forces.get(&handle) {
            if force.mission == 2 {
                saved_fleets.insert(force.fleet);
            }
        } else {
            r.difference(
                format!("NavalDominanceTaskForceRanges registration {handle}"),
                "present",
                "absent",
            );
        }
    }
    let actual: BTreeSet<_> = rows.iter().map(|row| row.task_force).collect();
    eq(
        r,
        "NavalDominanceTaskForceRanges TaskForces demand census",
        actual.clone(),
        forces
            .values()
            .filter(|force| {
                fleets.contains(&force.fleet) && !MISSION_KINDS.contains(&force.mission)
            })
            .map(|force| force.id)
            .collect(),
    );
    eq(
        r,
        "NavalDominanceTaskForceRanges saved demand census",
        actual,
        save.naval_missions
            .task_forces
            .iter()
            .filter(|(_, force)| {
                saved_fleets.contains(&force.fleet)
                    && !MISSION_KINDS.contains(&(force.mission as u32))
            })
            .map(|(&id, _)| id)
            .collect(),
    );
    let mut unsaved_leaders = 0;
    let mut negative_convoys = 0;
    for row in rows {
        let label = format!("NavalDominanceTaskForceRanges {}", row.task_force);
        let Some(expected) = save.naval_missions.task_forces.get(&row.task_force) else {
            r.difference(label, "present", "absent");
            continue;
        };
        let (unsaved, negative) =
            super::compare_saved_row(row, expected, &save.naval_missions, r, &label);
        unsaved_leaders += unsaved;
        negative_convoys += negative;
    }
    r.compared("NavalDominanceTaskForceRanges", rows.len());
    if negative_convoys != 0 {
        r.limitation("the game omits every nonpositive convoy count; its exact negative value is not represented by the save",
            format!("NavalDominanceTaskForceRanges.convoys: {negative_convoys} negative rows"));
    }
    if unsaved_leaders != 0 {
        r.limitation("the fleet save writer omits its runtime invalid leader reference, whose value the save does not state",
            format!("NavalDominanceTaskForceRanges.leader: {unsaved_leaders} rows"));
    }
    r.limitation("the text save omits regional mission registration; demand is checked against the complete recorded ledgers and independently against saved task-force kinds and fleet membership. Registration itself requires matched native observation",
        "NavalDominanceTaskForceRanges registered strike fleet demand");
    r.limitation("the text save stores no stat-block range or raiding factor, replenishment ratio, local or weather modifier entries, headquarters commander characters, mission owner or mission region range; it stores only the compared headquarters count, fuel pair, underway predicate, positive convoys and fleet leader",
        "NavalDominanceTaskForceRanges range_base, raiding_factor, replenishment, replenishment_limit, local_*, weather_*, mission_owner, headquarters characters, range_fleet, range_begin, range_end");
    Ok(())
}

mod convoy_targets;
mod dominance_ranges;
mod patrol_inputs;
use super::eq;
use super::*;
use engine_native_naval::naval_mission_inputs::{MISSION_KINDS, PRESENCE_WINDOW};

pub fn compare(frame: &DecodedFrame, save: &Save, report: &mut Report) {
    report.attempt_table(TableId::NavalDominanceTaskForceRanges, |r| {
        dominance_ranges::compare(frame, save, r)
    });
    report.attempt_table(TableId::NavalPatrolMissionInputs, |r| {
        patrol_inputs::compare(frame, save, r)
    });
    report.attempt_table(TableId::NavalMissionTaskForces, |r| {
        task_forces(frame, save, r)
    });
    report.attempt_table(TableId::NavalMissionLedgers, |r| {
        ledger_members(frame, r)?;
        presence(frame, save, r)
    });
    report.attempt_table(TableId::NavalMissionCountries, |r| escort_trees(frame, r));
    report.limitation(
        "the game saves neither the navy ledger order nor the supply hubs; the save also omits country, fleet-leader, headquarters, task-force and region-weather modifier accumulators and modifier metadata",
        "NavalMissionTaskForces.local_*, weather_*; NavalMissionCountries modifiers, hubs and escort_tree; NavalMissionCommanders modifiers",
    );
}

pub fn bind_patrol_save_fields(
    frame: &DecodedFrame,
    document: &content_reader_save::SaveDocument,
    save: &mut Save,
) -> io::Result<()> {
    patrol_inputs::bind(frame, document, save)
}

fn escort_trees(frame: &DecodedFrame, r: &mut Report) -> io::Result<()> {
    use replay_data::rows::{Recorded, check_tree};
    let countries = frame.complete::<tables::NavalMissionCountries>()?;
    let mut definitions = None;
    let features = frame
        .complete::<tables::SimulationFeatures>()
        .ok()
        .and_then(|rows| rows.first())
        .map(|row| row.dlc_mask);
    for row in countries {
        let Recorded::Value(Some(nodes)) = &row.escort_tree else {
            continue;
        };
        if !nodes.is_empty() {
            check_tree(nodes)?;
        }
        let definition = if row.escort.is_some() {
            if definitions.is_none() {
                definitions = Some(frame.complete::<tables::ModifierDefinitions>()?);
            }
            definitions
                .unwrap()
                .iter()
                .find(|row| row.index == engine_executable::modifier_keys::CONVOY_ESCORT_EFFICIENCY)
        } else {
            None
        };
        let expected = match definition {
            Some(definition) => {
                replay_derive::naval_mission_derive::effective(definition, features, row.escort)
                    .map_err(invalid)?
            }
            None if row.escort.is_none() => 0,
            None => return Err(invalid("escort source root modifier metadata unavailable")),
        };
        eq(
            r,
            &format!("NavalMissionCountries {} escort_tree root", row.country),
            nodes.first().map_or(0, |node| node.value),
            expected,
        );
    }
    r.limitation("country modifier source membership and display labels are absent from text saves; requires matched native observation","NavalMissionCountries.escort_tree source leaves");
    Ok(())
}

fn task_forces(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::NavalMissionTaskForces>()?;
    let recorded: BTreeSet<u64> = rows.iter().map(|row| row.task_force).collect();
    eq(
        r,
        "NavalMissionTaskForces TaskForces mission census",
        recorded.clone(),
        frame
            .complete::<tables::TaskForces>()?
            .iter()
            .filter(|row| MISSION_KINDS.contains(&row.mission))
            .map(|row| row.id)
            .collect(),
    );
    let saved = &save.naval_missions;
    eq(
        r,
        "NavalMissionTaskForces saved mission census",
        recorded,
        saved
            .task_forces
            .iter()
            .filter(|(_, task)| {
                u32::try_from(task.mission).is_ok_and(|kind| MISSION_KINDS.contains(&kind))
            })
            .map(|(&id, _)| id)
            .collect(),
    );
    let mut unsaved_leaders = 0;
    let mut negative_convoys = 0;
    for row in rows {
        let label = format!("NavalMissionTaskForces {}", row.task_force);
        let Some(expected) = saved.task_forces.get(&row.task_force) else {
            r.difference(label, "present", "absent");
            continue;
        };
        if expected.mission == 3 {
            let counter = save
                .counter_inputs
                .task_forces
                .get(&row.task_force)
                .ok_or_else(|| invalid("raiding grid saved active predicate missing task force"))?;
            let actual = frame
                .complete::<tables::TaskForceCounterInputs>()?
                .iter()
                .find(|counter| counter.task_force == row.task_force)
                .ok_or_else(|| invalid("raiding grid recorded active predicate unavailable"))?;
            let active = actual.is_in_regions != 0;
            eq(
                r,
                &format!("{label}.raiding active"),
                active,
                counter.is_in_regions.unwrap_or(false),
            );
            if active {
                let fields = saved
                    .raiding_grid
                    .as_ref()
                    .and_then(|rows| rows.get(&row.task_force))
                    .ok_or_else(|| {
                        invalid("retained raiding grid fields were not bound to recorded save keys")
                    })?;
                if let Some(spotting) = row.raiding_spotting {
                    eq(
                        r,
                        &format!("{label}.raiding_spotting"),
                        spotting,
                        fields.spotting.as_ref().map_or(0, |value| value.raw),
                    );
                } else {
                    r.incomplete(
                        "NavalMissionTaskForces",
                        format!("{label}.raiding_spotting: active retained spotting read unavailable"),
                    );
                }
                if let Some(region) = row.raiding_region {
                    eq(
                        r,
                        &format!("{label}.raiding_region"),
                        region,
                        fields.region.unwrap_or(0),
                    );
                } else {
                    r.incomplete(
                        "NavalMissionTaskForces",
                        format!("{label}.raiding_region: active retained region read unavailable"),
                    );
                }
            }
        }
        let (unsaved, negative) = compare_saved_row(row, expected, saved, r, &label);
        unsaved_leaders += unsaved;
        negative_convoys += negative;
    }
    convoy_targets::compare(frame, save, r)?;
    r.compared("NavalMissionTaskForces", rows.len());
    if rows.iter().any(|row| row.raiding_targets.is_some()) {
        r.limitation("the save serializes target references but not whether each reference resolves in the live registry; target liveness requires the matched native-observation check", "NavalMissionTaskForces.raiding_targets");
    }
    if negative_convoys != 0 {
        r.limitation("the game omits every nonpositive convoy count; its exact negative value is not represented by the save",
            format!("NavalMissionTaskForces.convoys: {negative_convoys} negative rows"));
    }
    if unsaved_leaders != 0 {
        r.limitation(
            "the fleet save writer writes leader only when its reference differs from the runtime invalid reference, whose value the save does not state; a fleet without a saved leader is not compared",
            format!("NavalMissionTaskForces.leader: {unsaved_leaders} rows"),
        );
    }
    r.limitation(
        "the text save stores no stat-block range or raiding factor, no underway replenishment ratio pair, no task-force modifier accumulator, no headquarters commander character (naval_headquarter lists each entry's own reference), no mission region range; only their counts or presence are compared",
        "NavalMissionTaskForces range_base, raiding_factor, replenishment, replenishment_limit, local_*, mission_owner (unsaved), headquarters characters, range_fleet, range_begin, range_end",
    );
    Ok(())
}

fn compare_saved_row(
    row: &replay_data::rows::NavalMissionTaskForceRow,
    expected: &content_reader_save::naval_missions::TaskForce,
    saved: &content_reader_save::naval_missions::Pack,
    r: &mut Report,
    label: &str,
) -> (usize, usize) {
    let mut unsaved_leaders = 0;
    let mut negative_convoys = 0;
    eq(
        r,
        &format!("{label}.underway"),
        Some(row.underway != 0),
        expected.underway_replenishment,
    );
    eq(
        r,
        &format!("{label}.fuel"),
        row.fuel,
        expected.fuel.as_ref().map_or(0, |fuel| fuel.raw),
    );
    eq(
        r,
        &format!("{label}.fuel_requested"),
        row.fuel_requested,
        expected.requested.as_ref().map_or(0, |fuel| fuel.raw),
    );
    negative_convoys += usize::from(row.convoys < 0);
    eq(
        r,
        &format!("{label}.convoys"),
        (row.convoys > 0).then_some(row.convoys),
        expected.convoys,
    );
    eq(
        r,
        &format!("{label}.headquarters entries"),
        row.headquarters.len(),
        expected.headquarters,
    );
    match saved.fleet_leaders.get(&expected.fleet) {
        Some(Some(leader)) => eq(r, &format!("{label}.leader"), row.leader, *leader),
        Some(None) => unsaved_leaders += 1,
        None => r.difference(format!("{label} fleet"), "present", "absent"),
    }
    (unsaved_leaders, negative_convoys)
}

fn ledger_members(frame: &DecodedFrame, r: &mut Report) -> io::Result<()> {
    let known: BTreeSet<_> = frame
        .complete::<tables::TaskForces>()?
        .iter()
        .map(|row| row.id)
        .collect();
    let mut keys = BTreeSet::new();
    for row in frame.complete::<tables::NavalMissionLedgers>()? {
        if !keys.insert((row.owner, row.region)) {
            return Err(invalid("duplicate naval mission ledger row"));
        }
        for &handle in &row.task_forces {
            eq(
                r,
                &format!(
                    "NavalMissionLedgers {} region {} reference {handle:#x}",
                    row.owner, row.region
                ),
                known.contains(&handle),
                true,
            );
        }
    }
    r.limitation("the game saves neither ledger membership nor order; the game can register regions outside the accessible list, so TaskForceMissions cannot be used as its oracle",
        "NavalMissionLedgers.task_forces (reference integrity only)");
    Ok(())
}

fn presence(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::NavalMissionLedgers>()?;
    let tags: BTreeMap<_, _> = frame
        .complete::<tables::Countries>()?
        .iter()
        .map(|row| (row.id, row.tag.as_slice()))
        .collect();
    for row in rows {
        let tag = tags
            .get(&row.owner)
            .ok_or_else(|| invalid("NavalMissionLedgers owner missing from Countries"))?;
        let label = format!(
            "NavalMissionLedgers {} region {}",
            String::from_utf8_lossy(tag),
            row.region
        );
        let ring = save
            .naval_missions
            .presence
            .get(*tag)
            .and_then(|rings| rings.get(&row.region));
        let expected = ring.map(|ring| {
            let window = &ring[..ring.len().min(PRESENCE_WINDOW)];
            (
                window.iter().filter(|&&value| value > 0).count() as i32,
                window.iter().filter(|&&value| value >= 0).count() as i32,
            )
        });
        eq(
            r,
            &label,
            (row.ring).then_some((row.positive, row.total)),
            expected,
        );
    }
    r.compared("NavalMissionLedgers", rows.len());
    Ok(())
}

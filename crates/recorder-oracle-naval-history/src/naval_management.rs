use super::{FixedToken, Report, complete, fixed_id, invalid, required_country_tag};
use content_reader_save::{Save, naval_management as saved};
use replay_data::rows::CountryRow;
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;
use std::{collections::BTreeMap, io};

fn equal<A: std::fmt::Debug + PartialEq>(
    report: &mut Report,
    label: impl AsRef<str>,
    actual: A,
    expected: A,
) {
    if actual != expected {
        report.difference(label, actual, expected);
    }
}
fn missing(report: &mut Report, label: impl AsRef<str>) {
    report.difference(label, "absent", "present");
}

fn canonical_objects<T>(
    report: &Report,
    objects: impl IntoIterator<Item = T>,
    owner: impl Fn(&T) -> &[u8],
) -> Vec<T> {
    objects
        .into_iter()
        .filter(|row| {
            report
                .canonical_country_tags
                .as_ref()
                .is_none_or(|tags| tags.contains(owner(row)))
        })
        .collect()
}

pub fn compare(
    frame: &DecodedFrame,
    save: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    tokens: &BTreeMap<u32, &[u8]>,
    report: &mut Report,
) -> io::Result<()> {
    let mut passed = report.attempt("NavalRepairCountries", |report| {
        countries(frame, &save.naval_management, links, report)
    });
    passed &= report.attempt("NavalRepairFleets", |report| {
        fleets(frame, &save.naval_management, report)
    });
    passed &= report.attempt("NavalRepairTaskForces", |report| {
        tasks(frame, &save.naval_management, tokens, report)
    });
    passed &= report.attempt("NavalTaskForceComposition", |report| {
        composition(frame, &save.naval_management, report)
    });
    passed &= report.attempt("NavalRepairBases", |report| {
        bases(frame, &save.naval_management, report)
    });
    passed &= report.attempt("NavalRepairQueue", |report| {
        queues(frame, &save.naval_management, report)
    });
    passed &= report.attempt("NavalRefitShips", |report| {
        ships(frame, &save.naval_management, report)
    });
    passed &= report.attempt("NavalRefitProgress", |report| progress(frame, save, report));
    passed &= report.attempt("NavalRepairChildren", |report| {
        children(frame, &save.naval_management, report)
    });
    if passed {
        Ok(())
    } else {
        Err(invalid("naval management comparisons failed"))
    }
}

fn countries(
    frame: &DecodedFrame,
    saved: &saved::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut actual = BTreeMap::new();
    for row in complete::<tables::NavalRepairCountries>(frame)? {
        let tag = required_country_tag(row.country, links)?;
        if actual.insert(tag, row).is_some() {
            return Err(invalid("duplicate naval repair country tag"));
        }
    }
    let expected_countries = report.canonical_countries(&saved.countries);
    for &(tag, expected) in &expected_countries {
        let label = format!("naval repair country {}", String::from_utf8_lossy(tag));
        let Some(row) = actual.remove(tag.as_slice()) else {
            missing(report, label);
            continue;
        };
        equal(
            report,
            format!("{label}.max_factories_for_repair"),
            Some(row.max_factories_for_repair),
            expected.max_factories_for_repair,
        );
        equal(
            report,
            format!("{label}.max_allowed_dockyards_to_repair"),
            Some(row.max_allowed_dockyards_to_repair),
            expected.max_allowed_dockyards_to_repair,
        );
        equal(
            report,
            format!("{label}.num_used_dockyards"),
            Some(row.num_used_dockyards),
            expected.num_used_dockyards,
        );
    }
    for tag in actual.keys() {
        report.difference(
            format!("naval repair country {}", String::from_utf8_lossy(tag)),
            "present",
            "absent",
        );
    }
    report.compared("NavalRepairCountries", expected_countries.len());
    Ok(())
}
fn fleets(frame: &DecodedFrame, saved: &saved::Pack, report: &mut Report) -> io::Result<()> {
    let mut actual: BTreeMap<_, _> = complete::<tables::NavalRepairFleets>(frame)?
        .iter()
        .map(|row| (row.fleet, row))
        .collect();
    let expected_fleets = canonical_objects(report, &saved.fleets, |(_, row)| &row.country);
    for &(&fleet, expected) in &expected_fleets {
        let label = format!("fleet {fleet}.automated_homebase");
        let Some(row) = actual.remove(&fleet) else {
            missing(report, label);
            continue;
        };
        equal(
            report,
            label,
            Some(row.automated_homebase != 0),
            expected.automated_homebase,
        );
    }
    for fleet in actual.keys() {
        report.difference(format!("naval repair fleet {fleet}"), "present", "absent");
    }
    report.compared("NavalRepairFleets", expected_fleets.len());
    Ok(())
}
fn tasks(
    frame: &DecodedFrame,
    saved: &saved::Pack,
    tokens: &BTreeMap<u32, &[u8]>,
    report: &mut Report,
) -> io::Result<()> {
    let census = complete::<tables::TaskForces>(frame)?;
    let mut actual: BTreeMap<_, _> = complete::<tables::NavalRepairTaskForces>(frame)?
        .iter()
        .map(|row| (row.task_force, row))
        .collect();
    let expected_tasks = canonical_objects(report, &saved.task_forces, |(_, row)| &row.country);
    for &(&task, expected) in &expected_tasks {
        let label = format!("task force {task}");
        let Some(row) = actual.remove(&task) else {
            missing(report, label);
            continue;
        };
        equal(
            report,
            format!("{label}.repair_mode"),
            Some(row.repair_mode),
            expected.repair_mode,
        );
        equal(
            report,
            format!("{label}.repair_split"),
            row.repair_split != 0,
            expected.repair_split,
        );
        equal(
            report,
            format!("{label}.repair_target"),
            (row.repair_target != 0).then_some(row.repair_target),
            expected.repair_target,
        );
        equal(
            report,
            format!("{label}.auto_reinforcement"),
            row.auto_reinforcement != 0,
            expected.auto_reinforcement,
        );
        equal(
            report,
            format!("{label}.refit_equipment_variant"),
            (row.refit_variant != 0).then_some(row.refit_variant),
            expected.refit_variant,
        );
        equal(
            report,
            format!("{label}.refit_to_variant_after_repair"),
            (row.refit_after_repair != 0).then_some(row.refit_after_repair),
            expected.refit_after_repair,
        );
        equal(
            report,
            format!("{label}.merge_with_after_repair"),
            (row.merge_after_repair != 0
                && census
                    .binary_search_by_key(&row.merge_after_repair, |task| task.id)
                    .is_ok())
            .then_some(row.merge_after_repair),
            expected.merge_after_repair,
        );
        match expected.composition.as_ref() {
            None => missing(report, format!("{label}.ai_taskforce_composition")),
            Some(composition) => {
                let selected = if row.composition_token == fixed_id(tokens, FixedToken::Unselected)? {
                    None
                } else {
                    Some(tokens.get(&row.composition_token).copied().ok_or_else(|| {
                        invalid("naval AI composition token missing from recorded dictionary")
                    })?)
                };
                equal(
                    report,
                    format!("{label}.ai_taskforce_composition.selection"),
                    selected,
                    composition.template.as_deref(),
                );
            }
        }
    }
    for task in actual.keys() {
        report.difference(
            format!("naval repair task force {task}"),
            "present",
            "absent",
        );
    }
    report.compared("NavalRepairTaskForces", expected_tasks.len());
    Ok(())
}
fn composition(frame: &DecodedFrame, saved: &saved::Pack, report: &mut Report) -> io::Result<()> {
    let mut actual: BTreeMap<(u64, u8), Vec<(u32, saved::Entry)>> = BTreeMap::new();
    for row in complete::<tables::NavalTaskForceComposition>(frame)? {
        if row.kind > 1 {
            return Err(invalid(
                "naval composition kind is neither requirements nor fulfillment",
            ));
        }
        actual.entry((row.task_force, row.kind)).or_default().push((
            row.ordinal,
            saved::Entry {
                sub_unit: row.sub_unit,
                role: row.role,
                amount: row.amount,
            },
        ));
    }
    for (&task, expected) in canonical_objects(report, &saved.task_forces, |(_, row)| &row.country)
    {
        let Some(expected) = &expected.composition else {
            continue;
        };
        for (kind, name, entries) in [
            (0, "requirements", &expected.requirements),
            (1, "fulfillment", &expected.fulfillment),
        ] {
            let label = format!("task force {task}.ai_taskforce_composition.{name}");
            let Some(entries) = entries else {
                missing(report, label);
                continue;
            };
            let mut rows = actual.remove(&(task, kind)).unwrap_or_default();
            rows.sort_by_key(|row| row.0);
            let expected: Vec<_> = entries
                .iter()
                .copied()
                .enumerate()
                .map(|(index, entry)| (index as u32, entry))
                .collect();
            equal(report, label, rows, expected);
        }
    }
    for key in actual.keys() {
        report.difference(format!("naval composition {key:?}"), "present", "absent");
    }
    report.compared(
        "NavalTaskForceComposition",
        complete::<tables::NavalTaskForceComposition>(frame)?.len(),
    );
    report.limitation("the composition's runtime definition preference is not serialized; ordered sub-unit, role and amount entries compare independently", "NavalTaskForceComposition.definition");
    Ok(())
}
fn bases(frame: &DecodedFrame, saved: &saved::Pack, report: &mut Report) -> io::Result<()> {
    let actual: BTreeMap<_, _> = complete::<tables::NavalRepairBases>(frame)?
        .iter()
        .map(|row| (row.province, row))
        .collect();
    let expected_bases = canonical_objects(report, &saved.bases, |row| &row.country);
    for base in &expected_bases {
        let label = format!("naval repair base {}.priority", base.province);
        let Some(row) = actual.get(&(base.province as u32)) else {
            missing(report, label);
            continue;
        };
        equal(report, label, row.priority, base.priority);
    }
    report.compared("NavalRepairBases", expected_bases.len());
    report.limitation("per-base allocated repair dockyards are runtime allocation state, not serialized; country dockyard budget and use compare separately", "NavalRepairBases.allocated_dockyards");
    Ok(())
}
fn queues(frame: &DecodedFrame, saved: &saved::Pack, report: &mut Report) -> io::Result<()> {
    let expected_bases = canonical_objects(report, &saved.bases, |row| &row.country);
    let mut provinces: BTreeMap<_, _> = saved
        .bases
        .iter()
        .map(|base| (base.province as u32, false))
        .collect();
    for base in &expected_bases {
        provinces.insert(base.province as u32, true);
    }
    let mut actual: BTreeMap<u32, Vec<(u32, u64)>> = BTreeMap::new();
    for row in complete::<tables::NavalRepairQueue>(frame)? {
        if provinces.get(&row.province) == Some(&false) {
            continue;
        }
        actual
            .entry(row.province)
            .or_default()
            .push((row.ordinal, row.ship));
    }
    for base in &expected_bases {
        let mut rows = actual
            .get(&(base.province as u32))
            .cloned()
            .unwrap_or_default();
        rows.sort_by_key(|row| row.0);
        let expected = base
            .ships
            .iter()
            .copied()
            .enumerate()
            .map(|(index, ship)| (index as u32, ship))
            .collect::<Vec<_>>();
        equal(
            report,
            format!("naval base {}.ships_in_repair", base.province),
            rows,
            expected,
        );
    }
    for province in actual.keys().filter(|province| {
        !expected_bases
            .iter()
            .any(|base| base.province as u32 == **province)
    }) {
        report.difference(
            format!("naval base {province}.ships_in_repair"),
            "present",
            "absent",
        );
    }
    report.compared(
        "NavalRepairQueue",
        expected_bases.iter().map(|base| base.ships.len()).sum(),
    );
    Ok(())
}
fn ships(frame: &DecodedFrame, saved: &saved::Pack, report: &mut Report) -> io::Result<()> {
    let lines = complete::<tables::NavalRefitProgress>(frame)?;
    let mut actual: BTreeMap<_, _> = complete::<tables::NavalRefitShips>(frame)?
        .iter()
        .map(|row| (row.ship, row.resolve_line(lines).map(|line| line.line)))
        .collect();
    let expected_ships = canonical_objects(report, &saved.ships, |(_, row)| &row.country);
    for &(&ship, expected) in &expected_ships {
        let value = actual.remove(&ship).flatten();
        equal(
            report,
            format!("ship {ship}.refit_production_line"),
            value,
            expected.refit_production_line,
        );
    }
    for key in actual.keys() {
        report.difference(format!("naval refit ship {key}"), "present", "absent");
    }
    report.compared("NavalRefitShips", expected_ships.len());
    Ok(())
}
fn progress(frame: &DecodedFrame, saved: &Save, report: &mut Report) -> io::Result<()> {
    let mut actual: BTreeMap<_, _> = complete::<tables::NavalRefitProgress>(frame)?
        .iter()
        .map(|row| (row.line, row.progress_raw))
        .collect();
    let countries = saved
        .production
        .countries
        .as_ref()
        .ok_or_else(|| invalid("saved production countries absent"))?;
    let mut count = 0;
    for (_, country) in report.canonical_countries(countries) {
        let production = country
            .production
            .as_ref()
            .ok_or_else(|| invalid("saved production wrapper absent"))?;
        for line in production
            .lines
            .iter()
            .filter(|line| line.kind == engine_native::cproduction_status::equipment_line::KIND_SHIP_REFIT)
        {
            let expected = line.base.produced.as_ref().map_or(0, |value| value.raw);
            let label = format!("naval refit line {}.produced", line.base.id);
            let Some(value) = actual.remove(&line.base.id) else {
                missing(report, label);
                continue;
            };
            equal(report, label, value, expected);
            count += 1;
        }
    }
    for line in actual.keys() {
        report.difference(format!("naval refit progress {line}"), "present", "absent");
    }
    report.compared("NavalRefitProgress", count);
    Ok(())
}

fn children(frame: &DecodedFrame, saved: &saved::Pack, report: &mut Report) -> io::Result<()> {
    let mut actual: BTreeMap<u64, Vec<(u32, u64)>> = BTreeMap::new();
    for row in complete::<tables::NavalRepairChildren>(frame)? {
        actual
            .entry(row.task_force)
            .or_default()
            .push((row.ordinal, row.child));
    }
    for (&task, expected) in canonical_objects(report, &saved.task_forces, |(_, row)| &row.country)
    {
        let mut rows = actual.remove(&task).unwrap_or_default();
        rows.sort_by_key(|row| row.0);
        let expected: Vec<_> = expected
            .repair_children
            .iter()
            .enumerate()
            .map(|(ordinal, child)| (ordinal as u32, *child))
            .collect();
        equal(
            report,
            format!("task force {task}.repair_child"),
            rows,
            expected,
        );
    }
    for task in actual.keys() {
        report.difference(
            format!("task force {task}.repair_child"),
            "present",
            "absent",
        );
    }
    report.compared(
        "NavalRepairChildren",
        complete::<tables::NavalRepairChildren>(frame)?.len(),
    );
    Ok(())
}


use std::{collections::BTreeMap, io};

use content_reader_save::{IntelEntry, Save};
use replay_data::{rows::CountryRow, rows::tables};
use replay_frame::frame::DecodedFrame;

use super::{Report, complete, country_tag, invalid};

type HostPositions<'a> = Vec<(Option<&'a [u8]>, i32)>;

pub fn compare(
    frame: &DecodedFrame,
    saved: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut complete_comparison = report.attempt("fog UnitIntel", |report| {
        compare_unit_intel(frame, saved, report)
    });
    complete_comparison &= report.attempt("fog VolunteerHosts", |report| {
        compare_volunteer_hosts(frame, saved, links, report)
    });
    complete_comparison &= report.attempt("fog StationedUnits", |report| {
        compare_stationed(frame, saved, report)
    });
    complete_comparison &= report.attempt("fog TheatreAreas", |report| {
        compare_areas(frame, saved, report)
    });
    complete_comparison &=
        report.attempt("fog RadarCoverage", |report| record_radar(frame, report));
    complete_comparison &= report.attempt("fog AirBaseRegistrations", |report| {
        record_registrations(frame, report)
    });
    complete_comparison &= report.attempt("state Air container fuel", |report| {
        compare_state_container_fuel(frame, saved, links, report)
    });
    complete_comparison &= report.attempt("fog CarrierAir (recording self-check)", |report| {
        record_carrier(frame, links, report)
    });
    if complete_comparison {
        Ok(())
    } else {
        Err(invalid(
            "fog derivation input comparison incomplete; see per-table errors",
        ))
    }
}

fn ordered<'a, K: Ord + Copy + std::fmt::Debug, R>(
    rows: impl Iterator<Item = (K, u32, &'a R)>,
    label: &str,
) -> io::Result<BTreeMap<K, Vec<&'a R>>> {
    let mut grouped: BTreeMap<K, Vec<&R>> = BTreeMap::new();
    for (parent, ordinal, row) in rows {
        let entries = grouped.entry(parent).or_default();
        if ordinal as usize != entries.len() {
            return Err(invalid(format!(
                "captured {label} {parent:?} has a missing or repeated native ordinal {ordinal}"
            )));
        }
        entries.push(row);
    }
    Ok(grouped)
}

fn compare_unit_intel(frame: &DecodedFrame, saved: &Save, report: &mut Report) -> io::Result<()> {
    let captured = ordered(
        complete::<tables::UnitIntel>(frame)?
            .iter()
            .map(|row| (row.unit, row.ordinal, row)),
        "unit viewer entries",
    )?;
    let mut expected: BTreeMap<u64, &[IntelEntry]> = BTreeMap::new();
    for (id, division) in &saved.divisions {
        expected.insert(*id, &division.country_intel);
    }
    for (id, task_force) in &saved.task_forces {
        if expected.insert(*id, &task_force.country_intel).is_some() {
            return Err(invalid(
                "saved division and task force share one unit handle",
            ));
        }
    }
    for (id, gun) in &saved.railway_guns {
        if expected.insert(*id, &gun.country_intel).is_some() {
            return Err(invalid(
                "saved railway gun shares a unit handle with another unit",
            ));
        }
    }
    let mut compared = 0;
    for (unit, entries) in &expected {
        let label = format!("unit {unit} country_intel");
        let actual = captured.get(unit).map(Vec::as_slice).unwrap_or(&[]);
        if actual.len() != entries.len() {
            report.difference(format!("{label}.count"), actual.len(), entries.len());
            continue;
        }
        for (ordinal, (actual, expected)) in actual.iter().zip(entries.iter()).enumerate() {
            compared += 1;
            if actual.viewer != expected.viewer as u32 {
                report.difference(
                    format!("{label}[{ordinal}].viewer"),
                    actual.viewer,
                    expected.viewer,
                );
            }
            if i32::from(actual.level) != expected.level {
                report.difference(
                    format!("{label}[{ordinal}].level"),
                    actual.level,
                    expected.level,
                );
            }
        }
    }
    for unit in captured.keys() {
        if !expected.contains_key(unit) {
            report.difference(
                format!("unit {unit} country_intel"),
                "present",
                "no saved unit",
            );
        }
    }
    report.compared("UnitIntel", compared);
    report.limitation(
        "the viewer entry's native decay accumulator is not a recorded field; the save's second triple word is parsed but has no captured counterpart",
        "UnitIntel: viewer and level compare exactly, timer does not",
    );
    report.limitation(
        "a stored viewer key is a country ordinal in the engine's country array, which no table maps back to a tag; ordinals compare raw against the save's own raw word",
        "UnitIntel.viewer",
    );
    Ok(())
}

fn compare_volunteer_hosts(
    frame: &DecodedFrame,
    saved: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let captured = ordered(
        complete::<tables::VolunteerHosts>(frame)?
            .iter()
            .map(|row| (row.country, row.position, row)),
        "volunteer host positions",
    )?;
    let mut by_tag: BTreeMap<&[u8], HostPositions<'_>> = BTreeMap::new();
    for (country, rows) in &captured {
        let tag = country_tag(*country, links)?
            .ok_or_else(|| invalid("captured volunteer host row has a zero country"))?;
        let mut positions = Vec::with_capacity(rows.len());
        for row in rows {
            positions.push((country_tag(row.host, links)?, row.deployed_divisions));
        }
        if by_tag.insert(tag, positions).is_some() {
            return Err(invalid(
                "two captured volunteer host countries resolve to one tag",
            ));
        }
    }
    let mut compared = 0;
    for (tag, country) in report.canonical_countries(&saved.countries) {
        let label = format!("{} received_air_volunteer_permission", show(tag));
        let actual = by_tag.remove(tag.as_slice()).unwrap_or_default();
        if actual.len() != country.volunteer_permissions.len() {
            report.difference(
                format!("{label}.count"),
                actual.len(),
                country.volunteer_permissions.len(),
            );
            continue;
        }
        for (position, (actual, expected)) in actual
            .iter()
            .zip(country.volunteer_permissions.iter())
            .enumerate()
        {
            compared += 1;
            if actual.0 != Some(expected.tag.as_slice()) {
                report.difference(
                    format!("{label}[{position}].tag"),
                    actual.0.map(show),
                    show(&expected.tag),
                );
            }
            if actual.1 != expected.count {
                report.difference(
                    format!("{label}[{position}].count"),
                    actual.1,
                    expected.count,
                );
            }
        }
    }
    for tag in by_tag.keys() {
        report.difference(
            format!("{} received_air_volunteer_permission", show(tag)),
            "present",
            "no saved country",
        );
    }
    report.compared("VolunteerHosts", compared);
    report.limitation("the directed effective Air volunteer-capacity modifier is a runtime accumulator result without an established saved scalar", "VolunteerHosts.air_capacity_modifier");
    report.limitation(
        "the host vector stores raw country references and the save writes resolved tags, so two aliases of one country cannot be told apart in the comparison",
        "VolunteerHosts.host",
    );
    Ok(())
}

fn volunteer_theatres(
    saved: &Save,
) -> io::Result<BTreeMap<u64, &content_reader_save::naval_history::LandTheatre>> {
    let Some(countries) = &saved.naval_history.theatre_countries else {
        return Err(invalid(
            "save has no theatre roster; volunteer theatre scope cannot be established",
        ));
    };
    let mut theatres = BTreeMap::new();
    for country in countries.values() {
        for theatre in &country.land {
            if theatre.volunteers_country.is_none() {
                continue;
            }
            if theatres.insert(theatre.id, theatre).is_some() {
                return Err(invalid("saved land theatres share one handle"));
            }
        }
    }
    Ok(theatres)
}

fn compare_stationed(frame: &DecodedFrame, saved: &Save, report: &mut Report) -> io::Result<()> {
    let captured = ordered(
        complete::<tables::StationedUnits>(frame)?
            .iter()
            .map(|row| (row.theatre, row.ordinal, row)),
        "stationed unit positions",
    )?;
    let expected = volunteer_theatres(saved)?;
    let mut compared = 0;
    for (handle, theatre) in &expected {
        let label = format!("theatre {handle} stationed units");
        let actual = captured.get(handle).map(Vec::as_slice).unwrap_or(&[]);
        if actual.len() != theatre.units.len() {
            report.difference(format!("{label}.count"), actual.len(), theatre.units.len());
            continue;
        }
        for (ordinal, (actual, expected)) in actual.iter().zip(theatre.units.iter()).enumerate() {
            compared += 1;
            if actual.unit != *expected {
                report.difference(format!("{label}[{ordinal}]"), actual.unit, expected);
            }
        }
    }
    for handle in captured.keys() {
        if !expected.contains_key(handle) {
            report.difference(
                format!("theatre {handle} stationed units"),
                "present",
                "no saved volunteer theatre",
            );
        }
    }
    report.compared("StationedUnits", compared);
    Ok(())
}

fn compare_areas(frame: &DecodedFrame, saved: &Save, report: &mut Report) -> io::Result<()> {
    let captured = ordered(
        complete::<tables::TheatreAreas>(frame)?
            .iter()
            .map(|row| (row.theatre, row.ordinal, row)),
        "controller area positions",
    )?;
    let expected = volunteer_theatres(saved)?;
    let mut compared = 0;
    for (handle, theatre) in &expected {
        let label = format!("theatre {handle} controller areas");
        let actual = captured.get(handle).map(Vec::as_slice).unwrap_or(&[]);
        if actual.len() != theatre.area_representatives.len() {
            report.difference(
                format!("{label}.count"),
                actual.len(),
                theatre.area_representatives.len(),
            );
            continue;
        }
        for (ordinal, (actual, expected)) in actual
            .iter()
            .zip(theatre.area_representatives.iter())
            .enumerate()
        {
            compared += 1;
            if actual.representative != Some(*expected) {
                report.difference(
                    format!("{label}[{ordinal}].representative"),
                    actual.representative,
                    expected,
                );
            }
        }
    }
    for handle in captured.keys() {
        if !expected.contains_key(handle) {
            report.difference(
                format!("theatre {handle} controller areas"),
                "present",
                "no saved volunteer theatre",
            );
        }
    }
    report.compared("TheatreAreas", compared);
    report.limitation(
        "The theatre writer emits one representative province per controller area, never the area's whole membership; the captured province list has no save representation",
        "TheatreAreas.provinces",
    );
    Ok(())
}

fn record_radar(frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    let rows = complete::<tables::RadarCoverage>(frame)?;
    report.compared("RadarCoverage", 0);
    report.limitation(
        "no inspected country serializer path writes the radar coverage vectors, so this table has no save comparison; the recorded rows decode but are not certified against a save",
        format!("RadarCoverage: {} decoded rows, zero save comparisons", rows.len()),
    );
    Ok(())
}

fn record_registrations(frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    let rows = complete::<tables::AirBaseRegistrations>(frame)?;
    report.compared("AirBaseRegistrations", 0);
    report.limitation(
        "The saved country containers do not serialize pool registration order or indexed country slots; state dense-country order and fuel scalars compare separately by the saved base handle and resolved country",
        format!(
            "AirBaseRegistrations: {} decoded rows, zero save comparisons",
            rows.len()
        ),
    );
    Ok(())
}

fn compare_state_container_fuel(
    frame: &DecodedFrame,
    saved: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let bases = complete::<tables::AirBases>(frame)?;
    let rows = complete::<tables::AirBaseRegistrations>(frame)?;
    let expected: BTreeMap<_, _> = saved
        .air
        .bases
        .iter()
        .filter(|base| base.state.is_some())
        .map(|base| (base.id, base))
        .collect();
    if expected.len()
        != saved
            .air
            .bases
            .iter()
            .filter(|base| base.state.is_some())
            .count()
    {
        return Err(invalid("saved state air bases repeat one handle"));
    }
    let mut actual = BTreeMap::new();
    for row in rows {
        if !expected.contains_key(&row.base) {
            continue;
        }
        let Some(packet) = report.recorded(
            &row.carrier,
            "AirBaseRegistrations.carrier",
            "state fuel country",
        ) else {
            continue;
        };
        let Some(packet) = packet else {
            return Err(invalid("state fuel container country unavailable"));
        };
        if row.slot == 0 {
            report.limitation(
                "a reserved or unlinked country reference has no authenticated saved tag join",
                format!("state air base {} slot0", row.base),
            );
            continue;
        }
        let tag = country_tag(packet.country, links)?
            .ok_or_else(|| invalid("state fuel country resolves to zero"))?;
        if actual.insert((row.base, tag), row).is_some() {
            return Err(invalid(
                "state air-base registrations share one saved country identity",
            ));
        }
    }
    let mut compared = 0;
    for (&id, base) in &expected {
        if let Some(current) = bases.iter().find(|row| row.id == id)
            && let Some(Some(packet)) = report.recorded(
                &current.carrier,
                "AirBases.carrier",
                "state dense country order",
            )
            && let Some(dense) = packet.registered_countries.as_ref()
        {
            let actual_tags = dense
                .iter()
                .map(|row| country_tag(row.country, links))
                .collect::<io::Result<Vec<_>>>()?
                .into_iter()
                .collect::<Option<Vec<_>>>();
            if let Some(actual_tags) = actual_tags {
                let expected_tags: Vec<_> = base
                    .containers
                    .iter()
                    .map(|row| row.country.as_slice())
                    .collect();
                if actual_tags != expected_tags {
                    report.difference(
                        format!("state air base {id}.countries"),
                        actual_tags,
                        expected_tags,
                    );
                }
                report.compared("AirBases.registered_countries (save)", dense.len());
            }
        }
        let mut visited = std::collections::BTreeSet::new();
        for container in &base.containers {
            let tag = container.country.as_slice();
            let key = (id, tag);
            visited.insert(tag);
            let Some(&row) = actual.get(&key) else {
                report.difference(
                    format!(
                        "state air base {id} country {}",
                        String::from_utf8_lossy(tag)
                    ),
                    "absent",
                    "saved container",
                );
                continue;
            };
            let label = format!(
                "state air base {id} country {}",
                String::from_utf8_lossy(tag)
            );
            for (field, captured, expected) in [
                (
                    "fuel_demand_raw",
                    &row.fuel_demand_raw,
                    &container.fuel_demand,
                ),
                (
                    "fuel_allocated_raw",
                    &row.fuel_allocated_raw,
                    &container.fuel_allocated,
                ),
            ] {
                let Some(captured) = report.recorded(captured, field, &label) else {
                    continue;
                };
                report.scalar(&label, field, *captured, Some(expected));
                compared += 1;
            }
        }
        for tag in visited {
            actual.remove(&(id, tag));
        }
    }
    for ((base, tag), _) in actual {
        report.difference(
            format!(
                "state air base {base} country {}",
                String::from_utf8_lossy(tag)
            ),
            "recorded container",
            "absent from save",
        );
    }
    report.compared("AirBaseRegistrations.fuel (save)", compared);
    Ok(())
}

fn record_carrier(
    frame: &DecodedFrame,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    report.compared("AirBases.carrier", 0);
    report.compared("AirBaseRegistrations.carrier", 0);
    report.limitation(
        "carrier recording self-check only: dense/indexed registration joins, raw name availability, fuel availability and ordered wing partitions; zero fresh-save or native comparisons",
        "AirBases.carrier, AirBaseRegistrations.carrier",
    );
    report.limitation(
        "Retained host-name bytes and passive current/max query results have no established text-save comparator and require a matched native witness. State-container demand/allocation and dense country occurrences compare separately with the serialized container list",
        "registered_countries, host_name, fuel_demand_raw, fuel_allocated_raw, current_fuel_raw, maximum_fuel_raw",
    );
    report.limitation(
        "carrier pool order, empty pools and signed grouping keys are not certified by the save here; member sub-unit index joins below are recording self-checks. military::air_transport separately compares saved wing-pool identity through recorded content; it supplies no invented save join for empty carrier pools",
        "AirBaseRegistrations.carrier.pools",
    );
    let bases = complete::<tables::AirBases>(frame)?;
    let registrations = complete::<tables::AirBaseRegistrations>(frame)?;
    let by_base: BTreeMap<_, _> = bases.iter().map(|row| (row.id, row)).collect();
    let by_registration: BTreeMap<_, _> = registrations
        .iter()
        .map(|row| ((row.base, row.slot), row))
        .collect();
    if by_base.len() != bases.len() || by_registration.len() != registrations.len() {
        return Err(invalid(
            "duplicate carrier base or indexed registration key",
        ));
    }
    let mut wings = None;
    let mut checks_complete = true;
    for base in bases {
        let label = format!("carrier base {}", base.id);
        let Some(packet) = report.recorded(&base.carrier, "AirBases.carrier", &label) else {
            continue;
        };
        let Some(packet) = packet else {
            checks_complete &= report.attempt(&label, |_| {
                Err(invalid("current carrier base packet acquisition refused"))
            });
            continue;
        };
        if base.state.is_none() {
            checks_complete &= report.attempt(&format!("{label}.host_name"), |report| {
                carrier_input(&packet.host_name, "host_name", report)?;
                Ok(())
            });
        }
        checks_complete &= report.attempt(&format!("{label}.registered_countries"), |report| {
            let dense =
                carrier_input(&packet.registered_countries, "registered_countries", report)?;
            let mut joined = true;
            for (ordinal, entry) in dense.iter().enumerate() {
                joined &= report.attempt(
                    &format!("{label}.registered_countries[{ordinal}]"),
                    |report| {
                        carrier_country(entry.country, entry.slot, links, report)?;
                        let indexed = by_registration
                            .get(&(base.id, entry.slot))
                            .ok_or_else(|| invalid("dense country has no indexed registration"))?;
                        let Some(packet) = report.recorded(
                            &indexed.carrier,
                            "AirBaseRegistrations.carrier",
                            &label,
                        ) else {
                            return Ok(());
                        };
                        let packet = packet.as_ref().ok_or_else(|| {
                            invalid("dense country indexed packet acquisition refused")
                        })?;
                        if packet.country != entry.country {
                            return Err(invalid(
                                "dense country differs from indexed packet raw country",
                            ));
                        }
                        report.compared("CarrierAir.dense_join (recording self-check)", 1);
                        Ok(())
                    },
                );
            }
            if joined {
                Ok(())
            } else {
                Err(invalid("carrier dense joins incomplete"))
            }
        });
    }
    for registration in registrations {
        let label = format!(
            "carrier base {} slot {}",
            registration.base, registration.slot
        );
        let Some(base) = by_base.get(&registration.base) else {
            checks_complete &= report.attempt(&label, |_| {
                Err(invalid("indexed registration has no recorded air base"))
            });
            continue;
        };
        let Some(packet) = report.recorded(
            &registration.carrier,
            "AirBaseRegistrations.carrier",
            &label,
        ) else {
            continue;
        };
        let Some(packet) = packet else {
            checks_complete &= report.attempt(&label, |_| {
                Err(invalid(
                    "current carrier registration packet acquisition refused",
                ))
            });
            continue;
        };
        checks_complete &= report.attempt(&format!("{label}.country"), |report| {
            carrier_country(packet.country, registration.slot, links, report)
        });
        for (field, host, state) in [
            (
                "fuel_demand_raw",
                &packet.fuel_demand_raw,
                &registration.fuel_demand_raw,
            ),
            (
                "fuel_allocated_raw",
                &packet.fuel_allocated_raw,
                &registration.fuel_allocated_raw,
            ),
        ] {
            let value = if base.state.is_some() {
                let Some(value) = report.recorded(state, field, &label) else {
                    continue;
                };
                value
            } else {
                host
            };
            checks_complete &= report.attempt(&format!("{label}.{field}"), |report| {
                carrier_input(value, field, report)?;
                Ok(())
            });
        }
        checks_complete &= report.attempt(&format!("{label}.pools"), |report| {
            let pools = carrier_input(&packet.pools, "pools", report)?;
            let mut pool_checks = true;
            let mut consumed = Some(0_u32);
            for (ordinal, pool) in pools.iter().enumerate() {
                let pool_label = format!("{label}.pools[{ordinal}]");
                let end = pool.wing_start.checked_add(pool.wing_count);
                pool_checks &= report.attempt(&format!("{pool_label}.partition"), |report| {
                    if consumed != Some(pool.wing_start)
                        || end.is_none_or(|end| end as usize > registration.wings.len())
                    {
                        return Err(invalid("carrier pool range does not continue the ordered wing partition"));
                    }
                    report.compared("CarrierAir.partition (recording self-check)", 1);
                    Ok(())
                });
                consumed = end;
                for (field, value) in [
                    ("current_fuel_raw", &pool.current_fuel_raw),
                    ("maximum_fuel_raw", &pool.maximum_fuel_raw),
                ].into_iter().filter(|_| base.state.is_none()) {
                    pool_checks &= report.attempt(&format!("{pool_label}.{field}"), |report| {
                        carrier_input(value, field, report)?;
                        Ok(())
                    });
                }
                pool_checks &= report.attempt(&format!("{pool_label}.members"), |report| {
                    let end = end.ok_or_else(|| invalid("carrier pool range overflow"))? as usize;
                    let members = registration.wings.get(pool.wing_start as usize..end)
                        .ok_or_else(|| invalid("carrier pool range outside recorded wings"))?;
                    if members.is_empty() { return Ok(()); }
                    let wings = wings.get_or_insert_with(|| {
                        complete::<tables::AirWings>(frame).and_then(|rows| {
                            let mut wings = BTreeMap::new();
                            for row in rows {
                                if row.id == 0 || wings.insert(row.id, row).is_some() {
                                    return Err(invalid("null or duplicate AirWings handle in carrier member join"));
                                }
                            }
                            Ok(wings)
                        })
                    });
                    let wings = wings.as_ref().map_err(|error| invalid(error.to_string()))?;
                    for id in members {
                        let wing = wings.get(id)
                            .ok_or_else(|| invalid(format!("carrier member wing {id} absent from AirWings")))?;
                        let Some(index) = report.recorded(
                            &wing.pool_subunit, "AirWings.pool_subunit", format!("air wing {id}"),
                        ) else { continue; };
                        let index = index.ok_or_else(|| invalid(format!("carrier member wing {id} pool identity acquisition refused")))?;
                        if index != pool.subunit_index {
                            return Err(invalid(format!("carrier member wing {id} pool identity differs from its recorded pool")));
                        }
                        report.compared("CarrierAir.member_identity (recording self-check)", 1);
                    }
                    Ok(())
                });
            }
            pool_checks &= report.attempt(&format!("{label}.pools.final_partition"), |_| {
                if consumed.map(|length| length as usize) != Some(registration.wings.len()) {
                    return Err(invalid("carrier pools do not consume every recorded wing"));
                }
                Ok(())
            });
            if pool_checks { Ok(()) } else { Err(invalid("carrier pool self-check incomplete")) }
        });
    }
    if checks_complete {
        Ok(())
    } else {
        Err(invalid("carrier recording self-check incomplete"))
    }
}

fn carrier_input<'a, T>(
    value: &'a Option<T>,
    field: &str,
    report: &mut Report,
) -> io::Result<&'a T> {
    let value = value
        .as_ref()
        .ok_or_else(|| invalid(format!("carrier {field}: current acquisition refused")))?;
    report.compared(&format!("CarrierAir.{field} (recording self-check)"), 1);
    Ok(value)
}

fn carrier_country(
    raw: u32,
    slot: u32,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    match (raw, slot, links.get(&raw)) {
        (0, 0, _) => {}
        (0, _, _) => return Err(invalid("carrier raw zero country must use slot zero")),
        (_, _, Some(country)) if country.canonical_slot == slot => {}
        (_, 0, None) => {
            report.limitation(
                "carrier slot-zero nonzero raw country has no recorded link; readable native unlinked-reference resolution cannot be certified by this self-check",
                format!("country {raw}, slot {slot}"),
            );
            return Ok(());
        }
        _ => {
            return Err(invalid(
                "carrier raw country does not resolve to its indexed slot",
            ));
        }
    }
    report.compared("CarrierAir.country (recording self-check)", 1);
    Ok(())
}

fn show(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

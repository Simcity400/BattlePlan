
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use content_reader_save::{GameDate, characters as saved_characters, intel as saved};
use replay_data::{
    rows::{CountryRow, TableId, tables},
};
use replay_frame::frame::{DecodedFrame, TableView};

use super::{Report, TokenNames, complete, country_tag, invalid, required_country_tag, FixedToken, fixed};

mod network_auxiliary;
mod sources;
pub use sources::compare as compare_sources;

#[derive(Clone, Copy)]
pub struct ScopeKinds {
    pub global: u8,
    pub country: u8,
    pub state: u8,
    pub character: u8,
}

pub fn compare(
    frame: &DecodedFrame,
    save: &saved::Pack,
    rosters: &content_reader_save::country_rosters::Pack,
    characters: Option<&saved_characters::Manager>,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    intelligence: Result<&content_reader_military::intelligence::AgencyUpgrades, &str>,
    scopes: ScopeKinds,
    report: &mut Report,
) -> io::Result<()> {
    completion_event_limitation(report);
    let mut completed = report.attempt("IntelligenceAgencies", |report| {
        compare_agencies(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("AgencyUpgradeLevels", |report| {
        compare_agency_upgrade_levels(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("AgencyUpgradeLevels identities", |report| {
        compare_agency_upgrade_identities(frame, countries, tokens, intelligence, report)
    });
    completed &= report.attempt("Subjects", |report| {
        compare_subjects(frame, save, countries, report)
    });
    completed &= report.attempt("Capitulation", |report| {
        compare_capitulation(frame, save, rosters, countries, report)
    });
    completed &= report.attempt("ScriptFlags", |report| {
        compare_flags(
            frame,
            save,
            countries,
            tokens,
            scopes.country,
            scopes.character,
            report,
        )
    });
    completed &= report.attempt("ScriptFlags characters", |report| {
        compare_character_flags(frame, characters, tokens, scopes.character, report)
    });
    completed &= report.attempt("OperationTokens", |report| {
        compare_operation_tokens(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("OperativeMemberships", |report| {
        compare_operative_memberships(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("OperativeMissions", |report| {
        compare_operative_missions(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("CapturedOperativeReferences", |report| {
        compare_captured_operatives(frame, save, countries, report)
    });
    completed &= report.attempt("Cryptology", |report| {
        compare_cryptology(frame, save, countries, report)
    });
    completed &= report.attempt("RaidIntelInputs", |report| {
        compare_raid_intel(frame, save, countries, report)
    });
    completed &= report.attempt("IntelNetworks", |report| {
        compare_intel_networks(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("IntelNetworkSummaries", |report| {
        compare_network_summaries(frame, save, countries, report)
    });
    completed &= report.attempt("IntelNetworkAuxiliaries", |report| {
        network_auxiliary::compare(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("StrategicOperatives", |report| {
        compare_strategic_operatives(frame, save, countries, report)
    });
    completed &= report.attempt("PropagandaEfforts", |report| {
        compare_propaganda(frame, save, report)
    });
    completed &= report.attempt("Autonomy", |report| {
        compare_autonomy(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("ScriptVariables", |report| {
        compare_variables(frame, save, characters, countries, scopes, report)
    });
    completed &= report.attempt("IncomingDiplomaticActions", |report| {
        compare_incoming_actions(frame, save, countries, report)
    });
    completed &= report.attempt("Operations", |report| {
        compare_operations(frame, save, countries, tokens, report)
    });
    completed &= report.attempt("OperationAssignments", |report| {
        compare_operation_assignments(frame, save, report)
    });
    report.limitation(
        "country tags cannot distinguish raw authenticated country-reference aliases",
        "intel, subjects, capitulation, flags, variables and operation-token country joins",
    );
    if completed {
        Ok(())
    } else {
        Err(invalid(
            "intel table comparisons are incomplete; individual failures are reported",
        ))
    }
}

pub fn compare_operation_buffers(
    frame: &DecodedFrame,
    save: &saved::Pack,
    governance: &content_reader_save::governance::Pack,
    state_ids: &BTreeSet<u32>,
    membership: Result<&content_reader_save::PartialMapMembership, &str>,
    report: &mut Report,
) -> io::Result<()> {
    let buffers = complete::<tables::AgencyOperationBuffers>(frame)?;
    if buffers.len() != 1 || buffers[0].snapshot != 0 {
        return Err(invalid(
            "agency operation buffers lack the shared client snapshot",
        ));
    }
    let mut saved_operations = BTreeMap::new();
    for country in save.countries.values() {
        for operation in country
            .operations
            .iter()
            .flat_map(|manager| manager.running.iter().flatten())
        {
            if saved_operations.insert(operation.id, operation).is_some() {
                return Err(invalid(
                    "duplicate saved operation id in buffer target comparison",
                ));
            }
        }
    }
    let buffer = &buffers[0];
    let mut compared = 0;
    let mut references = 0;
    let mut unsaved = 0;
    for (bucket, entries) in [
        ("completed", &buffer.completed),
        ("running", &buffer.running),
        ("ready", &buffer.ready),
        ("unready", &buffer.unready),
    ] {
        for (ordinal, entry) in entries.iter().enumerate() {
            references += 1;
            let Some(operation) = saved_operations.get(&entry.operation) else {
                unsaved += 1;
                continue;
            };
            let state = if let Some(province) = operation.target_province {
                let membership = membership.map_err(|why| {
                    invalid(format!(
                        "buffered operation target province needs verified map membership: {why}"
                    ))
                })?;
                match membership.provinces.get(&province) {
                    Some(content_reader_save::ProvinceMembership::Known(state)) => state.unwrap_or(0),
                    Some(content_reader_save::ProvinceMembership::Unknown(_)) => {
                        return Err(invalid(
                            "buffered operation target province has unknown state membership",
                        ));
                    }
                    None => {
                        return Err(invalid(
                            "buffered operation target province is outside verified map membership",
                        ));
                    }
                }
            } else {
                let capital = governance
                    .countries
                    .get(&operation.target)
                    .and_then(|country| country.capital)
                    .ok_or_else(|| invalid("buffered operation target has no saved capital"))?;
                if capital > 0 && state_ids.contains(&(capital as u32)) {
                    capital as u32
                } else {
                    0
                }
            };
            equal(
                report,
                &format!("AgencyOperationBuffers.{bucket}[{ordinal}].state"),
                entry.state,
                Some(state),
            );
            compared += 1;
        }
    }
    report.compared("AgencyOperationBuffers resolved targets", compared);
    report.limitation(
        "the shared agency UI operation lists are cleared at runtime reset and rebuilt on load/open/daily refresh; no save writer serializes their membership, bucket order or freshness. Resolved targets of saved instances compare against saved operands and verified province membership; references without saved instances have no save-verifiable target",
        format!("AgencyOperationBuffers: {} decoded snapshots, {references} buffered references; {compared} resolved targets compared, {unsaved} references without saved instances; membership/order/freshness runtime-only", buffers.len()),
    );
    Ok(())
}

fn compare_captured_operatives(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::<&[u8], BTreeMap<u32, u64>>::new();
    for row in complete::<tables::CapturedOperativeReferences>(frame)? {
        let tag = required_country_tag(row.country, countries)?;
        if !save.countries.contains_key(tag) {
            return Err(invalid(
                "captured-operative agency country absent from save",
            ));
        }
        if recorded
            .entry(tag)
            .or_default()
            .insert(row.ordinal, row.operative)
            .is_some()
        {
            return Err(invalid("duplicate captured-operative ordinal"));
        }
    }
    let mut matched = 0;
    for (tag, country) in report.canonical_countries(&save.countries) {
        let actual = recorded.remove(tag.as_slice()).unwrap_or_default();
        for (expected, &ordinal) in actual.keys().enumerate() {
            if ordinal as usize != expected {
                return Err(invalid(
                    "captured-operative ordinals are not contiguous from zero",
                ));
            }
        }
        let expected = country
            .agency
            .as_ref()
            .map(|agency| agency.captured.as_slice())
            .unwrap_or_default();
        equal(
            report,
            &format!("{}.captured.ordered_operatives", text(tag)),
            actual.values().copied().collect::<Vec<_>>(),
            expected
                .iter()
                .map(|entry| entry.operative)
                .collect::<Vec<_>>(),
        );
        matched += actual.len().min(expected.len());
    }
    report.compared("CapturedOperativeReferences", matched);
    report.limitation("the game saves the captured reference's stored country, not the resolved commander owner; owner and failed reference resolution have no exact save counterpart", "CapturedOperativeReferences.owner");
    Ok(())
}

fn completion_event_limitation(report: &mut Report) {
    report.limitation(
        "OperationCompletions are runtime observations; the operation writer serializes only still-existing instances and does not retain completion event history; individually refused completion descriptions retain their named reason and stored byte length but have no save comparator",
        "OperationCompletions; the Operations comparison still verifies stored outcomes of surviving instances",
    );
}

fn compare_raid_intel(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let expected: BTreeSet<_> = countries.values().map(|c| c.canonical_slot).collect();
    let mut seen = BTreeSet::new();
    for row in complete::<tables::RaidIntelInputs>(frame)? {
        let country = countries
            .get(&row.country)
            .ok_or_else(|| invalid("raid intel country unresolved"))?;
        if !seen.insert(country.canonical_slot) {
            return Err(invalid("duplicate raid intel country"));
        }
        if row.strategic_present > 1 {
            return Err(invalid("raid intel strategic presence is not boolean"));
        }
        let label = format!(
            "raid intel country {}.strategic_present",
            country.canonical_slot
        );
        let present = save
            .strategic_operatives
            .as_ref()
            .is_some_and(|rows| rows.contains_key(&country.canonical_slot));
        if (row.strategic_present != 0) != present {
            report.difference(label, row.strategic_present != 0, present);
        }
    }
    for slot in expected.difference(&seen) {
        report.difference(format!("raid intel country {slot}"), "absent", "present");
    }
    report.compared("RaidIntelInputs", seen.len());
    report.limitation("the strategic operative save writer omits the operative-reference roster; it cannot certify the counterintelligence operands selected from that roster", "RaidIntelInputs.operatives");
    report.limitation("country, operative and static modifier totals are runtime accumulators, not save fields; cryptology-owner pointer presence is not inferred from an omitted save block", "RaidIntelInputs.country_defense / crypto_strength / operatives.defense / operatives.context");
    Ok(())
}

fn compare_incoming_actions(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut by_country = BTreeMap::<&[u8], Vec<_>>::new();
    for actual in complete::<tables::IncomingDiplomaticActions>(frame)? {
        let tag = required_country_tag(actual.country, countries)?;
        by_country.entry(tag).or_default().push(actual);
    }
    let mut matched = 0;
    for (tag, expected) in report.canonical_countries(&save.countries) {
        let label = format!("{}.incoming_diplomatic_action", text(tag));
        let actual = by_country.remove(tag.as_slice()).unwrap_or_default();
        let Some(expected) = &expected.incoming_actions else {
            if !actual.is_empty() {
                report.difference(&label, actual.len(), "absent queue object");
            }
            report.limitation(
                "a country without a serialized incoming queue block has no native queue object to compare",
                label,
            );
            continue;
        };
        equal(
            report,
            &format!("{label}.count"),
            actual.len(),
            expected.len(),
        );
        let mut recorded = BTreeMap::new();
        for row in &actual {
            if recorded.insert(row.ordinal, *row).is_some() {
                return Err(invalid("duplicate recorded incoming action index"));
            }
        }
        for expected in expected {
            let label = format!("{label}[{}]", expected.ordinal);
            let Some(actual) = recorded.remove(&expected.ordinal) else {
                report.difference(label, "absent", expected.id);
                continue;
            };
            equal(report, &format!("{label}.id"), actual.handle, expected.id);
            equal(
                report,
                &format!("{label}.initiator_matters"),
                actual.action_type as u8 != 0,
                expected.initiator_matters.ok_or_else(|| {
                    invalid("incoming diplomatic action lacks saved initiator_matters")
                })?,
            );
            for (name, captured, saved) in [
                ("actor", actual.actor, &expected.actor),
                (
                    "original_actor",
                    actual.original_actor,
                    &expected.original_actor,
                ),
                ("recipient", actual.recipient, &expected.recipient),
                (
                    "original_recipient",
                    actual.original_recipient,
                    &expected.original_recipient,
                ),
            ] {
                match super::country_tag(captured, countries)? {
                    Some(tag) => equal(report, &format!("{label}.{name}"), tag, saved.as_slice()),
                    None => {
                        report.difference(
                            format!("{label}.{name}"),
                            captured,
                            String::from_utf8_lossy(saved).into_owned(),
                        );
                    }
                }
            }
            equal(
                report,
                &format!("{label}.date"),
                actual.hour,
                expected.date.engine_hour()?,
            );
            equal(
                report,
                &format!("{label}.last_command_date"),
                actual.last_command_hour,
                expected.last_command_date.engine_hour()?,
            );
            matched += 1;
        }
        for ordinal in recorded.into_keys() {
            report.difference(format!("{label}[{ordinal}]"), "present", "absent");
        }
    }
    for (tag, rows) in by_country {
        report.difference(
            format!("{}.incoming_diplomatic_action", text(tag)),
            rows.len(),
            "country absent from the save",
        );
    }
    report.limitation(
        "the game zeroes the wrapper's byte and no writer serializes it; the action body's definition name supplies its kind, which is not captured",
        "IncomingDiplomaticActions.status and kind",
    );
    report.limitation(
        "The action writer saves its body type; the historical recorded action_type retains the raw dword, whose low byte is initiator_matters",
        "IncomingDiplomaticActions.type",
    );
    report.compared("IncomingDiplomaticActions", matched);
    Ok(())
}

fn compare_operative_memberships(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    const HANDLE_TYPE: u32 = 4713;
    type SavedActive<'a> = BTreeMap<(u64, Vec<u8>), Vec<(u32, &'a saved::OperativeEntry)>>;
    let mut saved_active = SavedActive::new();
    let mut saved_recruit: BTreeMap<(u64, Vec<u8>, u8), Vec<&saved::OperativeEntry>> =
        BTreeMap::new();
    let pool_a_key = fixed(tokens, FixedToken::OperativeRecruitmentPool).filter(|name| !name.contains(&0));
    let mut operation_targets = BTreeMap::new();
    for (owner, country) in report.canonical_countries(&save.countries) {
        if let Some(running) = country
            .operations
            .as_ref()
            .and_then(|ops| ops.running.as_ref())
        {
            for instance in running {
                if operation_targets
                    .insert(instance.id, instance.target.as_slice())
                    .is_some()
                {
                    return Err(invalid(
                        "duplicate saved operation reference across countries",
                    ));
                }
            }
        }
        let Some(agency) = &country.agency else {
            continue;
        };
        for (ordinal, entry) in agency.operatives.iter().enumerate() {
            if (entry.id & 0xffff_ffff) != u64::from(HANDLE_TYPE) {
                return Err(invalid("saved operative handle has an unexpected type"));
            }
            saved_active
                .entry((entry.id, owner.clone()))
                .or_default()
                .push((ordinal as u32, entry));
        }
        if let Some(recruitment) = &agency.recruitment {
            let mut rosters = vec![
                (2, &recruitment.recruitable),
                (3, &recruitment.not_to_spy_master),
            ];
            for (name, entries) in &recruitment.other_rosters {
                if pool_a_key == Some(name.as_slice()) {
                    rosters.push((1, entries));
                } else {
                    report.limitation(
                        "saved recruitment roster lacks an identified recorded token; entries retained and counted",
                        format!("{}.recruitment.{}: {} entries", text(owner), text(name), entries.len()),
                    );
                }
            }
            for (kind, entries) in rosters {
                for entry in entries {
                    if (entry.id & 0xffff_ffff) != u64::from(HANDLE_TYPE) {
                        return Err(invalid("saved recruitment handle has an unexpected type"));
                    }
                    saved_recruit
                        .entry((entry.id, owner.clone(), kind))
                        .or_default()
                        .push(entry);
                }
            }
        }
    }
    if saved_recruit.values().any(|entries| entries.len() != 1) {
        return Err(invalid("duplicate saved operative membership identity"));
    }
    let mut recorded = BTreeMap::new();
    for actual in complete::<tables::OperativeMemberships>(frame)? {
        if (actual.id & 0xffff_ffff) != u64::from(HANDLE_TYPE) {
            return Err(invalid("recorded operative handle has an unexpected type"));
        }
        let roster = required_country_tag(actual.roster_country, countries)?;
        country(save, roster)?;
        if actual.owner_country != 0 {
            country_tag(actual.owner_country, countries)?;
        }
        if actual.capturer_country != 0 {
            country_tag(actual.capturer_country, countries)?;
        }
        let ordinal = report
            .recorded(
                &actual.ordinal,
                "OperativeMemberships.ordinal",
                format!(
                    "{}.roster{}.operative.{}.ordinal",
                    text(roster),
                    actual.roster_kind,
                    actual.id
                ),
            )
            .copied();
        if recorded
            .insert(
                (actual.id, roster.to_vec(), actual.roster_kind),
                (actual, ordinal),
            )
            .is_some()
        {
            return Err(invalid("duplicate recorded operative membership identity"));
        }
    }
    let assignment_names = assignment_literals(tokens);
    let nationalities_key = fixed(tokens, FixedToken::OperativeNationalities);
    let assignment_key = fixed(tokens, FixedToken::OperativeAssignment);
    let literals = || OperativeLiterals {
        assignment_names: assignment_names.as_ref(),
        nationalities_key,
        assignment_key,
        tokens,
        operation_targets: &operation_targets,
    };
    let mut matched = 0;
    for ((id, owner), entries) in saved_active {
        let actual = recorded.remove(&(id, owner.clone(), 0));
        let unique_position = entries.len() == 1;
        if !unique_position {
            report.limitation(
                "repeated saved operative handle has multiple serialized positions; the single recorded membership cannot certify each repeated ordinal",
                format!("{}.operative.{id}.ordinal", text(&owner)),
            );
        }
        for (occurrence, (ordinal, expected)) in entries.into_iter().enumerate() {
            let label = format!("{}.operative.{id}#{occurrence}", text(&owner));
            let Some((actual, captured_ordinal)) = actual else {
                report.difference(label, "absent", expected.id);
                continue;
            };
            matched += 1;
            if let Some(actual) = captured_ordinal.filter(|_| unique_position) {
                equal(report, &format!("{label}.ordinal"), actual, ordinal);
            }
            compare_operative_row(report, &label, actual, expected, countries, literals())?;
        }
    }
    for ((id, owner, kind), entries) in saved_recruit {
        let actual = recorded.remove(&(id, owner.clone(), kind));
        for (occurrence, expected) in entries.into_iter().enumerate() {
            let label = format!("{}.recruitment.{id}#{occurrence}", text(&owner));
            let Some((actual, _)) = actual else {
                report.difference(label, "absent", expected.id);
                continue;
            };
            matched += 1;
            compare_operative_row(report, &label, actual, expected, countries, literals())?;
        }
    }
    for ((id, roster, kind), _) in recorded {
        if kind == 1 && pool_a_key.is_none() {
            report.limitation("operative POOL_A token 0x4B44 has no exact recorded spelling; row retained and counted",
                format!("{}.roster{kind}.operative.{id}", text(&roster)));
            continue;
        }
        report.difference(
            format!("{}.roster{kind}.operative.{id}", text(&roster)),
            "present",
            "absent from the save",
        );
    }
    report.compared("OperativeMemberships", matched);
    for roster in [FixedToken::OperativeRecruitable, FixedToken::OperativeRecruitableWithoutSpyMaster] {
        if fixed(tokens, roster).is_none() {
            report.limitation(
                "operative recruitment roster token has no exact LexicalTokens spelling",
                roster.mismatch(),
            );
        }
    }
    if pool_a_key.is_none() {
        report.limitation(
            "operative POOL_A token 0x4B44 has no exact recorded spelling; saved named recruitment lists are retained and counted",
            "OperativeMemberships.roster_kind=1",
        );
    }
    if nationalities_key.is_none() {
        report.limitation(
            "operative nationalities literal (token 0x3D12) has no exact LexicalTokens entry; comparison verifies presence/counts and ids, not literal names",
            format!("0x3D12={:?}", nationalities_key.map(String::from_utf8_lossy)),
        );
    }
    if assignment_key.is_none() || assignment_names.is_none() {
        report.limitation(
            "operative assignment literals (0x1B7 with 0x4A51/0x4A52/0x4A53/0x4A50/0x336C/0x394C) resolve via LexicalTokens where exact; missing or NUL entries leave state values unverified beyond presence/counts and ids",
            format!("0x1B7={:?}", assignment_key.map(String::from_utf8_lossy)),
        );
    }
    report.limitation(
        "the operative owner_country reference and the unmatched operative field have no proved save mapping beyond the joined identity; retained natively but not verified here",
        "OperativeMemberships.owner, fd0",
    );
    report.limitation(
        "mission detection trial dispatches spotted on_action without a persistent detection flag; operative serializer saves no universal detected/exposed state",
        "operative detection events are not serialized or recorded; captured assignment/capturer/date remain separate saved facts",
    );
    Ok(())
}

struct OperativeLiterals<'a> {
    assignment_names: Option<&'a BTreeMap<u32, &'a [u8]>>,
    nationalities_key: Option<&'a [u8]>,
    assignment_key: Option<&'a [u8]>,
    tokens: &'a TokenNames<'a>,
    operation_targets: &'a BTreeMap<u64, &'a [u8]>,
}

fn compare_operative_row(
    report: &mut Report,
    label: &str,
    actual: &replay_data::rows::OperativeMembershipRow,
    expected: &saved::OperativeEntry,
    countries: &BTreeMap<u32, &CountryRow>,
    literals: OperativeLiterals<'_>,
) -> io::Result<()> {
    let _ = (literals.nationalities_key, expected.nationalities.len());
    equal(
        report,
        &format!("{label}.skill"),
        actual.skill,
        expected.skill,
    );
    match &expected.experience {
        Some(decimal) => report.scalar(
            label,
            "experience",
            Some(actual.experience_raw),
            Some(decimal),
        ),
        None => equal(
            report,
            &format!("{label}.experience"),
            actual.experience_raw,
            0,
        ),
    }
    match (&expected.captured, actual.capturer_country) {
        (None, 0) => {}
        (None, raw) => report.difference(format!("{label}.capturer"), raw, "absent"),
        (Some(tag), raw) => {
            if raw == 0 {
                report.difference(format!("{label}.capturer"), 0, text(tag));
            } else {
                equal(
                    report,
                    &format!("{label}.capturer"),
                    country_tag(raw, countries)?,
                    Some(tag.as_slice()),
                );
            }
            equal(
                report,
                &format!("{label}.capture_date"),
                Some(actual.captured_hour),
                saved_hour(expected.capture_date)?,
            );
        }
    }
    compare_assignment(
        report,
        label,
        actual.assignment,
        expected,
        literals.assignment_names,
        literals.assignment_key,
    );
    if actual.assignment == engine_native_intelligence::coperative_leader::COOLDOWN_ASSIGNMENT {
        compare_cooldown(
            report,
            label,
            (
                actual
                    .cooldown_kind
                    .require("cooldown kind")
                    .ok()
                    .copied()
                    .flatten(),
                actual
                    .cooldown_start_hour
                    .require("cooldown start")
                    .ok()
                    .copied()
                    .flatten(),
                actual
                    .cooldown_end_hour
                    .require("cooldown end")
                    .ok()
                    .copied()
                    .flatten(),
            ),
            expected,
        )?;
    }
    let saved_action = expected.mission_present;
    equal(
        report,
        &format!("{label}.action_present"),
        actual.action_variant.is_some(),
        saved_action,
    );
    compare_operative_placement(report, label, actual, expected, countries, &literals)?;
    Ok(())
}

fn compare_operative_placement(
    report: &mut Report,
    label: &str,
    actual: &replay_data::rows::OperativeMembershipRow,
    expected: &saved::OperativeEntry,
    countries: &BTreeMap<u32, &CountryRow>,
    literals: &OperativeLiterals<'_>,
) -> io::Result<()> {
    if let Some(variant) = actual.action_variant {
        let id = variant
            .checked_sub(1)
            .and_then(|index| engine_native_intelligence::operative_action::SAVE_TOKENS.get(index as usize))
            .ok_or_else(|| invalid("recorded operative mission variant is unsupported"))?;
        if let Some(name) = fixed(literals.tokens, *id).filter(|name| !name.contains(&0)) {
            equal(
                report,
                &format!("{label}.mission_name"),
                Some(name),
                expected.mission_name.as_deref(),
            );
        } else {
            report.limitation(
                "operative mission definition token has no exact LexicalTokens entry",
                format!("{label}.variant={variant} token={:#x}", id.id()),
            );
        }
    }
    if let Some(operation) = report
        .recorded(&actual.operation, "OperativeMemberships.operation", label)
        .copied()
    {
        equal(
            report,
            &format!("{label}.operation"),
            operation,
            expected.operation,
        );
    }
    if fixed(literals.tokens, FixedToken::OperativeName).is_some() {
        if let Some(name) = report.recorded(&actual.name, "OperativeMemberships.name", label) {
            equal(
                report,
                &format!("{label}.name"),
                name.as_slice(),
                expected.name.as_deref().unwrap_or_default(),
            );
        }
    } else {
        report.limitation(
            "operative name token 0x1B has no exact LexicalTokens entry",
            label,
        );
    }
    if fixed(literals.tokens, FixedToken::OperativeTarget).is_none() {
        report.limitation(
            "operative target token 0x6B has no exact LexicalTokens entry",
            label,
        );
        return Ok(());
    }
    let Some(actual_target) = report
        .recorded(
            &actual.target_country,
            "OperativeMemberships.target_country",
            label,
        )
        .copied()
    else {
        return Ok(());
    };
    let target = match actual.assignment {
        3 if expected.mission_present => expected.mission_target.as_deref(),
        4 => {
            let Some(reference) = expected.operation else {
                report.difference(
                    format!("{label}.active_operation"),
                    "absent reference",
                    "running operation reference",
                );
                return Ok(());
            };
            let Some(target) = literals.operation_targets.get(&reference) else {
                report.difference(
                    format!("{label}.active_operation {reference}"),
                    "absent from running operations",
                    "running operation",
                );
                return Ok(());
            };
            Some(*target)
        }
        _ => None,
    };
    let actual_target = actual_target
        .map(|raw| required_country_tag(raw, countries))
        .transpose()?;
    equal(
        report,
        &format!("{label}.target_country"),
        actual_target,
        target,
    );
    Ok(())
}

fn assignment_literals<'a>(tokens: &TokenNames<'a>) -> Option<BTreeMap<u32, &'a [u8]>> {
    let names: BTreeMap<u32, &[u8]> = engine_native_intelligence::coperative_leader::ASSIGNMENT_LITERALS
        .into_iter()
        .zip(0..)
        .filter_map(|(literal, value)| fixed(tokens, literal).map(|name| (value, name)))
    .collect();
    (names.len() == 6 && !names.values().any(|name| name.contains(&0))).then_some(names)
}

fn compare_assignment(
    report: &mut Report,
    label: &str,
    actual: u32,
    expected: &saved::OperativeEntry,
    names: Option<&BTreeMap<u32, &[u8]>>,
    key: Option<&[u8]>,
) {
    let (Some(names), Some(state), Some(_)) = (names, &expected.state, key) else {
        return;
    };
    match names.iter().find(|(_, name)| **name == state.as_slice()) {
        Some((value, _)) => equal(report, &format!("{label}.assignment"), actual, *value),
        None => report.difference(
            format!("{label}.assignment"),
            actual,
            String::from_utf8_lossy(state).into_owned(),
        ),
    }
}

fn compare_cooldown(
    report: &mut Report,
    label: &str,
    operands: (Option<u32>, Option<i32>, Option<i32>),
    expected: &saved::OperativeEntry,
) -> io::Result<()> {
    let (Some(kind), Some(start), Some(end)) = operands else {
        report.limitation("cooldown operands were not recorded in this layout", label);
        return Ok(());
    };
    let reason: &[u8] = match kind {
        1 => b"reassigned",
        2 => b"harmed",
        3 => b"forced_into_hiding",
        4 => b"deployed",
        5 => b"withdrawing",
        _ => b"",
    };
    equal(
        report,
        &format!("{label}.cooldown_reason"),
        (kind != 0).then_some(reason),
        expected.cooldown_reason.as_deref(),
    );
    if kind != 0 {
        equal(
            report,
            &format!("{label}.leader_cooldown_start_date"),
            Some(start),
            saved_hour(expected.cooldown_start_date)?,
        );
        equal(
            report,
            &format!("{label}.leader_modifier_enable_date"),
            Some(end),
            saved_hour(expected.cooldown_end_date)?,
        );
    } else {
        report.limitation("native kind0 omits both cooldown dates from saves", label);
    }
    Ok(())
}

fn compare_operative_missions(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let handle_type = u64::from(engine_native_intelligence::coperative_leader::HANDLE_TYPE);
    type SavedActive<'a> = BTreeMap<(u64, Vec<u8>), Vec<(u32, &'a saved::OperativeEntry)>>;
    let mut saved_active = SavedActive::new();
    for (owner, country) in report.canonical_countries(&save.countries) {
        let Some(agency) = &country.agency else {
            continue;
        };
        for (ordinal, entry) in agency.operatives.iter().enumerate() {
            if (entry.id & 0xffff_ffff) != handle_type {
                return Err(invalid("saved operative handle has an unexpected type"));
            }
            saved_active
                .entry((entry.id, owner.clone()))
                .or_default()
                .push((ordinal as u32, entry));
        }
    }
    let mut recorded = BTreeMap::new();
    for actual in complete::<tables::OperativeMissions>(frame)? {
        if (actual.id & 0xffff_ffff) != handle_type {
            return Err(invalid("recorded operative handle has an unexpected type"));
        }
        let roster = required_country_tag(actual.roster_country, countries)?;
        country(save, roster)?;
        if actual.owner_country != 0 {
            country_tag(actual.owner_country, countries)?;
        }
        if recorded
            .insert((actual.id, roster.to_vec()), actual)
            .is_some()
        {
            return Err(invalid("duplicate recorded operative mission identity"));
        }
    }
    let assignment_names = assignment_literals(tokens);
    let assignment_key = fixed(tokens, FixedToken::OperativeAssignment);
    let target_key = fixed(tokens, FixedToken::OperativeTarget).is_some();
    let mut matched = 0;
    for ((id, owner), entries) in saved_active {
        let label = format!("{}.operative.{id}", text(&owner));
        let Some(actual) = recorded.remove(&(id, owner)) else {
            report.difference(&label, "absent", "active roster entry");
            continue;
        };
        matched += 1;
        if entries.len() != 1 {
            report.difference(format!("{label}.occurrences"), 1, entries.len());
        }
        let (ordinal, expected) = entries[0];
        equal(report, &format!("{label}.ordinal"), actual.ordinal, ordinal);
        compare_assignment(
            report,
            &label,
            actual.assignment,
            expected,
            assignment_names.as_ref(),
            assignment_key,
        );
        if actual.assignment == engine_native_intelligence::coperative_leader::COOLDOWN_ASSIGNMENT {
            compare_cooldown(
                report,
                &label,
                (
                    actual.cooldown_kind,
                    actual.cooldown_start_hour,
                    actual.cooldown_end_hour,
                ),
                expected,
            )?;
        }
        equal(
            report,
            &format!("{label}.mission_present"),
            actual.variant.is_some(),
            expected.mission_present,
        );
        equal(
            report,
            &format!("{label}.gfx"),
            (!actual.portrait.is_empty()).then_some(actual.portrait.as_slice()),
            expected.gfx.as_deref(),
        );
        let Some(variant) = actual.variant else {
            continue;
        };
        let definition = variant
            .checked_sub(1)
            .and_then(|index| engine_native_intelligence::operative_action::SAVE_TOKENS.get(index as usize))
            .ok_or_else(|| invalid("recorded operative mission variant is unsupported"))?;
        match fixed(tokens, *definition).filter(|name| !name.contains(&0)) {
            Some(name) => equal(
                report,
                &format!("{label}.mission_name"),
                Some(name),
                expected.mission_name.as_deref(),
            ),
            None => report.limitation(
                "operative mission definition token has no exact LexicalTokens entry",
                format!("{label}.variant={variant} token={:#x}", definition.id()),
            ),
        }
        if target_key {
            let target = actual
                .target_country
                .filter(|&raw| (raw as i32) > 0)
                .map(|raw| required_country_tag(raw, countries))
                .transpose()?;
            equal(
                report,
                &format!("{label}.mission_target"),
                target,
                expected.mission_target.as_deref(),
            );
        } else {
            report.limitation(
                "operative target token 0x6B has no exact LexicalTokens entry",
                &label,
            );
        }
        equal(
            report,
            &format!("{label}.mission_state"),
            actual.target_state,
            expected.mission_state,
        );
        equal(
            report,
            &format!("{label}.mission_ideology"),
            (!actual.ideology.is_empty()).then_some(actual.ideology.as_slice()),
            expected.mission_ideology.as_deref(),
        );
    }
    for ((id, roster), _) in recorded {
        report.difference(
            format!("{}.operative.{id}", text(&roster)),
            "present",
            "absent from the save",
        );
    }
    report.compared("OperativeMissions", matched);
    if assignment_key.is_none() || assignment_names.is_none() {
        report.limitation(
            "operative assignment literals (0x1B7 with 0x4A51/0x4A52/0x4A53/0x4A50/0x336C/0x394C) resolve via LexicalTokens where exact; missing or NUL entries leave state values unverified beyond presence/counts and ids",
            format!("OperativeMissions 0x1B7={:?}", assignment_key.map(String::from_utf8_lossy)),
        );
    }
    report.limitation(
        "the operative writer saves no pending mission; the mission a relocating operative carries until it arrives has no save counterpart",
        "OperativeMissions.pending_variant / pending_country / pending_state / pending_ideology",
    );
    report.limitation(
        "the operative owner_country reference has no proved save mapping beyond the joined identity; retained natively but not verified here",
        "OperativeMissions.owner_country",
    );
    report.limitation(
        "the operative writer saves no root-out-resistance operands; the owner's and the operative's effective factors and the nationality match are the hour's accumulator and roster reads",
        "OperativeMissions.root_out_country_factor / root_out_operative_factor / root_out_nationality: runtime-only; no text-save equality claim",
    );
    Ok(())
}

fn compare_cryptology(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut saved = BTreeMap::new();
    for (owner, country) in report.canonical_countries(&save.countries) {
        let Some(cryptology) = country
            .agency
            .as_ref()
            .and_then(|agency| agency.cryptology.as_ref())
        else {
            continue;
        };
        let Some(targets) = &cryptology.targets else {
            continue;
        };
        for entry in targets {
            if !save.countries.contains_key(&entry.target) {
                return Err(invalid("unknown saved cryptology target country"));
            }
            if saved
                .insert((owner.clone(), entry.target.clone()), entry)
                .is_some()
            {
                return Err(invalid("duplicate saved cryptology target"));
            }
        }
    }
    let mut recorded = BTreeMap::new();
    for actual in complete::<tables::Cryptology>(frame)? {
        let owner = required_country_tag(actual.owner_country, countries)?;
        let target = required_country_tag(actual.target_country, countries)?;
        country(save, owner)?;
        country(save, target)?;
        if recorded
            .insert((owner.to_vec(), target.to_vec()), actual)
            .is_some()
        {
            return Err(invalid("duplicate recorded cryptology target"));
        }
    }
    let mut matched = 0;
    for ((owner, target), expected) in &saved {
        let label = format!("{}.cryptology.{}", text(owner), text(target));
        let Some(actual) = recorded.remove(&(owner.clone(), target.clone())) else {
            report.difference(&label, "absent", text(target));
            continue;
        };
        matched += 1;
        report.scalar(
            &label,
            "amount",
            Some(actual.amount_raw),
            expected.amount.as_ref(),
        );
        equal(
            report,
            &format!("{label}.decryption"),
            actual.decrypting != 0,
            expected.decryption.unwrap_or(false),
        );
        if actual.decrypting > 1 {
            report.limitation(
                "yes/no decryption flag cannot certify noncanonical raw byte bits",
                &label,
            );
        }
        if actual.bonus_days != -1 || actual.bonus_active != 0 {
            report.limitation(
                "cryptology bonus_days (0x296D) and bonus_active (0x2C7E) have no proved save key in the observed live shapes (all six ENG targets omit them); retained native values are not verified here",
                format!("{label}.bonus_days={} bonus_active={}", actual.bonus_days, actual.bonus_active),
            );
        }
        if expected.date.is_some() {
            report.limitation(
                "cryptology engine-hour date (with its saved sentinel) has no recorded field; save dates are retained but not verified",
                format!("{label}.date"),
            );
        }
    }
    for ((owner, target), _) in recorded {
        report.difference(
            format!("{}.cryptology.{}", text(&owner), text(&target)),
            "present",
            "absent from the save",
        );
    }
    report.compared("Cryptology", matched);
    report.limitation(
        "cryptology flag (token 0x2A7) has no recorded field and no proved save key; retained natively but not verified",
        "Cryptology.extra_2a7",
    );
    report.limitation(
        "cryptology intel-source payload (0x4B34) has no recorded field; save countries are retained but not equated to native references",
        "Cryptology.intel_source",
    );
    Ok(())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NetworkState {
    state: i32,
    strength: Option<i64>,
    selector: i32,
    local_strength: i64,
    gain: i64,
    gain_from_operatives: i64,
    gain_from_adjacency: i64,
    local_quiet: bool,
    gain_factor: Option<i64>,
    strength_target: Option<i64>,
    target_from_operatives: Option<i64>,
    target_from_counterintelligence: Option<i64>,
    subnetwork_quiet: bool,
}

impl NetworkState {
    fn recorded(row: &replay_data::rows::IntelNetworkRow) -> Self {
        let subnetwork = |value: Option<i64>| value.filter(|_| row.subnetwork_selector >= 0);
        Self {
            state: row.state_id,
            strength: subnetwork(row.strength_raw),
            selector: row.subnetwork_selector,
            local_strength: row.local_strength_raw,
            gain: row.gain_raw,
            gain_from_operatives: row.gain_from_operatives_raw,
            gain_from_adjacency: row.gain_from_adjacency_raw,
            local_quiet: row.local_quiet != 0,
            gain_factor: subnetwork(row.gain_factor_raw),
            strength_target: subnetwork(row.strength_target_raw),
            target_from_operatives: subnetwork(row.target_from_operatives_raw),
            target_from_counterintelligence: subnetwork(row.target_from_counterintelligence_raw),
            subnetwork_quiet: row.subnetwork_quiet != 0,
        }
    }
}

fn compare_intel_networks(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut saved = BTreeMap::<(u32, Vec<u8>), Vec<NetworkState>>::new();
    let slots: BTreeSet<u32> = countries.values().map(|row| row.canonical_slot).collect();
    if let Some(operatives) = &save.strategic_operatives {
        for operative in operatives.values() {
            for network in &operative.networks {
                if !save.countries.contains_key(&network.target) {
                    return Err(invalid("unknown saved intel network target"));
                }
                if !slots.contains(&operative.index) {
                    return Err(invalid("saved intel network owner slot is unknown"));
                }
                let entries = saved
                    .entry((operative.index, network.target.clone()))
                    .or_default();
                for (index, (state, selector)) in
                    network.state_ids.iter().zip(&network.selectors).enumerate()
                {
                    let subnetwork = if *selector < 0 {
                        None
                    } else {
                        Some(network.subnetworks.get(*selector as usize).ok_or_else(|| {
                            invalid("saved intel subnetwork selector outside array")
                        })?)
                    };
                    let local_quiet = usize::try_from(*selector)
                        .ok()
                        .and_then(|selector| network.local_quiet.get(selector))
                        .copied()
                        .unwrap_or(false);
                    entries.push(NetworkState {
                        state: *state,
                        strength: subnetwork.map(|sub| sub.strength.raw),
                        selector: *selector,
                        local_strength: network.strengths[index].raw,
                        gain: network.gains[index].raw,
                        gain_from_operatives: network.gains_from_operatives[index].raw,
                        gain_from_adjacency: network.gains_from_adjacency[index].raw,
                        local_quiet,
                        gain_factor: subnetwork.map(|sub| sub.gain_factor.raw),
                        strength_target: subnetwork.map(|sub| sub.strength_target.raw),
                        target_from_operatives: subnetwork
                            .map(|sub| sub.target_from_operatives.raw),
                        target_from_counterintelligence: subnetwork
                            .map(|sub| sub.target_from_counterintelligence.raw),
                        subnetwork_quiet: subnetwork.is_some_and(|sub| sub.quiet),
                    });
                }
            }
        }
    }
    for entries in saved.values_mut() {
        entries.sort_unstable_by_key(|entry| entry.state);
    }
    let mut recorded = BTreeMap::<(u32, Vec<u8>), Vec<&replay_data::rows::IntelNetworkRow>>::new();
    for actual in complete::<tables::IntelNetworks>(frame)? {
        let owner = required_country_tag(actual.owner_country, countries)?;
        let target = required_country_tag(actual.target_country, countries)?;
        country(save, owner)?;
        country(save, target)?;
        let owner_slot = countries
            .get(&actual.owner_country)
            .ok_or_else(|| invalid("recorded intel owner reference is unknown"))?
            .canonical_slot;
        recorded
            .entry((owner_slot, target.to_vec()))
            .or_default()
            .push(actual);
    }
    let mut matched = 0;
    for ((owner_slot, target), expected) in &saved {
        let label = format!("intel_network.owner_slot.{owner_slot}.{}", text(target));
        let mut actual = recorded
            .remove(&(*owner_slot, target.clone()))
            .unwrap_or_default()
            .into_iter()
            .map(NetworkState::recorded)
            .collect::<Vec<_>>();
        actual.sort_unstable_by_key(|entry| entry.state);
        if actual.len() != expected.len() {
            report.difference(format!("{label}.count"), actual.len(), expected.len());
        }
        for expected in expected {
            let state = expected.state;
            let Ok(index) = actual.binary_search_by_key(&state, |entry| entry.state) else {
                report.difference(
                    format!("{label}.state.{state}"),
                    "absent",
                    expected.selector,
                );
                continue;
            };
            let actual = &actual[index];
            let field = |name: &str| format!("{label}.state.{state}.{name}");
            equal(
                report,
                &field("local_strength"),
                actual.local_strength,
                expected.local_strength,
            );
            matched += 1;
            equal(
                report,
                &field("selector"),
                actual.selector,
                expected.selector,
            );
            equal(report, &field("gain"), actual.gain, expected.gain);
            equal(
                report,
                &field("gain_from_operatives"),
                actual.gain_from_operatives,
                expected.gain_from_operatives,
            );
            equal(
                report,
                &field("gain_from_adjacency"),
                actual.gain_from_adjacency,
                expected.gain_from_adjacency,
            );
            equal(
                report,
                &field("local_quiet"),
                actual.local_quiet,
                expected.local_quiet,
            );
            for (name, actual, expected) in [
                ("strength", actual.strength, expected.strength),
                ("gain_factor", actual.gain_factor, expected.gain_factor),
                (
                    "strength_target",
                    actual.strength_target,
                    expected.strength_target,
                ),
                (
                    "target_from_operatives",
                    actual.target_from_operatives,
                    expected.target_from_operatives,
                ),
                (
                    "target_from_counterintelligence",
                    actual.target_from_counterintelligence,
                    expected.target_from_counterintelligence,
                ),
            ] {
                if actual != expected {
                    report.difference(field(name), format!("{actual:?}"), format!("{expected:?}"));
                }
            }
            equal(
                report,
                &field("subnetwork_quiet"),
                actual.subnetwork_quiet,
                expected.subnetwork_quiet,
            );
        }
        for entry in &actual {
            let state = entry.state;
            if expected
                .binary_search_by_key(&state, |entry| entry.state)
                .is_err()
            {
                report.difference(format!("{label}.state.{state}"), "present", "absent");
            }
        }
    }
    for ((owner_slot, target), rows) in recorded {
        report.difference(
            format!("intel_network.owner_slot.{owner_slot}.{}", text(&target)),
            rows.len(),
            "absent target",
        );
    }
    let target_key = fixed(tokens, FixedToken::OperativeTarget);
    if target_key.is_none() {
        report.limitation(
            "intel target literal (token 0x6B) has no exact LexicalTokens entry; comparison verifies presence/counts and ids, not the literal name",
            format!("0x6B={:?}", target_key.map(String::from_utf8_lossy)),
        );
    }
    report.compared("IntelNetworks", matched);
    Ok(())
}

fn compare_network_summaries(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::new();
    for row in complete::<tables::IntelNetworkSummaries>(frame)? {
        let owner = countries
            .get(&row.owner_country)
            .ok_or_else(|| invalid("network summary owner is unknown"))?;
        let target = required_country_tag(row.target_country, countries)?;
        if recorded
            .insert((owner.canonical_slot, target.to_vec()), row)
            .is_some()
        {
            return Err(invalid("duplicate network summary pair"));
        }
    }
    let mut matched = 0;
    for operative in save
        .strategic_operatives
        .iter()
        .flat_map(|objects| objects.values())
    {
        for (ordinal, expected) in operative.networks.iter().enumerate() {
            let label = format!(
                "intel_network.owner_slot.{}.{}",
                operative.index,
                text(&expected.target)
            );
            let Some(row) = recorded.remove(&(operative.index, expected.target.clone())) else {
                report.difference(label, "absent", "saved network summary");
                continue;
            };
            let coverage = expected
                .coverage
                .as_ref()
                .ok_or_else(|| invalid("saved network coverage absent"))?;
            equal(
                report,
                &format!("{label}.ordinal"),
                row.ordinal as usize,
                ordinal,
            );
            equal(
                report,
                &format!("{label}.coverage.core_states"),
                row.covered_core_states,
                coverage.core_states,
            );
            equal(
                report,
                &format!("{label}.coverage.controlled_states"),
                row.covered_controlled_states,
                coverage.controlled_states,
            );
            equal(
                report,
                &format!("{label}.coverage.owned_worth"),
                row.covered_worth,
                coverage.owned_worth,
            );
            report.scalar(
                &label,
                "strength_sum",
                Some(row.controlled_strength_sum),
                expected.strength_sum.as_ref(),
            );
            report.scalar(
                &label,
                "strength_sum_over_cores",
                Some(row.core_strength_sum),
                expected.strength_sum_over_cores.as_ref(),
            );
            report.scalar(
                &label,
                "state_strength_max",
                Some(row.max_state_strength),
                expected.state_strength_max.as_ref(),
            );
            matched += 1;
        }
    }
    for ((owner, target), _) in recorded {
        report.difference(
            format!("intel_network.owner_slot.{owner}.{}", text(&target)),
            "recorded network summary",
            "absent",
        );
    }
    report.compared("IntelNetworkSummaries", matched);
    Ok(())
}

fn compare_propaganda(
    frame: &DecodedFrame,
    save: &saved::Pack,
    report: &mut Report,
) -> io::Result<()> {
    use replay_data::rows::PropagandaEffortRow;
    let rows = complete::<tables::PropagandaEfforts>(frame)?;
    let mut actual = BTreeMap::<u32, Vec<&PropagandaEffortRow>>::new();
    for row in rows {
        actual.entry(row.slot).or_default().push(row);
    }
    let mut matched = 0;
    for (&slot, expected) in save.strategic_operatives.iter().flatten() {
        let label = format!("strategic_operative.{slot}.propaganda");
        let Some(mut entries) = actual.remove(&slot) else {
            report.difference(
                label,
                "absent",
                "saved strategic operative history and drift",
            );
            continue;
        };
        entries.sort_unstable_by_key(|row| row.sequence);
        if entries
            .windows(2)
            .any(|pair| pair[0].sequence == pair[1].sequence)
        {
            return Err(invalid("duplicate recorded propaganda sequence"));
        }
        let header = entries
            .pop()
            .filter(|row| row.sequence == u64::MAX)
            .ok_or_else(|| invalid("recorded propaganda history lacks its owner header"))?;
        if entries.iter().any(|row| row.country != header.country) {
            return Err(invalid(
                "propaganda history and header name different native owners",
            ));
        }
        equal(
            report,
            &format!("{label}.recent_propaganda_effort.len"),
            entries.len(),
            expected.recent_propaganda_effort.len(),
        );
        for (ordinal, (row, saved)) in entries
            .iter()
            .zip(&expected.recent_propaganda_effort)
            .enumerate()
        {
            equal(
                report,
                &format!("{label}.recent_propaganda_effort.{ordinal}.stability"),
                row.stability,
                saved.stability,
            );
            equal(
                report,
                &format!("{label}.recent_propaganda_effort.{ordinal}.war_support"),
                row.war_support,
                saved.war_support,
            );
        }
        let drift = PropagandaEffortRow::weekly_drift(rows, slot)
            .ok_or_else(|| invalid("propaganda weekly drift header absent"))?;
        equal(
            report,
            &format!("{label}.propaganda_weekly_drift.stability"),
            drift.0,
            expected.propaganda_weekly_drift.stability,
        );
        equal(
            report,
            &format!("{label}.propaganda_weekly_drift.war_support"),
            drift.1,
            expected.propaganda_weekly_drift.war_support,
        );
        matched += 1;
    }
    for (slot, _) in actual {
        report.difference(
            format!("strategic_operative.{slot}.propaganda"),
            "recorded",
            "absent from save",
        );
    }
    report.compared("PropagandaEfforts", matched);
    Ok(())
}

fn compare_strategic_operatives(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::new();
    for row in complete::<tables::StrategicOperatives>(frame)? {
        let owner = countries
            .get(&row.country)
            .ok_or_else(|| invalid("recorded strategic operative owner is unknown"))?;
        if owner.canonical_slot != row.slot {
            return Err(invalid(
                "recorded strategic operative owner is not its slot's country",
            ));
        }
        if recorded
            .insert(row.slot, (owner.tag.as_slice(), row))
            .is_some()
        {
            return Err(invalid("duplicate recorded strategic operative slot"));
        }
    }
    let slots: BTreeSet<u32> = countries.values().map(|row| row.canonical_slot).collect();
    let mut matched = 0;
    let mut countryless = 0_usize;
    for (slot, expected) in save.strategic_operatives.iter().flatten() {
        let Some((tag, row)) = recorded.remove(slot) else {
            if slots.contains(slot) {
                report.difference(format!("strategic_operative.{slot}"), "absent", "present");
            } else {
                countryless += 1;
            }
            continue;
        };
        matched += 1;
        let label = format!("{}.strategic_operative", text(tag));
        report.scalar(
            &label,
            "subversive_activity_level",
            Some(row.mission_activity),
            expected.mission_activity.as_ref(),
        );
        report.scalar(
            &label,
            "danger_level",
            Some(row.operation_activity),
            expected.operation_activity.as_ref(),
        );
        let trade = expected.trade_influence.as_deref().unwrap_or_default();
        equal(
            report,
            &format!("{label}.trade_influence.count"),
            row.trade_influence.len(),
            trade.len(),
        );
        for (index, (actual, (country, amount))) in
            row.trade_influence.iter().zip(trade).enumerate()
        {
            let entry = format!("{label}.trade_influence[{index}]");
            equal(
                report,
                &format!("{entry}.country"),
                country_tag(actual.owner, countries)?,
                Some(country.as_slice()),
            );
            equal(report, &format!("{entry}.amount"), actual.value, amount.raw);
        }
        let pressure = expected.diplomatic_pressure.as_deref().unwrap_or_default();
        equal(
            report,
            &format!("{label}.diplomatic_pressure.count"),
            row.diplomatic_pressure.len(),
            pressure.len(),
        );
        for (index, (actual, expected)) in row.diplomatic_pressure.iter().zip(pressure).enumerate()
        {
            let entry = format!("{label}.diplomatic_pressure[{index}]");
            equal(
                report,
                &format!("{entry}.country"),
                country_tag(actual.owner, countries)?,
                Some(expected.country.as_slice()),
            );
            equal(
                report,
                &format!("{entry}.opinion"),
                actual.acceptance,
                expected.opinion,
            );
            equal(
                report,
                &format!("{entry}.tension"),
                actual.tension,
                expected.tension,
            );
        }
    }
    for (slot, (tag, _)) in recorded {
        report.difference(
            format!("{}.strategic_operative", text(tag)),
            format!("slot {slot}"),
            "absent from the save",
        );
    }
    report.compared("StrategicOperatives", matched);
    if countryless != 0 {
        report.limitation(
            "the save keys a strategic operative by every manager slot; a slot with no live country has no recorded row",
            format!("StrategicOperatives: {countryless} saved slots without a recorded country"),
        );
    }
    Ok(())
}

fn compare_autonomy(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    _tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::new();
    for actual in complete::<tables::Autonomy>(frame)? {
        let subject = required_country_tag(actual.subject, countries)?;
        country(save, subject)?;
        if recorded.insert(subject.to_vec(), actual).is_some() {
            return Err(invalid("duplicate recorded autonomy subject"));
        }
    }
    let mut matched = 0;
    for (subject, country) in report.canonical_countries(&save.countries) {
        let Some(expected) = country.diplomacy.as_ref().and_then(|d| d.autonomy.as_ref()) else {
            continue;
        };
        let label = format!("autonomy.{}", text(subject));
        let Some(actual) = recorded.remove(subject) else {
            report.difference(&label, "absent", "present in saved diplomacy");
            continue;
        };
        matched += 1;
        report.scalar(
            &label,
            "progress",
            Some(actual.score),
            Some(&expected.progress),
        );
        equal(
            report,
            &format!("{label}.state"),
            actual.state.as_slice(),
            expected.state.as_slice(),
        );
        equal(
            report,
            &format!("{label}.previous"),
            actual.previous.as_deref(),
            expected.previous.as_deref(),
        );
        equal(
            report,
            &format!("{label}.next"),
            actual.next.as_deref(),
            expected.next.as_deref(),
        );
        equal(
            report,
            &format!("{label}.last_modified"),
            actual.last_modified_bits,
            expected.last_modified.engine_hour()? as u32,
        );
    }
    for (subject, _) in recorded {
        report.difference(
            format!("autonomy.{}", text(&subject)),
            "present",
            "absent from saved diplomacy",
        );
    }
    report.compared("Autonomy", matched);
    report.limitation(
        "autonomy lower/upper score bounds are runtime-derived and are not emitted by the game; saved path and effect records have no recorded fields",
        "Autonomy.bounds, path, effects",
    );
    Ok(())
}

fn country<'a>(save: &'a saved::Pack, tag: &[u8]) -> io::Result<&'a saved::Country> {
    save.countries.get(tag).ok_or_else(|| {
        invalid(format!(
            "intel table references unknown saved country {}",
            String::from_utf8_lossy(tag)
        ))
    })
}

fn text(tag: &[u8]) -> String {
    String::from_utf8_lossy(tag).into_owned()
}

fn equal<T: std::fmt::Debug + PartialEq>(report: &mut Report, field: &str, actual: T, expected: T) {
    if actual != expected {
        report.difference(field, actual, expected);
    }
}

fn saved_hour(date: Option<GameDate>) -> io::Result<Option<i32>> {
    date.map(GameDate::engine_hour).transpose()
}

fn token<'a>(tokens: &TokenNames<'a>, id: u32) -> Option<&'a [u8]> {
    tokens.get(&id).copied()
}

fn missing_token_reason(frame: &DecodedFrame) -> &'static str {
    if matches!(
        &*frame.tables[replay_data::rows::TableId::LexicalTokens.index()],
        replay_frame::frame::TableView::Complete(_)
    ) {
        "complete recorded lexical dictionary has no entry for a token resolved by this serializer; the dependent name and fields remain unverified"
    } else {
        "recorded lexical dictionary is unavailable; the dependent token name and fields remain unverified"
    }
}

fn compare_agencies(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut seen = BTreeSet::new();
    let mut matched = 0;
    for actual in complete::<tables::IntelligenceAgencies>(frame)? {
        let tag = required_country_tag(actual.country, countries)?;
        if !seen.insert(tag) {
            return Err(invalid("duplicate resolved agency country"));
        }
        let subject = format!("{}.intelligence_agency", text(tag));
        let Some(expected) = &country(save, tag)?.agency else {
            report.limitation(
                "missing serialized agency payload cannot yet prove a null native agency pointer",
                subject,
            );
            continue;
        };
        matched += 1;
        report.scalar(
            &subject,
            "upgrade_progress",
            Some(actual.upgrade_progress_raw),
            Some(&expected.upgrade_progress),
        );
        equal(
            report,
            &format!("{subject}.is_created"),
            actual.created != 0,
            expected.created,
        );
        if let Some(name) = &expected.name {
            let label = format!("{subject}.name");
            let text = super::serialized_text(report, &label, &actual.name);
            equal(report, &label, text, name.as_slice());
        } else {
            report.difference(
                format!("{subject}.name"),
                String::from_utf8_lossy(&actual.name),
                "missing serialized name",
            );
        }
        report.scalar(
            &subject,
            "defense",
            Some(actual.defense_raw),
            Some(&expected.defense),
        );
        equal(
            report,
            &format!("{subject}.active_count"),
            actual.active_count,
            expected.active_count,
        );
        equal(
            report,
            &format!("{subject}.unknown_f0"),
            actual.unknown_f0,
            expected.unknown_f0,
        );
        equal(
            report,
            &format!("{subject}.admission_ceiling"),
            actual.admission_ceiling,
            expected.admission_ceiling,
        );
        compare_upgrade_in_progress(frame, actual, expected, tokens, &subject, report);
    }
    for (tag, expected) in report.canonical_countries(&save.countries) {
        if expected.agency.is_some() && !seen.contains(tag.as_slice()) {
            report.difference(
                format!("{}.intelligence_agency", text(tag)),
                "missing",
                "present",
            );
        }
    }
    report.compared("IntelligenceAgencies", matched);
    report.limitation("agency max_operative_count names the opaque dword; comparison does not establish its gameplay meaning", "IntelligenceAgencies.unknown_f0");
    Ok(())
}

fn compare_upgrade_in_progress(
    frame: &DecodedFrame,
    actual: &replay_data::rows::IntelligenceAgencyRow,
    expected: &saved::Agency,
    tokens: &TokenNames<'_>,
    subject: &str,
    report: &mut Report,
) {
    use replay_data::rows::Recorded;
    const AUTHENTICATED: u8 = 0;
    const NO_UPGRADE: u8 = 1;
    let label = format!("{subject}.upgrade");
    let Recorded::Value(status) = actual.upgrade_identity_status else {
        report.limitation("the recording predates the upgrade-in-progress reading", label);
        return;
    };
    let Some(key) = &expected.upgrade else {
        equal(report, &label, status, NO_UPGRADE);
        return;
    };
    if status != AUTHENTICATED {
        report.difference(label, format!("identity status {status}"), String::from_utf8_lossy(key));
        return;
    }
    match actual.upgrade_token {
        Recorded::Value(Some(token)) => match self::token(tokens, token) {
            Some(spelled) => equal(report, &label, spelled, key.as_slice()),
            None => report.limitation(missing_token_reason(frame), label.clone()),
        },
        _ => report.difference(label.clone(), "no token", String::from_utf8_lossy(key)),
    }
    let held = expected
        .upgrades
        .iter()
        .find(|level| level.token.eq_ignore_ascii_case(key))
        .map_or(0, |level| level.level);
    let next = Recorded::Value(Some(held.saturating_add(1)));
    equal(report, &format!("{subject}.upgrade_level"), actual.upgrade_level, next);
    report.limitation(
        "the agency_upgrade_time modifier the upgrade's cost needs is runtime-only; the save does not serialize it",
        format!("{subject}.upgrade_time_modifier"),
    );
    report.limitation(
        "the civilian_factory_use modifier, the projects' available civilian factories and the faction's sharing slots the upgrade's daily rate needs are runtime-only; the save does not serialize them",
        format!("{subject}.upgrade_daily_rate"),
    );
}

fn compare_agency_upgrade_levels(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut agencies = BTreeSet::new();
    for agency in complete::<tables::IntelligenceAgencies>(frame)? {
        let tag = required_country_tag(agency.country, countries)?;
        if !agencies.insert(tag) {
            return Err(invalid("duplicate resolved agency country for upgrades"));
        }
    }
    let mut recorded = BTreeMap::<&[u8], BTreeMap<u32, _>>::new();
    let mut refused = Vec::new();
    let acquired = match &*frame.tables[replay_data::rows::TableId::AgencyUpgradeLevels.index()] {
        replay_frame::frame::TableView::Complete(
            replay_data::rows::TableRows::AgencyUpgradeLevels(rows),
        )
        | replay_frame::frame::TableView::Truncated {
            rows: replay_data::rows::TableRows::AgencyUpgradeLevels(rows),
            ..
        } => rows.as_slice(),
        _ => complete::<tables::AgencyUpgradeLevels>(frame)?,
    };
    for row in acquired {
        let tag = required_country_tag(row.country, countries)?;
        if !agencies.contains(tag) {
            return Err(invalid(format!(
                "{}.upgrades[{}] has no matching agency root",
                text(tag),
                row.ordinal
            )));
        }
        if recorded
            .entry(tag)
            .or_default()
            .insert(row.ordinal, row)
            .is_some()
        {
            return Err(invalid(format!(
                "{}.upgrades has duplicate recorded ordinal {}",
                text(tag),
                row.ordinal
            )));
        }
        if row.identity_status != 0 || row.upgrade_token.is_none() || row.branch_token.is_none() {
            refused.push(format!(
                "{}.upgrades[{}] {}, definition {:#x}, branch {:#x}, level {}",
                text(tag),
                row.ordinal,
                engine_native_intelligence::agency_upgrade_levels::status_name(row.identity_status),
                row.definition_pointer,
                row.branch_pointer,
                row.level
            ));
        }
    }
    if !refused.is_empty() {
        return Err(invalid(format!(
            "{} refused acquired-upgrade identities: {}",
            refused.len(),
            refused.join("; ")
        )));
    }
    complete::<tables::AgencyUpgradeLevels>(frame)?;
    let mut matched = 0;
    for (tag, country) in report.canonical_countries(&save.countries) {
        let label = format!("{}.intelligence_agency.upgrades", text(tag));
        let actual = recorded.remove(tag.as_slice()).unwrap_or_default();
        let Some(agency) = &country.agency else {
            if !actual.is_empty() {
                report.difference(&label, actual.len(), "absent serialized agency");
            }
            if agencies.contains(tag.as_slice()) {
                report.limitation(
                    "absent serialized agency cannot certify its acquired array",
                    label,
                );
            }
            continue;
        };
        if !agencies.contains(tag.as_slice()) {
            report.difference(&label, "missing agency read", "present saved agency");
            continue;
        }
        equal(
            report,
            &format!("{label}.count"),
            actual.len(),
            agency.upgrades.len(),
        );
        for (index, expected) in agency.upgrades.iter().enumerate() {
            let ordinal = u32::try_from(index)
                .map_err(|_| invalid("saved acquired upgrade ordinal exceeds u32"))?;
            let label = format!("{label}[{ordinal}]");
            let Some(row) = actual.get(&ordinal) else {
                report.difference(label, "missing ordinal", text(&expected.token));
                continue;
            };
            matched += 1;
            equal(report, &format!("{label}.level"), row.level, expected.level);
            let id = row.upgrade_token.unwrap();
            let name = token(tokens, id).ok_or_else(|| {
                invalid(format!(
                    "{label} upgrade token {id} has no recorded lexical spelling"
                ))
            })?;
            if name.contains(&0) {
                return Err(invalid(format!(
                    "{label} upgrade token {id} contains NUL; save token formatting is unsupported"
                )));
            }
            equal(
                report,
                &format!("{label}.token"),
                name,
                expected.token.as_slice(),
            );
        }
        for (&ordinal, row) in &actual {
            if ordinal as usize >= agency.upgrades.len() {
                report.difference(
                    format!("{label}[{ordinal}]"),
                    format!(
                        "recorded token {:?}, level {}",
                        row.upgrade_token, row.level
                    ),
                    "absent saved ordinal",
                );
            }
        }
    }
    for (tag, rows) in recorded {
        report.difference(
            format!("{}.intelligence_agency.upgrades", text(tag)),
            rows.len(),
            "absent saved country",
        );
    }
    report.compared("AgencyUpgradeLevels", matched);
    report.limitation(
        "the agency writer writes ordered upgrade tokens and signed levels but no definition pointer or branch token; exact token/level agreement cannot independently certify native branch membership",
        "AgencyUpgradeLevels.definition_pointer / branch_pointer / branch_token; coordinated memory/capture assertion remains required",
    );
    Ok(())
}

fn compare_agency_upgrade_identities(
    frame: &DecodedFrame,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    intelligence: Result<&content_reader_military::intelligence::AgencyUpgrades, &str>,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::AgencyUpgradeLevels>(frame)?;
    if rows.is_empty() {
        return Ok(());
    }
    let intelligence = intelligence.map_err(invalid)?;
    for row in rows {
        let country = required_country_tag(row.country, countries)?;
        let label = format!("{}.upgrades[{}]", text(country), row.ordinal);
        let name = |id: Option<u32>, kind: &str| -> io::Result<&str> {
            let id = id.ok_or_else(|| invalid(format!("{label} {kind} token is unavailable")))?;
            let bytes = token(tokens, id).ok_or_else(|| {
                invalid(format!(
                    "{label} {kind} token {id} has no recorded lexical spelling"
                ))
            })?;
            if bytes.contains(&0) {
                return Err(invalid(format!("{label} {kind} token {id} contains NUL")));
            }
            std::str::from_utf8(bytes).map_err(|_| {
                invalid(format!(
                    "{label} {kind} token {id} is not UTF-8; content identity refused"
                ))
            })
        };
        if row.identity_status != 0 {
            return Err(invalid(format!(
                "{label} {} is refused",
                engine_native_intelligence::agency_upgrade_levels::status_name(row.identity_status)
            )));
        }
        let upgrade = name(row.upgrade_token, "upgrade")?;
        let branch = name(row.branch_token, "branch")?;
        if intelligence
            .branch_upgrade(branch, upgrade)
            .map_err(invalid)?
            .is_none()
        {
            report.difference(
                format!("{label}.branch_upgrade"),
                format!("{branch}/{upgrade}"),
                "absent from recorded content stack",
            );
            continue;
        }
        let branches = intelligence.upgrade_branches(upgrade).map_err(invalid)?;
        if branches.len() > 1 {
            report.limitation(
                "saved agency upgrade token has multiple native branch-owned definitions; save format omits the captured branch identity",
                format!(
                    "{label} {upgrade}: {} branches [{}], captured {branch}",
                    branches.len(),
                    branches.iter().map(|definition| definition.branch.as_str()).collect::<Vec<_>>().join(", "),
                ),
            );
        }
        let global = intelligence
            .global_upgrade(upgrade)
            .map_err(invalid)?
            .ok_or_else(|| {
                invalid(format!(
                    "{label} {upgrade} has no global native registry definition"
                ))
            })?;
        if !branch.eq_ignore_ascii_case(&global.branch) {
            report.difference(
                format!("{label}.save_reload_branch"),
                branch,
                global.branch.as_str(),
            );
        }
    }
    Ok(())
}

fn compare_subjects(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::new();
    for actual in complete::<tables::Subjects>(frame)? {
        let first = required_country_tag(actual.overlord, countries)?;
        let second = required_country_tag(actual.subject, countries)?;
        country(save, first)?;
        country(save, second)?;
        if first == second || recorded.insert((first, second), actual).is_some() {
            return Err(invalid("self or duplicate resolved subject relation"));
        }
    }
    let mut seen = BTreeSet::new();
    let mut matched = 0;
    for (owner, country) in report.canonical_countries(&save.countries) {
        let Some(subjects) = country.diplomacy.as_ref().and_then(|d| d.subjects.as_ref()) else {
            continue;
        };
        for expected in subjects {
            let key = (expected.first.as_slice(), expected.second.as_slice());
            if expected.roster_owner != *owner
                || expected.first != *owner
                || expected.target != expected.second
                || key.0 == key.1
                || !save.countries.contains_key(key.1)
                || !seen.insert(key)
            {
                return Err(invalid(
                    "saved subject relation has inconsistent ownership, endpoint or duplicate pair",
                ));
            }
            let label = format!("{}.puppet.{}", text(key.0), text(key.1));
            let Some(actual) = recorded.remove(&key) else {
                report.difference(&label, "missing", "present");
                continue;
            };
            matched += 1;
            equal(
                report,
                &format!("{label}.state"),
                Some(actual.state.as_slice()),
                expected.state.as_deref(),
            );
            report.scalar(
                &label,
                "value",
                Some(actual.autonomy_ratio),
                Some(&expected.autonomy_ratio),
            );
            equal(
                report,
                &format!("{label}.cancel"),
                actual.cancel != 0,
                expected.cancel,
            );
            if actual.cancel > 1 {
                report.limitation("yes/no subject cancel preserves truth but cannot certify noncanonical raw flag bits", &label);
            }
            if expected.cancel {
                report.limitation(
                    "cancelled subject relation omits its retained native start-hour word",
                    &label,
                );
            } else {
                equal(
                    report,
                    &format!("{label}.start_date"),
                    Some(actual.start_hour),
                    saved_hour(expected.start_date)?,
                );
            }
            let emitted_end = (actual.start_hour < actual.end_hour).then_some(actual.end_hour);
            equal(
                report,
                &format!("{label}.end_date"),
                emitted_end,
                saved_hour(expected.end_date)?,
            );
            if expected.end_date.is_none() {
                report.limitation("subject end-date omission verifies only end_hour <= start_hour, not the retained raw end-hour value", &label);
            }
        }
    }
    for ((owner, target), _) in recorded {
        let label = format!("{}.puppet.{}", text(owner), text(target));
        if save.countries[owner]
            .diplomacy
            .as_ref()
            .and_then(|d| d.subjects.as_ref())
            .is_some()
        {
            report.difference(label, "present", "missing");
        } else {
            report.limitation("missing serialized active-relations payload does not establish a complete subject census", label);
        }
    }
    report.compared("Subjects", matched);
    Ok(())
}

fn compare_capitulation(
    frame: &DecodedFrame,
    save: &saved::Pack,
    rosters: &content_reader_save::country_rosters::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut seen = BTreeSet::new();
    let mut matched = 0;
    for actual in complete::<tables::Capitulation>(frame)? {
        let tag = required_country_tag(actual.country, countries)?;
        if !seen.insert(tag) {
            return Err(invalid("duplicate resolved capitulation country"));
        }
        let label = format!("{}.diplomacy", text(tag));
        let Some(expected) = &country(save, tag)?.diplomacy else {
            report.limitation(
                "missing serialized diplomacy payload cannot verify capitulation state",
                label,
            );
            continue;
        };
        matched += 1;
        equal(
            report,
            &format!("{label}.capitulated"),
            actual.capitulated != 0,
            expected.capitulated.unwrap_or(false),
        );
        if actual.capitulated > 1 {
            report.limitation(
                "yes/no capitulation flag cannot certify noncanonical raw byte bits",
                &label,
            );
        }
        equal(
            report,
            &format!("{label}.capitulated_date"),
            (actual.capitulated != 0).then_some(actual.capitulated_hour),
            saved_hour(expected.capitulated_date)?,
        );
        if expected.capitulated_date.is_none() {
            report.limitation(
                "inactive capitulation omits its retained native capitulation-hour word",
                &label,
            );
        }
        let goals = format!("{label}.war_goal_recipients");
        if let Some(recipients) = report.recorded(
            &actual.war_goal_recipients,
            "Capitulation.war_goal_recipients",
            &goals,
        ) {
            match recipients {
                Some(recipients) => {
                    let recipients = recipients
                        .iter()
                        .map(|&raw| required_country_tag(raw, countries).map(<[u8]>::to_vec))
                        .collect::<io::Result<Vec<_>>>()?;
                    let saved = rosters
                        .owned_goals
                        .get(tag)
                        .map(Vec::as_slice)
                        .unwrap_or_default()
                        .iter()
                        .map(|handle| rosters.goals.get(handle).map(|goal| goal.recipient.clone()))
                        .collect::<Option<Vec<_>>>();
                    match saved {
                        Some(saved) => equal(report, &goals, recipients, saved),
                        None => report.difference(
                            goals,
                            "recorded",
                            "owned goal without a saved object",
                        ),
                    }
                }
                None => report.difference(goals, "refused read", "saved war goals"),
            }
        }
    }
    for (tag, country) in report.canonical_countries(&save.countries) {
        if country.diplomacy.is_some() && !seen.contains(tag.as_slice()) {
            report.difference(format!("{}.diplomacy", text(tag)), "missing", "present");
        }
    }
    report.compared("Capitulation", matched);
    Ok(())
}

pub fn compare_surrender_inputs(
    frame: &DecodedFrame,
    saved: &content_reader_save::construction::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    recount: Option<(&[u8], io::Result<[i32; 4]>)>,
    report: &mut Report,
) -> io::Result<()> {
    let mut found_recount = false;
    for row in complete::<tables::Capitulation>(frame)? {
        let tag = required_country_tag(row.country, countries)?;
        let name = "Capitulation.selected_collaboration";
        let subject = format!("{}.{name}", text(tag));
        let expected = saved
            .surrender_recipients
            .get(tag)
            .and_then(|recipient| {
                saved
                    .country_collaboration
                    .get(&(tag.to_vec(), recipient.clone()))
            })
            .map_or(0, |pair| pair.progress.raw);
        match report.recorded(&row.selected_collaboration, name, &subject) {
            Some(Some(actual)) => {
                equal(report, &subject, *actual, expected);
                report.compared(name, 1);
            }
            Some(None) => report.difference(subject, "refused read", expected),
            None => {}
        }
        let weights = [
            (
                "Capitulation.cached_held_core_weight",
                &row.cached_held_core_weight,
            ),
            (
                "Capitulation.cached_total_core_weight",
                &row.cached_total_core_weight,
            ),
            (
                "Capitulation.cached_held_territory_weight",
                &row.cached_held_territory_weight,
            ),
            (
                "Capitulation.cached_total_territory_weight",
                &row.cached_total_territory_weight,
            ),
        ];
        let witness = recount.as_ref().filter(|(country, _)| *country == tag);
        found_recount |= witness.is_some();
        if let Some((_, Ok(expected))) = witness {
            for ((field, value), &expected) in weights.into_iter().zip(expected) {
                let subject = format!("{}.{field}", text(tag));
                match report.recorded(value, field, &subject) {
                    Some(Some(actual)) => {
                        equal(report, &subject, *actual, expected);
                        report.compared(field, 1);
                    }
                    Some(None) => report.difference(subject, "refused read", expected),
                    None => {}
                }
            }
        } else {
            let reason = match witness {
                Some((_, Err(error))) => {
                    format!("The save cannot determine the recounted weights: {error}")
                }
                _ => {
                    "The save cannot determine weights cached before its province state".to_owned()
                }
            };
            for (field, _) in weights {
                report.limitation(&reason, format!("{}.{field}", text(tag)));
            }
        }
        for field in [
            "surrender_limit_modifier",
            "forced_surrender_limit_modifier",
            "max_surrender_limit_offset",
        ] {
            report.limitation(
                "The save omits the effective country modifier total",
                format!("{}.Capitulation.{field}", text(tag)),
            );
        }
    }
    if let Some((tag, _)) = recount.filter(|_| !found_recount) {
        report.difference(
            format!("{}.Capitulation", text(tag)),
            "country absent",
            "recount witnessed",
        );
    }
    Ok(())
}

fn compare_flags(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    country_scope_kind: u8,
    character_scope_kind: u8,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::<(_, _), Vec<_>>::new();
    let mut unresolved = BTreeSet::new();
    let mut raw_keys = BTreeSet::new();
    let mut country_counts = BTreeMap::<&[u8], usize>::new();
    for actual in complete::<tables::ScriptFlags>(frame)? {
        if actual.scope_kind == character_scope_kind {
            continue;
        }
        if actual.scope_kind != country_scope_kind {
            report.limitation("global and state flag save-root correspondence has not been proved; country flag coverage does not verify those scopes", format!("scope {}:{} token {}", actual.scope_kind, actual.scope_id, actual.token));
            continue;
        }
        let tag = required_country_tag(actual.scope_id, countries)?;
        country(save, tag)?;
        if !raw_keys.insert((tag, actual.token)) {
            return Err(invalid("duplicate resolved country and native flag token"));
        }
        *country_counts.entry(tag).or_default() += 1;
        let Some(name) = token(tokens, actual.token) else {
            unresolved.insert(tag);
            report.limitation(
                missing_token_reason(frame),
                format!("{} flag token {}", text(tag), actual.token),
            );
            continue;
        };
        if name.contains(&0) {
            unresolved.insert(tag);
            report.limitation(
                "flag-name formatter receives a C-string pointer, but its concrete stream behavior for interior NUL is unproved; literal identity and dependent flag fields remain unverified",
                format!("{} flag token {}", text(tag), actual.token),
            );
            continue;
        }
        recorded.entry((tag, name)).or_default().push(actual);
    }
    let mut matched = 0;
    for (tag, expected) in report.canonical_countries(&save.countries) {
        let Some(flags) = &expected.flags else {
            continue;
        };
        equal(
            report,
            &format!("{}.flags count", text(tag)),
            country_counts.get(tag.as_slice()).copied().unwrap_or(0),
            flags.len(),
        );
        let mut expected_names = BTreeMap::<&[u8], Vec<_>>::new();
        for expected in flags {
            expected_names
                .entry(&expected.name)
                .or_default()
                .push(expected);
        }
        for (name, expected) in expected_names {
            let label = format!("{}.flags.{}", text(tag), text(name));
            let Some(actual) = recorded.remove(&(tag.as_slice(), name)) else {
                if unresolved.contains(tag.as_slice()) {
                    report.limitation("saved flag cannot be joined while this country's recorded flag names are unavailable", &label);
                } else {
                    report.difference(&label, "missing", "present");
                }
                continue;
            };
            matched += compare_flag_values(
                report,
                &label,
                &actual,
                &expected,
                unresolved.contains(tag.as_slice()),
            )?;
        }
    }
    for ((tag, name), _) in recorded {
        let label = format!("{}.flags.{}", text(tag), text(name));
        if save.countries[tag].flags.is_some() {
            report.difference(label, "present", "missing");
        } else {
            report.limitation("missing serialized flag-manager payload does not yet establish an empty native scope", label);
        }
    }
    report.compared("ScriptFlags", matched);
    Ok(())
}

fn compare_flag_values(
    report: &mut Report,
    label: &str,
    actual: &[&replay_data::rows::ScriptFlagRow],
    expected: &[&saved::Flag],
    unresolved: bool,
) -> io::Result<usize> {
    if actual.len() > 1 || expected.len() > 1 {
        report.limitation(
            "distinct flag token ordinals can emit the same literal name; comparison verifies exact field multiplicities but cannot distinguish those native identities or their ordering",
            label,
        );
    }
    let mut actual_values = actual
        .iter()
        .map(|row| {
            (
                row.value,
                row.set_hour,
                (row.remaining_days > 0).then_some(row.remaining_days),
            )
        })
        .collect::<Vec<_>>();
    let mut expected_values = expected
        .iter()
        .map(|row| Ok((row.value, row.date.engine_hour()?, row.remaining_days)))
        .collect::<io::Result<Vec<_>>>()?;
    if expected.iter().any(|row| row.remaining_days.is_none()) {
        report.limitation("omitted flag duration verifies nonpositive days only; distinct retained values such as 0 and -1 cannot be distinguished", label);
    }
    actual_values.sort_unstable();
    expected_values.sort_unstable();
    if unresolved && actual_values.len() < expected_values.len() {
        for value in actual_values {
            if let Ok(index) = expected_values.binary_search(&value) {
                expected_values.remove(index);
            } else {
                report.difference(label, value, "no matching saved flag occurrence");
            }
        }
        report.limitation(
            "saved flag occurrences cannot all be joined while this scope has unresolved token names",
            label,
        );
    } else {
        equal(report, label, actual_values, expected_values);
    }
    Ok(actual.len().min(expected.len()))
}

fn compare_character_flags(
    frame: &DecodedFrame,
    manager: Option<&saved_characters::Manager>,
    tokens: &TokenNames<'_>,
    character_scope_kind: u8,
    report: &mut Report,
) -> io::Result<()> {
    let handle = |id: u32| (u64::from(id) << 32) | 73;
    let mut recorded = BTreeMap::<(u64, &[u8]), Vec<_>>::new();
    let mut unresolved = BTreeSet::new();
    let mut raw_keys = BTreeSet::new();
    let mut counts = BTreeMap::<u64, usize>::new();
    let mut rows = 0_usize;
    for actual in complete::<tables::ScriptFlags>(frame)? {
        if actual.scope_kind != character_scope_kind {
            continue;
        }
        rows += 1;
        let character = handle(actual.scope_id);
        if !raw_keys.insert((character, actual.token)) {
            return Err(invalid("duplicate character and native flag token"));
        }
        *counts.entry(character).or_default() += 1;
        let Some(name) = token(tokens, actual.token) else {
            unresolved.insert(character);
            report.limitation(
                missing_token_reason(frame),
                format!("character {character} flag token {}", actual.token),
            );
            continue;
        };
        if name.contains(&0) {
            unresolved.insert(character);
            report.limitation(
                "flag-name formatter receives a C-string pointer, but its concrete stream behavior for interior NUL is unproved; literal identity and dependent flag fields remain unverified",
                format!("character {character} flag token {}", actual.token),
            );
            continue;
        }
        recorded.entry((character, name)).or_default().push(actual);
    }
    let Some(manager) = manager else {
        if rows != 0 {
            report.limitation(
                "save lacks character_manager; recorded character flags cannot be joined",
                format!("{rows} character flag rows"),
            );
        }
        return Ok(());
    };
    let mut matched = 0;
    for (&character, saved) in &manager.characters {
        let flags = saved.flags.as_deref().unwrap_or_default();
        equal(
            report,
            &format!("character {character}.flags count"),
            counts.get(&character).copied().unwrap_or(0),
            flags.len(),
        );
        let mut expected_names = BTreeMap::<&[u8], Vec<_>>::new();
        for flag in flags {
            expected_names.entry(&flag.name).or_default().push(flag);
        }
        for (name, expected) in expected_names {
            let label = format!("character {character}.flags.{}", text(name));
            let Some(actual) = recorded.remove(&(character, name)) else {
                if unresolved.contains(&character) {
                    report.limitation("saved flag cannot be joined while this character's recorded flag names are unavailable", &label);
                } else {
                    report.difference(&label, "missing", "present");
                }
                continue;
            };
            matched += compare_flag_values(
                report,
                &label,
                &actual,
                &expected,
                unresolved.contains(&character),
            )?;
        }
    }
    for ((character, name), _) in recorded {
        report.difference(
            format!("character {character}.flags.{}", text(name)),
            "present",
            "missing",
        );
    }
    report.compared("ScriptFlags character scope", matched);
    Ok(())
}

fn multiset<'a>(values: impl IntoIterator<Item = &'a [u8]>) -> BTreeMap<&'a [u8], usize> {
    let mut counts = BTreeMap::new();
    for value in values {
        *counts.entry(value).or_default() += 1;
    }
    counts
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum VariableScope<'a> {
    Global,
    Country(&'a [u8]),
    State(u32),
    Character(u64),
}

impl VariableScope<'_> {
    fn label(self) -> String {
        match self {
            Self::Global => "global.variables".into(),
            Self::Country(tag) => format!("{}.variables", text(tag)),
            Self::State(id) => format!("state.{id}.variables"),
            Self::Character(character) => format!("character {character}.variables"),
        }
    }
}

fn compare_variables(
    frame: &DecodedFrame,
    save: &saved::Pack,
    characters: Option<&saved_characters::Manager>,
    countries: &BTreeMap<u32, &CountryRow>,
    scopes: ScopeKinds,
    report: &mut Report,
) -> io::Result<()> {
    let kinds = [
        scopes.global,
        scopes.country,
        scopes.state,
        scopes.character,
    ];
    if (1..kinds.len()).any(|at| kinds[..at].contains(&kinds[at])) {
        return Err(invalid("variable scope discriminants are not distinct"));
    }
    let no_variables = saved::Variables::default();
    let normalized = match &*frame.tables[TableId::ScriptVariableValues.index()] {
        TableView::NotRecorded { .. } => None,
        _ => {
            let names: BTreeMap<u32, &[u8]> = complete::<tables::ScriptVariableNames>(frame)?
                .iter()
                .map(|row| (row.id, row.name.as_slice()))
                .collect();
            let mut by_scope: BTreeMap<(u8, u32), Vec<(&[u8], i64)>> = BTreeMap::new();
            for row in complete::<tables::ScriptVariableValues>(frame)? {
                let Some(&name) = names.get(&row.var_id) else {
                    return Err(invalid(format!(
                        "script variable value references unknown variable name id {}",
                        row.var_id
                    )));
                };
                by_scope
                    .entry((row.scope_kind, row.scope_id))
                    .or_default()
                    .push((name, row.value_raw));
            }
            Some(by_scope)
        }
    };
    let mut character_rows = 0_usize;
    let mut recorded = BTreeMap::new();
    let mut seen_scopes = BTreeSet::new();
    for actual in complete::<tables::ScriptVariables>(frame)? {
        seen_scopes.insert((actual.scope_kind, actual.scope_id));
        if !actual.entries.is_empty()
            && normalized
                .as_ref()
                .is_some_and(|by_scope| !by_scope.is_empty())
        {
            return Err(invalid(
                "ScriptVariables carries both inline entries and normalized ScriptVariableValues",
            ));
        }
        let scope = if actual.scope_kind == scopes.global {
            if actual.scope_id != 0 {
                return Err(invalid("global variable scope has a nonzero id"));
            }
            VariableScope::Global
        } else if actual.scope_kind == scopes.country {
            let tag = required_country_tag(actual.scope_id, countries)?;
            country(save, tag)?;
            VariableScope::Country(tag)
        } else if actual.scope_kind == scopes.state {
            if save
                .state_variables
                .as_ref()
                .is_some_and(|states| !states.contains_key(&actual.scope_id))
            {
                return Err(invalid(format!(
                    "variable scope references unknown saved state {}",
                    actual.scope_id
                )));
            }
            VariableScope::State(actual.scope_id)
        } else if actual.scope_kind == scopes.character {
            character_rows += 1;
            VariableScope::Character((u64::from(actual.scope_id) << 32) | 73)
        } else {
            return Err(invalid(format!(
                "unknown variable scope kind {}",
                actual.scope_kind
            )));
        };
        if recorded.insert(scope, actual).is_some() {
            return Err(invalid("duplicate resolved variable scope"));
        }
    }
    if let Some(by_scope) = &normalized {
        for &(scope_kind, scope_id) in by_scope.keys() {
            if !seen_scopes.contains(&(scope_kind, scope_id)) {
                return Err(invalid(format!(
                    "script variable value references absent scope {scope_kind}:{scope_id}"
                )));
            }
        }
    }
    let mut expected_scopes =
        BTreeMap::from([(VariableScope::Global, save.global_variables.as_ref())]);
    for (tag, country) in report.canonical_countries(&save.countries) {
        expected_scopes.insert(VariableScope::Country(tag), country.variables.as_ref());
    }
    if let Some(states) = &save.state_variables {
        for (&id, variables) in states {
            expected_scopes.insert(VariableScope::State(id), variables.as_ref());
        }
    }
    match characters {
        Some(manager) => {
            for (&character, saved) in &manager.characters {
                expected_scopes.insert(
                    VariableScope::Character(character),
                    Some(saved.variables.as_ref().unwrap_or(&no_variables)),
                );
            }
        }
        None => {
            recorded.retain(|scope, _| !matches!(scope, VariableScope::Character(_)));
            if character_rows != 0 {
                report.limitation(
                    "save lacks character_manager; recorded character variables cannot be joined",
                    format!("{character_rows} character variable scopes"),
                );
            }
        }
    }
    let mut matched = 0;
    for (scope, expected) in expected_scopes {
        let actual = recorded.remove(&scope);
        let label = scope.label();
        let Some(expected) = expected else {
            if actual.is_some() {
                report.limitation(
                    "serialized variables payload is absent at its proved scope; generic pointer-writer omission behavior is not proved, so absence does not certify an empty native container",
                    label,
                );
            }
            continue;
        };
        let Some(actual) = actual else {
            report.difference(&label, "missing", "present");
            continue;
        };
        matched += 1;
        if let Some(seed) = report.recorded(&actual.seed, "ScriptVariables.seed", &label) {
            match (*seed, expected.seed) {
                (Some(actual), Some(expected)) => {
                    super::eq(report, &format!("{label} random seed"), actual, expected);
                }
                (None, _) => report.limitation(
                    "the scoped-variable RNG seed is unavailable from native capture",
                    &label,
                ),
                (_, None) => report.limitation(
                    "the variable save writer omits random metadata for an untouched seed state; this save has no emitted seed word to compare",
                    &label,
                ),
            }
        }
        let mut values = BTreeMap::<&[u8], Vec<i64>>::new();
        let mut unresolved_literal = false;
        let inline_entries = actual
            .entries
            .iter()
            .map(|entry| (entry.name.as_slice(), entry.value_raw));
        let split_entries = normalized
            .as_ref()
            .filter(|_| actual.entries.is_empty())
            .and_then(|by_scope| by_scope.get(&(actual.scope_kind, actual.scope_id)))
            .map(Vec::as_slice)
            .unwrap_or_default()
            .iter()
            .copied();
        for (index, (name, value_raw)) in inline_entries.chain(split_entries).enumerate() {
            if name.contains(&0) {
                unresolved_literal = true;
                report.limitation(
                    "variable-name formatter receives a C-string pointer, but its concrete stream behavior for interior NUL is unproved; this full native key and value remain unverified",
                    format!("{label} entry {index}"),
                );
                continue;
            }
            if name == b"random" {
                report.limitation(
                    "a native variable key emits the reserved random metadata name; its identity and value cannot be distinguished from metadata in the save",
                    format!("{label} entry {index}"),
                );
                continue;
            }
            values.entry(name).or_default().push(value_raw);
        }
        let mut expected_values = BTreeMap::<&[u8], Vec<&content_reader_save::Decimal>>::new();
        for entry in &expected.entries {
            expected_values
                .entry(&entry.name)
                .or_default()
                .push(&entry.value);
        }
        for (name, mut expected) in expected_values {
            let field = format!("{label}.{}", text(name));
            let Some(mut actual) = values.remove(name) else {
                if unresolved_literal {
                    report.limitation("saved variable occurrences cannot all be joined while this scope has unproved literal formatting", field);
                } else {
                    report.difference(field, "missing", "present");
                }
                continue;
            };
            actual.sort_unstable();
            expected.sort_unstable_by_key(|value| value.raw);
            if unresolved_literal && actual.len() < expected.len() {
                for actual in actual {
                    if let Ok(index) = expected.binary_search_by_key(&actual, |value| value.raw) {
                        report.scalar(&field, "value", Some(actual), Some(expected.remove(index)));
                    } else {
                        report.difference(&field, actual, "no matching saved variable occurrence");
                    }
                }
                report.limitation("saved variable occurrences cannot all be joined while this scope has unproved literal formatting", field);
                continue;
            }
            equal(
                report,
                &format!("{field} occurrences"),
                actual.len(),
                expected.len(),
            );
            for (actual, expected) in actual.into_iter().zip(expected) {
                report.scalar(&field, "value", Some(actual), Some(expected));
            }
        }
        for (name, values) in values {
            report.difference(format!("{label}.{}", text(name)), values, "missing");
        }
        if expected.reserved_entries != 0 {
            report.limitation(
                "scalar random entries use the variable store's reserved metadata name; their native literal keys cannot be distinguished in the save",
                format!("{label}: {} reserved entries", expected.reserved_entries),
            );
        }
    }
    for (scope, _) in recorded {
        match scope {
            VariableScope::Character(_) => {
                report.difference(scope.label(), "present", "no saved character")
            }
            _ => report.limitation(
                "serialized states root is absent; state variable save mapping is proved but this input cannot verify the native state scope",
                scope.label(),
            ),
        }
    }
    report.compared("ScriptVariables", matched);
    report.limitation(
        "variable serializer sorts a copy of literal keys; native hash-table traversal order is not verified",
        "ScriptVariables",
    );
    Ok(())
}

fn compare_operation_tokens(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::new();
    let mut owners_with_targets = BTreeSet::new();
    for actual in complete::<tables::OperationTokens>(frame)? {
        let owner = required_country_tag(actual.owner, countries)?;
        country(save, owner)?;
        owners_with_targets.insert(owner);
        let target: &[u8] = if actual.target == 0 {
            b""
        } else {
            let target = required_country_tag(actual.target, countries)?;
            country(save, target)?;
            target
        };
        let mut names = Vec::new();
        let mut missing_ids = BTreeMap::<u32, usize>::new();
        let mut name_ids = BTreeMap::<&[u8], BTreeSet<u32>>::new();
        for &id in &actual.tokens {
            if let Some(name) = token(tokens, id) {
                if name.contains(&0) {
                    report.limitation(
                        "operation-token formatter receives a C-string pointer, but its concrete stream behavior for interior NUL is unproved; this literal occurrence remains unverified",
                        format!("{}.operation_assets.{} token {id}", text(owner), text(target)),
                    );
                    continue;
                }
                names.push(name);
                name_ids.entry(name).or_default().insert(id);
            } else {
                *missing_ids.entry(id).or_default() += 1;
            }
        }
        let missing = actual.tokens.len() - names.len();
        if !missing_ids.is_empty() {
            report.limitation(
                missing_token_reason(frame),
                format!(
                    "{}.operation_assets.{}: raw id counts {missing_ids:?}",
                    text(owner),
                    text(target)
                ),
            );
        }
        for (name, ids) in name_ids {
            if ids.len() > 1 {
                report.limitation(
                    "distinct operation-token ordinals emit the same literal name; save comparison verifies name multiplicity but cannot distinguish those native identities",
                    format!("{}.operation_assets.{} name {} ids {ids:?}", text(owner), text(target), text(name)),
                );
            }
        }
        if recorded
            .insert((owner, target), (actual.tokens.len(), names, missing))
            .is_some()
        {
            return Err(invalid("duplicate resolved operation-token target"));
        }
    }
    let mut matched = 0;
    for (owner, country) in report.canonical_countries(&save.countries) {
        if let Some(manager) = &country.operation_tokens {
            equal(
                report,
                &format!("{}.operation_assets presence", text(owner)),
                owners_with_targets.contains(owner.as_slice()),
                manager.operation_assets.is_some(),
            );
        }
        let Some(expected) = country
            .operation_tokens
            .as_ref()
            .and_then(|manager| manager.operation_assets.as_ref())
        else {
            continue;
        };
        for expected in expected {
            let label = format!(
                "{}.operation_assets.{}",
                text(owner),
                text(&expected.target)
            );
            if !expected.target.is_empty() && !save.countries.contains_key(&expected.target) {
                return Err(invalid("unknown saved operation-token target country"));
            }
            let Some(actual) = recorded.remove(&(owner.as_slice(), expected.target.as_slice()))
            else {
                report.difference(&label, "missing", "present");
                continue;
            };
            let (count, names, missing) = actual;
            let expected_names = multiset(expected.names.iter().map(Vec::as_slice));
            if missing == 0 {
                matched += 1;
                equal(report, &label, multiset(names), expected_names);
            } else {
                equal(
                    report,
                    &format!("{label} count"),
                    count,
                    expected.names.len(),
                );
                for (name, count) in multiset(names) {
                    let saved_count = expected_names.get(name).copied().unwrap_or(0);
                    if count > saved_count {
                        report.difference(
                            format!("{label}.{} minimum known occurrences", text(name)),
                            count,
                            saved_count,
                        );
                    }
                }
            }
        }
    }
    for ((owner, target), (count, _, _)) in recorded {
        let label = format!("{}.operation_assets.{}", text(owner), text(target));
        if count == 0 {
            report.limitation("empty native operation-token target vectors are omitted by saves, so native map-entry presence cannot be verified", label);
        } else if save.countries[owner].operation_tokens.is_some() {
            report.difference(label, "present", "missing");
        } else {
            report.limitation("missing serialized token-manager payload cannot yet prove a null native manager pointer", label);
        }
    }
    report.compared("OperationTokens", matched);
    report.limitation("operation-token serializer sorts a copy by authored name; only exact names and multiplicities can be verified, not native vector order", "OperationTokens");
    Ok(())
}

fn compare_operations(
    frame: &DecodedFrame,
    save: &saved::Pack,
    countries: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    const START_SENTINEL: i32 = 0x29c77f8;
    let mut recorded = BTreeMap::new();
    for actual in complete::<tables::Operations>(frame)? {
        let owner = required_country_tag(actual.owner, countries)?;
        country(save, owner)?;
        if recorded.insert(actual.id, (owner, actual)).is_some() {
            return Err(invalid("duplicate recorded operation id"));
        }
    }
    let mut matched = 0;
    for (owner, country) in report.canonical_countries(&save.countries) {
        let Some(operations) = &country.operations else {
            continue;
        };
        let label = format!("{}.operations", text(owner));
        if let Some(finished) = &operations.finished {
            report.limitation(
                "completed operation history has no recorded table; saved authored entries retained and counted",
                format!("{label}.finished: {} definition entries", finished.len()),
            );
        }
        let Some(running) = &operations.running else {
            let ids: Vec<u64> = recorded
                .iter()
                .filter(|(_, (tag, _))| *tag == owner.as_slice())
                .map(|(id, _)| *id)
                .collect();
            if !ids.is_empty() {
                report.difference(format!("{label}.running count"), ids.len(), 0);
                for id in ids {
                    recorded.remove(&id);
                }
            }
            continue;
        };
        for expected in running {
            let field = format!("{label}.running.{}", text(&expected.definition));
            let Some((tag, actual)) = recorded.remove(&expected.id) else {
                report.difference(format!("{field}.id"), "absent", expected.id);
                continue;
            };
            matched += 1;
            equal(report, &format!("{field}.owner"), tag, owner.as_slice());
            equal(
                report,
                &format!("{field}.target"),
                country_tag(actual.target, countries)?,
                Some(expected.target.as_slice()),
            );
            equal(
                report,
                &format!("{field}.target_province"),
                actual.target_province,
                expected.target_province,
            );
            match token(tokens, actual.definition_token) {
                Some(name) => {
                    if name.contains(&0) {
                        report.limitation(
                            "operation definition formatter receives a C-string pointer, but its concrete stream behavior for interior NUL is unproved; this literal occurrence remains unverified",
                            format!("{field}.definition token {}", actual.definition_token),
                        );
                    } else {
                        equal(
                            report,
                            &format!("{field}.definition"),
                            name,
                            expected.definition.as_slice(),
                        );
                    }
                }
                None => {
                    report.limitation(
                        missing_token_reason(frame),
                        format!("{field}.definition token {}", actual.definition_token),
                    );
                }
            }
            match expected.date {
                Some(date) => equal(
                    report,
                    &format!("{field}.start_hour"),
                    actual.start_hour,
                    date.engine_hour()?,
                ),
                None => equal(
                    report,
                    &format!("{field}.start_hour"),
                    actual.start_hour,
                    START_SENTINEL,
                ),
            }
            equal(
                report,
                &format!("{field}.duration"),
                actual.duration_days,
                expected.duration.unwrap_or(0),
            );
            equal(
                report,
                &format!("{field}.phase_count"),
                actual.phase_count,
                u32::try_from(expected.phases.as_ref().map(Vec::len).unwrap_or(0))
                    .map_err(|_| invalid("saved operation phase count exceeds u32"))?,
            );
            equal(
                report,
                &format!("{field}.assigned_slots"),
                actual.assigned_slots,
                u32::try_from(expected.operative_slots.as_ref().map(Vec::len).unwrap_or(0))
                    .map_err(|_| invalid("saved operation slot count exceeds u32"))?,
            );
            equal(
                report,
                &format!("{field}.completed"),
                actual.terminal != 0,
                expected.terminal,
            );
            for (name, value, expected) in [
                ("outcome_extra", &actual.bonus, expected.bonus),
                ("risk_extra", &actual.detected, expected.detected),
            ] {
                if let Some(value) = report.recorded(value, &format!("Operations.{name}"), &field) {
                    equal(report, &format!("{field}.{name}"), *value != 0, expected);
                }
            }
            if expected.terminal {
                if let Some(actual) = report.recorded(
                    &actual.effect_description,
                    "Operations.effect_description",
                    &field,
                ) {
                    match &expected.effect_description {
                        Some(description) => equal(
                            report,
                            &format!("{field}.looted"),
                            saved_effect_description(actual),
                            description.clone(),
                        ),
                        None => report.difference(
                            format!("{field}.looted"),
                            saved_effect_description(actual),
                            "ordinary terminal save omitted its description",
                        ),
                    }
                }
            } else if expected.effect_description.is_some() {
                return Err(invalid(format!(
                    "{field}.looted is present on a nonterminal saved operation"
                )));
            }
            equal(
                report,
                &format!("{field}.civilian_factories"),
                actual.preparation_current,
                expected
                    .civilian_factories
                    .as_ref()
                    .map_or(0, |value| value.raw),
            );
            equal(
                report,
                &format!("{field}.total"),
                actual.preparation_required,
                expected.total.as_ref().map_or(0, |value| value.raw),
            );
            compare_operation_phases(report, &field, actual, expected, tokens);
            compare_operation_resources(report, &field, actual, expected, tokens);
            compare_operation_equipment(report, &field, actual, expected);
        }
    }
    for (id, (tag, _)) in recorded {
        report.difference(
            format!("{}.operations.running id {id}", text(tag)),
            "present",
            "absent from the save",
        );
    }
    report.compared("Operations", matched);
    report.limitation(
        "operation-manager priority is saved by the manager writer but has no recorded table; only running instances are compared",
        "Operations.priority",
    );
    report.limitation(
        "operation flag_40 and auto_repeat words have no proved save literal in the observed live shapes (all six running instances omit them); they are retained natively but not verified here",
        "Operations.flag_40, Operations.auto_repeat",
    );
    report.limitation(
        "the operation writer saves no equipment pool archetype totals, no pool entry's archetype, no equipment requirement's preparation days and no requirement's uses-preparation-time byte",
        "Operations.equipment_totals, equipment.archetype, requirements.days (equipment requirements), requirements.uses_time: runtime-only; no text-save equality claim",
    );
    report.limitation(
        "operation definition names resolve through the recorded lexical dictionary; the exact authored-name mapping remains unproved and a missing entry leaves the definition unverified",
        "Operations.definition_token",
    );
    report.limitation(
        "the operation writer omits descriptions for nonterminal instances; description writing removes CR and text writing stops at NUL, so the save cannot independently certify those raw bytes or a nonterminal stored description",
        "Operations.effect_description compares only its terminal ordinary-save projection; exact raw bytes still require coordinated memory/capture assertion",
    );
    Ok(())
}

const FACTORY_SCALE: i64 = 100_000;

fn compare_operation_phases(
    report: &mut Report,
    field: &str,
    actual: &replay_data::rows::OperationRow,
    expected: &saved::OperationInstance,
    tokens: &TokenNames<'_>,
) {
    let names: Option<Vec<&[u8]>> = actual
        .phases
        .iter()
        .map(|&id| token(tokens, id).filter(|name| !name.contains(&0)))
        .collect();
    let Some(names) = names else {
        report.limitation(
            "operation phase definition token has no exact LexicalTokens entry",
            format!("{field}.phases"),
        );
        return;
    };
    let saved: Vec<&[u8]> = expected
        .phases
        .iter()
        .flatten()
        .map(Vec::as_slice)
        .collect();
    equal(report, &format!("{field}.phases"), names, saved);
}

fn compare_operation_resources(
    report: &mut Report,
    field: &str,
    actual: &replay_data::rows::OperationRow,
    expected: &saved::OperationInstance,
    tokens: &TokenNames<'_>,
) {
    let resources = expected.resources.as_deref().unwrap_or_default();
    equal(
        report,
        &format!("{field}.resources.count"),
        actual.requirements.len(),
        resources.len(),
    );
    for (index, (requirement, resource)) in actual.requirements.iter().zip(resources).enumerate() {
        let entry = format!("{field}.resources[{index}]");
        match (requirement.equipment != 0, resource) {
            (true, saved::OperationResource::Equipment { archetype, amount }) => {
                match token(tokens, requirement.archetype).filter(|name| !name.contains(&0)) {
                    Some(name) => equal(
                        report,
                        &format!("{entry}.archetype"),
                        name,
                        archetype.as_slice(),
                    ),
                    None => report.limitation(
                        "operation requirement archetype token has no exact LexicalTokens entry",
                        format!("{entry}.archetype token {}", requirement.archetype),
                    ),
                }
                equal(
                    report,
                    &format!("{entry}.amount"),
                    requirement.amount,
                    amount.raw,
                );
            }
            (false, saved::OperationResource::Factories { amount, days }) => {
                equal(
                    report,
                    &format!("{entry}.amount"),
                    (requirement.amount / FACTORY_SCALE) as i32,
                    *amount,
                );
                equal(report, &format!("{entry}.days"), requirement.days, *days);
            }
            (equipment, resource) => report.difference(
                format!("{entry}.kind"),
                if equipment {
                    "equipment"
                } else {
                    "civilian_factories"
                },
                format!("{resource:?}"),
            ),
        }
    }
}

fn compare_operation_equipment(
    report: &mut Report,
    field: &str,
    actual: &replay_data::rows::OperationRow,
    expected: &saved::OperationInstance,
) {
    let label = format!("{field}.equipment");
    let Some(pool) = &expected.equipment else {
        report.difference(&label, actual.equipment.len(), "missing serialized pool");
        return;
    };
    equal(
        report,
        &format!("{label}.allow_zero_entries"),
        actual.equipment_allow_zero != 0,
        pool.allow_zero,
    );
    let visible: Vec<_> = actual
        .equipment
        .iter()
        .filter(|entry| pool.allow_zero || entry.amount != 0)
        .collect();
    equal(
        report,
        &format!("{label}.count"),
        visible.len(),
        pool.entries.len(),
    );
    for (index, (entry, saved)) in visible.iter().zip(&pool.entries).enumerate() {
        equal(
            report,
            &format!("{label}[{index}].variant"),
            entry.variant,
            saved.variant,
        );
        equal(
            report,
            &format!("{label}[{index}].amount"),
            entry.amount,
            saved.amount.raw,
        );
    }
}

fn saved_effect_description(raw: &[u8]) -> Vec<u8> {
    let mut saved = Vec::new();
    for &byte in raw {
        match byte {
            0 => break,
            b'\r' => {}
            b'\n' => saved.extend_from_slice(b"\\n"),
            byte => saved.push(byte),
        }
    }
    saved
}

fn compare_operation_assignments(
    frame: &DecodedFrame,
    save: &saved::Pack,
    report: &mut Report,
) -> io::Result<()> {
    let mut recorded = BTreeMap::new();
    for actual in complete::<tables::OperationAssignments>(frame)? {
        if recorded
            .insert((actual.operation, actual.ordinal), actual)
            .is_some()
        {
            return Err(invalid("duplicate recorded operation assignment identity"));
        }
    }
    let mut matched = 0;
    let mut mission_slots = 0usize;
    let mut empty_mission_slots = 0usize;
    let mut mission_items = 0usize;
    for (owner, country) in report.canonical_countries(&save.countries) {
        let Some(operations) = &country.operations else {
            continue;
        };
        let Some(running) = &operations.running else {
            continue;
        };
        for expected in running {
            let slots = expected.operative_slots.as_deref().unwrap_or_default();
            for (ordinal, slot) in slots.iter().enumerate() {
                if let Some(items) = &slot.mission {
                    mission_slots += 1;
                    if items.is_empty() {
                        empty_mission_slots += 1;
                    } else {
                        mission_items += items.len();
                    }
                }
                let ordinal = u32::try_from(ordinal)
                    .map_err(|_| invalid("saved operation slot ordinal exceeds u32"))?;
                let label = format!(
                    "{}.operations.running.{}.operative_slots[{ordinal}]",
                    text(owner),
                    text(&expected.definition)
                );
                let Some(actual) = recorded.remove(&(expected.id, ordinal)) else {
                    report.difference(label, "absent", slot.operative.unwrap_or(0));
                    continue;
                };
                matched += 1;
                match slot.operative {
                    Some(handle) => equal(
                        report,
                        &format!("{label}.operative"),
                        actual.operative,
                        handle,
                    ),
                    None => equal(report, &format!("{label}.operative"), actual.operative, 0),
                }
            }
        }
    }
    let mut saved_ids = BTreeSet::new();
    for (_, country) in report.canonical_countries(&save.countries) {
        if let Some(operations) = &country.operations
            && let Some(running) = &operations.running
        {
            for instance in running {
                saved_ids.insert(instance.id);
            }
        }
    }
    for ((operation, ordinal), row) in recorded {
        if !saved_ids.contains(&operation) {
            report.difference(
                format!("operation {operation}.operative_slots[{ordinal}]"),
                row.operative,
                "absent operation",
            );
        } else {
            report.difference(
                format!("operation {operation}.operative_slots[{ordinal}]"),
                "present",
                "absent from the saved slot list",
            );
        }
    }
    report.compared("OperationAssignments", matched);
    report.limitation(
        "operation selection-vs-mission semantics are unproved: comparison verifies only slot presence, positional ordinal and operative handle; recorded selection words and saved literal mission payloads are retained but not equated",
        format!(
            "OperationAssignments.selection: {mission_slots} saved mission blocks ({empty_mission_slots} empty, {mission_items} retained items)"
        ),
    );
    report.limitation(
        "a present operative_slots={} entry without operative certifies a null handle; an omitted operative_slots payload is distinct from a present null slot and cannot certify its position",
        "OperationAssignments null-slot versus missing-payload distinction",
    );
    Ok(())
}

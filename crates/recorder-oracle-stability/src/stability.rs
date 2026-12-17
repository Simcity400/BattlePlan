
use super::{Report, complete, invalid, required_country_tag};
use content_reader_save::Save;
use replay_data::{rows::CountryRow, rows::TableId, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

pub fn compare(
    frame: &DecodedFrame,
    save: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut complete_comparison = report.attempt_table(TableId::CountryStabilityInputs, |report| {
        inputs(frame, save, links, report)
    });
    complete_comparison &= report.attempt_table(TableId::CountryStabilityLines, |report| {
        lines(frame, report)
    });
    if complete_comparison {
        Ok(())
    } else {
        Err(invalid(
            "stability input or line comparison incomplete; see per-table errors",
        ))
    }
}

fn inputs(
    frame: &DecodedFrame,
    save: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::CountryStabilityInputs>(frame)?;
    let reads = complete::<tables::SliceReads>(frame)?;
    let full = report.full_refresh();
    let mut unrecorded = BTreeSet::new();
    for read in reads.iter().filter(|read| {
        read.table == TableId::CountryStabilityInputs.index() as u32
            && read.sample_hour == frame.hour
    }) {
        unrecorded.insert(required_country_tag(read.owner, links)?);
    }
    if full {
        unrecorded.extend(
            links
                .values()
                .filter(|country| country.canonical_slot != 0)
                .map(|country| country.tag.as_slice()),
        );
    }
    let mut compared = 0;
    let mut stale = 0;
    let mut ratio_withheld = 0;
    let mut host_withheld = 0;
    for row in rows {
        if !full
            && replay_data::sliced::read_hour(reads, TableId::CountryStabilityInputs, row.country)
                != Some(frame.hour)
        {
            stale += 1;
            continue;
        }
        let tag = required_country_tag(row.country, links)?;
        unrecorded.remove(tag);
        let label = String::from_utf8_lossy(tag).into_owned();
        let Some(saved) = save.countries.get(tag) else {
            report.difference(
                format!("country {label} stability inputs"),
                "present",
                "absent",
            );
            continue;
        };
        compared += 1;
        report.scalar(
            &label,
            "stability inputs stability",
            Some(row.stability_raw),
            saved.stability.as_ref(),
        );
        report.scalar(
            &label,
            "stability inputs war_support",
            Some(row.war_support_raw),
            saved.war_support.as_ref(),
        );
        match report
            .recorded(
                &row.recruitment_ratio,
                "CountryStabilityInputs.recruitment_ratio",
                &label,
            )
            .copied()
        {
            Some(Some(ratio)) => {
                let expected = saved.recruitment_ratio.unwrap_or(0);
                report.scalar_checks += 1;
                if ratio != expected {
                    report.difference(
                        format!("{label}.manpower.ratio"),
                        Some(ratio),
                        Some(expected),
                    );
                }
            }
            Some(None) => ratio_withheld += 1,
            None => {}
        }
        let host = report
            .recorded(&row.exile_host, "CountryStabilityInputs.exile_host", &label)
            .copied();
        if let Some(Some(host)) = host {
            let diplomacy = save
                .intel
                .countries
                .get(tag)
                .and_then(|country| country.diplomacy.as_ref());
            let actual_host = (host > 0)
                .then(|| required_country_tag(host as u32, links))
                .transpose()?;
            let expected_host = diplomacy.and_then(|diplomacy| diplomacy.exile_host.as_deref());
            report.scalar_checks += 1;
            if actual_host != expected_host {
                report.difference(format!("{label}.exile_host"), actual_host, expected_host);
            }
            if host > 0 {
                if let Some(&legitimacy) = report.recorded(
                    &row.exile_legitimacy,
                    "CountryStabilityInputs.exile_legitimacy",
                    &label,
                ) {
                    let expected = diplomacy
                        .and_then(|diplomacy| diplomacy.legitimacy.as_ref())
                        .map(|value| value.raw);
                    report.scalar_checks += 1;
                    if legitimacy != expected {
                        report.difference(format!("{label}.legitimacy"), legitimacy, expected);
                    }
                }
                if let Some(&leaders) = report.recorded(
                    &row.exile_leaders,
                    "CountryStabilityInputs.exile_leaders",
                    &label,
                ) {
                    let expected = diplomacy.and_then(|diplomacy| diplomacy.exile_army_leaders);
                    report.scalar_checks += 1;
                    if leaders != expected {
                        report.difference(format!("{label}.exile_army_leaders"), leaders, expected);
                    }
                }
                for (name, recorded, expected) in [
                    ("exile_manpower", &row.exile_manpower, saved.exile_manpower),
                    (
                        "exile_manpower_cap",
                        &row.exile_manpower_cap,
                        saved.exile_manpower_cap,
                    ),
                ] {
                    if let Some(&actual) = report.recorded(recorded, name, &label) {
                        report.scalar_checks += 1;
                        if actual.is_none() || actual.filter(|value| *value > 0) != expected {
                            report.difference(format!("{label}.{name}"), actual, expected);
                        }
                    }
                }
            }
        } else if host == Some(None) {
            host_withheld += 1;
        }
        let terms = &saved.stability_terms;
        let fixed = |value: &Option<content_reader_save::Decimal>| value.as_ref().map(|value| value.raw);
        let q15 = replay_data::fixed_point::q15_to_saved_fixed5;
        for (field, captured, saved) in [
            (
                "propaganda_stability_penalty",
                q15(row.propaganda_stability_q15),
                fixed(&terms.propaganda_stability_penalty),
            ),
            (
                "coastal_protection_ratio",
                row.coastal_protection_stability_raw,
                fixed(&terms.coastal_protection_ratio),
            ),
            (
                "being_bombed_support_penalty",
                q15(row.bombing_war_support_q15),
                fixed(&terms.being_bombed_support_penalty),
            ),
            (
                "heroes_dying_war_support_penalty",
                q15(row.heroes_war_support_q15),
                fixed(&terms.heroes_dying_war_support_penalty),
            ),
            (
                "convoy_raiding_war_support_penalty",
                q15(row.convoys_war_support_q15),
                fixed(&terms.convoy_raiding_war_support_penalty),
            ),
            (
                "propaganda_war_support_penalty",
                q15(row.propaganda_war_support_q15),
                fixed(&terms.propaganda_war_support_penalty),
            ),
        ] {
            let expected = saved.unwrap_or(0);
            report.scalar_checks += 1;
            if captured != expected {
                report.difference(format!("{label}.{field}"), captured, expected);
            }
        }
    }
    for tag in unrecorded {
        report.difference(
            format!("country {} stability inputs", String::from_utf8_lossy(tag)),
            "absent",
            "the row of a country read at this hour",
        );
    }
    if stale != 0 {
        report.limitation(
            &format!(
                "stability inputs {}",
                replay_data::cadence::STAGGER_LIMITATION
            ),
            format!(
                "CountryStabilityInputs: {stale} countries read before hour {}",
                frame.hour
            ),
        );
    }
    for (field, missing) in [
        ("CountryStabilityInputs.recruitment_ratio", ratio_withheld),
        ("CountryStabilityInputs.exile_host", host_withheld),
    ] {
        if missing != 0 {
            report.incomplete(field, format!("input was not recorded for {missing} countries"));
        }
    }
    report.compared("CountryStabilityInputs", compared);
    report.limitation(
        "no save writer serializes the war predicates (the current war test, offensive and defensive war), the interception ring sum, world tension used by war support, the loaded defines, the tracked modifier getter values, the tree's child count or the active language; the ruling party's popularity is saved per party but not joined here. These fields decode but are not certified against a save",
        format!("CountryStabilityInputs: {} rows", rows.len()),
    );
    Ok(())
}

fn lines(frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    let rows = complete::<tables::CountryStabilityLines>(frame)?;
    report.compared("CountryStabilityLines", 0);
    report.limitation(
        "the country modifier tree and the source pairing are runtime state no writer serializes; lines, identities and unpaired display text decode but have no save comparison",
        format!("CountryStabilityLines: {} rows", rows.len()),
    );
    Ok(())
}

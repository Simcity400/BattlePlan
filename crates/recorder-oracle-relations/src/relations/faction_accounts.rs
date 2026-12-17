use super::*;
pub fn compare(
    frame: &DecodedFrame,
    save: &Save,
    countries: &CountryContext<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let all = complete::<tables::FactionAccounts>(frame)?;
    let rows = all.iter().filter(|row| row.kind == 0).collect::<Vec<_>>();
    let expected = save
        .faction_accounts
        .as_ref()
        .ok_or_else(|| invalid("save lacks faction_system.countries"))?;
    report.scalar_checks += 1;
    if rows.len() != expected.count as usize {
        report.difference("faction_system.countries size", rows.len(), expected.count);
    }
    let members = complete::<tables::FactionMembers>(frame)?;
    let tokens: TokenNames<'_> = complete::<tables::LexicalTokens>(frame)?
        .iter()
        .map(|row| (row.token, row.literal.as_slice()))
        .collect();
    let spell = |token: u32| -> io::Result<Vec<u8>> {
        tokens
            .get(&token)
            .map(|value| content_reader_parser::parser::c_string(value).to_vec())
            .ok_or_else(|| invalid("faction account definition lacks token spelling"))
    };
    let mut saved = expected.entries.clone();
    let zero = content_reader_save::Decimal::parse(b"0")?;
    for (index, row) in rows.iter().enumerate() {
        if row.account as usize != index {
            return Err(invalid("noncontiguous faction account indices"));
        }
        let active = if (row.country as i32) > 0 {
            let country = countries
                .links
                .get(&row.country)
                .ok_or_else(|| invalid("faction account country has no recorded link"))?;
            members.iter().any(|member| {
                countries
                    .links
                    .get(&member.country)
                    .is_some_and(|value| value.canonical_slot == country.canonical_slot)
            })
        } else {
            false
        };
        let admitted = active || !row.completed_goals.is_empty();
        let expected = saved.remove(&row.account);
        let label = format!("faction_system.countries[{}]", row.account);
        if !admitted {
            if expected.is_some() {
                report.difference(label, "omitted", "present");
            }
            continue;
        }
        let Some(expected) = expected else {
            report.difference(label, "present", "omitted");
            continue;
        };
        report.scalar_checks += 1;
        let influence = replay_data::rows::FactionAccountRow::statistics(all, row.account, 1)
            .collect::<Vec<_>>();
        if influence.len() != expected.influence_count as usize {
            report.difference(
                format!("{label}.influence size"),
                influence.len(),
                expected.influence_count,
            );
        }
        for (index, value) in influence.iter().enumerate() {
            report.scalar(
                &label,
                &format!("influence[{index}]"),
                Some(*value),
                Some(expected.influence.get(&(index as u32)).unwrap_or(&zero)),
            );
        }
        report.scalar(
            &label,
            "initiative",
            Some(row.initiative()),
            Some(&expected.initiative),
        );
        report.scalar(
            &label,
            "contribution",
            Some(row.contribution_raw),
            Some(&expected.contribution),
        );
        report.scalar(
            &label,
            "war_score_breakdown",
            Some(row.previous_war_score_raw),
            Some(&expected.previous_score),
        );
        if expected.gain.len() != 2 {
            return Err(invalid(
                "faction account contribution_gain must contain both native operands",
            ));
        }
        for (index, value) in [row.contribution_gain_a_raw, row.contribution_gain_b_raw]
            .into_iter()
            .enumerate()
        {
            report.scalar(
                &label,
                &format!("contribution_gain[{index}]"),
                Some(value),
                Some(&expected.gain[index]),
            );
        }
        let mut upgrades = row
            .upgrade_groups
            .iter()
            .copied()
            .zip(row.upgrade_tokens.iter().copied())
            .collect::<Vec<_>>();
        upgrades.sort_unstable_by_key(|value| value.0);
        let upgrades = upgrades
            .into_iter()
            .map(|(_, token)| spell(token))
            .collect::<io::Result<Vec<_>>>()?;
        if upgrades != expected.upgrades {
            report.difference(
                format!("{label}.member_upgrades"),
                upgrades,
                expected.upgrades,
            );
        }
        let completed = row
            .completed_goals
            .iter()
            .filter(|value| **value != u64::MAX)
            .map(|value| spell(*value as u32))
            .collect::<io::Result<Vec<_>>>()?;
        if completed != expected.completed {
            report.difference(
                format!("{label}.completed_faction_goals"),
                completed,
                expected.completed,
            );
        }
    }
    if !saved.is_empty() {
        report.difference(
            "faction_system unmatched account indices",
            Vec::<u32>::new(),
            saved.keys().copied().collect::<Vec<_>>(),
        );
    }
    if !rows.is_empty() {
        report.limitation("account country references select save admission but are not independently serialized; verify the member identity in the matching screen","FactionAccounts.country");
        for field in ["contribution_subject_gain", "population_growth"] {
            report.limitation("effective country accumulator operands are not independently serialized in faction accounts; compare the demanded getter and the dated contribution explanation in integration", format!("FactionAccounts.{field}"));
        }
        for field in [
            "projection",
            "influence_share_raw",
            "projection_share_raw",
            "projection_rank",
        ] {
            report.limitation("member projection, normalized shares and rank are unsaved retained refresh outputs; verify the matching faction member screen",format!("FactionAccounts.{field}"));
        }
    }
    report.compared("FactionAccounts", rows.len());
    Ok(())
}

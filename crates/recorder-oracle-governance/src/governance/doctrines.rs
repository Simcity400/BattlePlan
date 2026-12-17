use super::*;

fn token(tokens: &TokenNames<'_>, id: u32) -> io::Result<Vec<u8>> {
    tokens
        .get(&id)
        .map(|bytes| content_reader_parser::parser::c_string(bytes).to_vec())
        .ok_or_else(|| {
            invalid(format!(
                "doctrine token {id} missing from recorded dictionary"
            ))
        })
}
fn optional_token(tokens: &TokenNames<'_>, id: Option<u32>) -> io::Result<Option<Vec<u8>>> {
    id.map(|id| token(tokens, id)).transpose()
}
fn ordinal(index: usize) -> io::Result<u32> {
    u32::try_from(index).map_err(|_| invalid("saved doctrine ordinal outside native width"))
}

pub(super) fn compare_doctrines(
    frame: &DecodedFrame,
    pack: &saved::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let statuses = pack
        .doctrine
        .as_ref()
        .ok_or_else(|| invalid("doctrine comparison requires the saved doctrine block"))?;
    let countries = complete::<tables::DoctrineCountries>(frame)?;
    let folders = complete::<tables::DoctrineFolders>(frame)?;
    let tracks = complete::<tables::DoctrineTracks>(frame)?;
    let leaders = complete::<tables::DoctrineLeaderMastery>(frame)?;
    let costs = complete::<tables::DoctrineCostReductions>(frame)?;
    let grants = complete::<tables::DoctrineMasteryGrants>(frame)?;
    let equipment = complete::<tables::DoctrineEquipmentBonuses>(frame)?;
    report.limitation("doctrine effective daily mastery is an unsaved native cache; saved daily_mastery is the unit-source contribution", "DoctrineTracks.effective_daily_mastery");
    let mut expected_countries = Vec::new();
    let mut expected_folders = Vec::new();
    let mut expected_tracks = Vec::new();
    let mut expected_leaders = Vec::new();
    let mut expected_costs = Vec::new();
    let mut expected_grants = Vec::new();
    let mut expected_equipment = Vec::new();
    for (slot, status) in statuses.iter().enumerate() {
        let slot = ordinal(slot)?;
        expected_countries.push((slot, status.country.clone()));
        for (i, folder) in status.folders.iter().enumerate() {
            let i = ordinal(i)?;
            expected_folders.push((
                slot,
                i,
                folder.folder.clone(),
                folder.grand_doctrine.clone(),
                folder.completed_subdoctrines.clone(),
            ));
            for (j, track) in folder.tracks.iter().enumerate() {
                let j = ordinal(j)?;
                expected_tracks.push((
                    slot,
                    i,
                    j,
                    track.sub_doctrine.clone(),
                    track.rewards,
                    track.mastery.raw,
                    track.mastery_bank.raw,
                    track.daily_mastery.raw,
                ));
                for (k, leader) in track.leaders_daily_mastery.iter().enumerate() {
                    expected_leaders.push((
                        slot,
                        i,
                        j,
                        ordinal(k)?,
                        leader.leader,
                        leader.mastery.raw,
                    ));
                }
            }
        }
        for (i, cost) in status.cost_reductions.iter().enumerate() {
            expected_costs.push((
                slot,
                ordinal(i)?,
                cost.as_ref().map(|cost| {
                    (
                        cost.uses,
                        cost.name.clone(),
                        cost.cost_factor.raw,
                        cost.folder.clone(),
                    )
                }),
            ));
        }
        for (i, grant) in status.daily_mastery.iter().enumerate() {
            expected_grants.push((
                slot,
                ordinal(i)?,
                grant.as_ref().map(|grant| {
                    let filter = &grant.relevant_tracks;
                    (
                        grant.name.clone(),
                        (
                            filter.track.clone(),
                            filter.folder.clone(),
                            filter.grand_doctrine.clone(),
                            filter.sub_doctrine.clone(),
                            filter.track_index,
                        ),
                        grant.daily_mastery.raw,
                        grant.bonus.raw,
                        grant.days,
                    )
                }),
            ));
        }
        for (i, bonus) in status.equipment_bonuses.iter().enumerate() {
            expected_equipment.push((
                slot,
                ordinal(i)?,
                bonus.id.clone(),
                bonus.index,
                bonus.equipment_bonus,
            ));
        }
    }
    let actual_countries = countries
        .iter()
        .map(|row| {
            Ok((
                row.slot,
                if row.country as i32 > 0 {
                    Some(required_country_tag(row.country, links)?.to_vec())
                } else {
                    None
                },
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let actual_folders = folders
        .iter()
        .map(|row| {
            Ok((
                row.slot,
                row.ordinal,
                token(tokens, row.folder)?,
                optional_token(tokens, row.grand_doctrine)?,
                row.completed_subdoctrines
                    .iter()
                    .map(|&id| token(tokens, id))
                    .collect::<io::Result<Vec<_>>>()?,
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let actual_tracks = tracks
        .iter()
        .map(|row| {
            Ok((
                row.slot,
                row.folder,
                row.ordinal,
                optional_token(tokens, row.sub_doctrine)?,
                row.rewards,
                row.mastery,
                row.mastery_bank,
                row.daily_mastery,
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let actual_leaders = leaders
        .iter()
        .map(|row| {
            (
                row.slot,
                row.folder,
                row.track,
                row.ordinal,
                ((row.leader >> 32) as u32, row.leader as u32),
                row.mastery,
            )
        })
        .collect();
    let actual_costs = costs
        .iter()
        .map(|row| {
            let valid = row.folder.is_some() && row.uses > 0 && row.cost_factor != 0;
            Ok((
                row.slot,
                row.ordinal,
                if valid {
                    Some((
                        row.uses,
                        content_reader_parser::parser::c_string(&row.name).to_vec(),
                        row.cost_factor,
                        token(tokens, row.folder.expect("valid folder"))?,
                    ))
                } else {
                    None
                },
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let expiry_by_slot: BTreeMap<_, _> = countries
        .iter()
        .map(|country| (country.slot, country.expiry_events))
        .collect();
    let actual_grants = grants
        .iter()
        .map(|row| {
            let filter = &row.relevant_tracks;
            let expiry_events = *expiry_by_slot
                .get(&row.slot)
                .ok_or_else(|| invalid("doctrine grant lacks its country expiry anchor"))?;
            let days = row.days_at(expiry_events);
            Ok((
                row.slot,
                row.ordinal,
                if days > 0 && (row.daily_mastery != 0 || row.bonus != 0) {
                    Some((
                        row.name
                            .as_deref()
                            .map(content_reader_parser::parser::c_string)
                            .map(<[u8]>::to_vec),
                        (
                            optional_token(tokens, filter.track)?,
                            optional_token(tokens, filter.folder)?,
                            optional_token(tokens, filter.grand_doctrine)?,
                            optional_token(tokens, filter.sub_doctrine)?,
                            filter.track_index,
                        ),
                        row.daily_mastery,
                        row.bonus,
                        days,
                    ))
                } else {
                    None
                },
            ))
        })
        .collect::<io::Result<Vec<_>>>()?;
    let actual_equipment = equipment
        .iter()
        .map(|row| Ok((row.slot, row.ordinal, token(tokens, row.id)?, row.index, row.equipment_bonus)))
        .collect::<io::Result<Vec<_>>>()?;
    equal(
        report,
        "doctrine.countries",
        actual_countries,
        expected_countries,
    );
    equal(report, "doctrine.folders", actual_folders, expected_folders);
    equal(report, "doctrine.tracks", actual_tracks, expected_tracks);
    equal(
        report,
        "doctrine.leaders_daily_mastery",
        actual_leaders,
        expected_leaders,
    );
    equal(
        report,
        "doctrine.cost_reduction",
        actual_costs,
        expected_costs,
    );
    equal(
        report,
        "doctrine.daily_mastery",
        actual_grants,
        expected_grants,
    );
    equal(
        report,
        "doctrine.equipment_bonus",
        actual_equipment,
        expected_equipment,
    );
    for (name, count) in [
        ("DoctrineCountries", countries.len()),
        ("DoctrineFolders", folders.len()),
        ("DoctrineTracks", tracks.len()),
        ("DoctrineLeaderMastery", leaders.len()),
        ("DoctrineCostReductions", costs.len()),
        ("DoctrineMasteryGrants", grants.len()),
        ("DoctrineEquipmentBonuses", equipment.len()),
    ] {
        report.compared(name, count);
    }
    Ok(())
}

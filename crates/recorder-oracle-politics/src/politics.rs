
use super::{
    Report, complete, country_tag, current_slice_owners, invalid, required_country_tag,
    slice_owner_limitation,
};
use content_reader_save::{Save, characters as saved, governance};
use replay_data::{rows::CountryRow, rows::PartyLeaderRow, rows::TableId, rows::tables};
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
) {
    report.attempt_table(TableId::CountryCharacters, |report| {
        character_records::<tables::CountryCharacters>(
            frame,
            &save.characters.character_status,
            links,
            report,
        )
    });
    report.attempt_table(TableId::CountryRetiredCharacters, |report| {
        character_records::<tables::CountryRetiredCharacters>(
            frame,
            &save.characters.retired_character_status,
            links,
            report,
        )
    });
    report.attempt_table(TableId::PartyLeaders, |report| {
        party_leaders(frame, &save.governance, &save.characters, links, report)
    });
    report.attempt_table(TableId::CountryCivilWars, |report| {
        civil_wars(frame, &save.countries, links, report)
    });
    report.attempt_table(TableId::AdvisorTokens, |report| {
        advisor_tokens(frame, &save.characters, report)
    });
    report.attempt_table(TableId::AvailableAdvisors, |report| {
        available_advisors(frame, &save.characters, links, report)
    });
    report.attempt_table(TableId::FactionAdvisors, |report| {
        faction_advisors(frame, &save.factions, &save.characters, report)
    });
}

fn available_advisors(
    frame: &DecodedFrame,
    pack: &saved::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::AvailableAdvisors>(frame)?;
    let manager = pack
        .manager
        .as_ref()
        .ok_or_else(|| invalid("save lacks character_manager"))?;
    let current = current_slice_owners(frame, TableId::AvailableAdvisors, report)?;
    slice_owner_limitation(frame, TableId::AvailableAdvisors, &current, report);
    let current: Option<BTreeSet<&[u8]>> = match &current {
        None => None,
        Some(owners) => {
            let mut tags = BTreeSet::new();
            for &owner in owners {
                if let Some(tag) = country_tag(owner, links)? {
                    tags.insert(tag);
                }
            }
            Some(tags)
        }
    };
    let read_now = |tag: &[u8]| current.as_ref().is_none_or(|tags| tags.contains(tag));
    let mut recorded = BTreeMap::<Vec<u8>, BTreeSet<(u32, Vec<u8>)>>::new();
    let mut compared = 0;
    for row in rows {
        let tag = required_country_tag(row.country, links)?;
        if !read_now(tag) {
            continue;
        }
        compared += 1;
        recorded.entry(tag.to_vec()).or_default().insert((
            row.character,
            content_reader_parser::parser::c_string(&row.idea).to_vec(),
        ));
    }
    for (tag, records) in report.canonical_countries(&pack.character_status) {
        if !read_now(tag.as_slice()) {
            continue;
        }
        let mut expected = BTreeSet::new();
        let mut missing = false;
        for record in records {
            match record.advisor {
                Some(false) => continue,
                None => {
                    missing = true;
                    report.limitation(
                        "saved character_status omits advisor flag; available-advisor membership cannot be established",
                        format!(
                            "{} character {:?}",
                            String::from_utf8_lossy(tag),
                            record.character,
                        ),
                    );
                    continue;
                }
                Some(true) => {}
            }
            let handle = record.character;
            if handle == 0 {
                return Err(invalid("saved advisor status has a null character"));
            }
            let id = (handle >> 32) as u32;
            let character = manager
                .characters
                .get(&handle)
                .ok_or_else(|| invalid("saved advisor status character missing from manager"))?;
            for role in &character.advisors {
                expected.insert((id, role.idea.clone().unwrap_or_default()));
            }
        }
        let actual = recorded.remove(tag).unwrap_or_default();
        let mut candidates = BTreeMap::<Vec<u8>, BTreeSet<(u32, Vec<u8>)>>::new();
        for item in &expected {
            candidates
                .entry(item.1.to_ascii_lowercase())
                .or_default()
                .insert(item.clone());
        }
        for (idea, members) in &candidates {
            if !idea.is_ascii() {
                report.limitation(
                    "the save cannot certify non-ASCII _stricmp equivalence or the primary comparison word, so available-advisor representative completeness is unverified",
                    format!("{}.AvailableAdvisors {members:?}", String::from_utf8_lossy(tag)),
                );
                continue;
            }
            let present = if members.len() == 1 && !missing {
                actual.contains(members.first().unwrap())
            } else {
                actual
                    .iter()
                    .any(|item| item.1.to_ascii_lowercase() == *idea)
            };
            if !present {
                report.difference(
                    format!(
                        "{}.AvailableAdvisors idea {:?}",
                        String::from_utf8_lossy(tag),
                        String::from_utf8_lossy(idea),
                    ),
                    "absent",
                    "present",
                );
            }
            if members.len() > 1 {
                report.limitation(
                    "the game inserts only comparator-distinct ideas; the save omits the primary key word and cannot certify the representative or cardinality of shared idea keys",
                    format!("{}.AvailableAdvisors {members:?}", String::from_utf8_lossy(tag)),
                );
            }
        }
        if !missing {
            for item in actual.difference(&expected) {
                report.difference(
                    format!(
                        "{}.AvailableAdvisors {item:?}",
                        String::from_utf8_lossy(tag)
                    ),
                    "present",
                    "absent",
                );
            }
        }
    }
    for (tag, members) in recorded {
        report.difference(
            format!("{}.AvailableAdvisors", String::from_utf8_lossy(&tag)),
            members.len(),
            "country absent from save",
        );
    }
    report.compared("AvailableAdvisors", compared);
    report.limitation(
        "the game saves advisor status and roles but not the available-advisor vector order or duplicate multiplicity; non-ASCII case-insensitive comparison equivalence is not certified by the saved idea bytes",
        "AvailableAdvisors.ordinal",
    );
    Ok(())
}

fn faction_advisors(
    frame: &DecodedFrame,
    factions: &BTreeMap<u64, content_reader_save::Faction>,
    characters: &saved::Pack,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::FactionAdvisors>(frame)?;
    let mut recorded = BTreeMap::<u64, BTreeMap<u32, &[u8]>>::new();
    for row in rows {
        if recorded
            .entry(row.faction)
            .or_default()
            .insert(row.ordinal, row.token.as_slice())
            .is_some()
        {
            return Err(invalid("FactionAdvisors records a slot twice"));
        }
    }
    let manager = characters.manager.as_ref();
    let mut by_token = BTreeMap::<&[u8], Vec<&saved::Character>>::new();
    for character in manager
        .iter()
        .flat_map(|manager| manager.characters.values())
    {
        by_token
            .entry(character.token.as_slice())
            .or_default()
            .push(character);
    }
    let mut ambiguous = Vec::new();
    for (&id, faction) in factions {
        let label = format!("FactionAdvisors {}", id >> 32);
        let mut actual = recorded.remove(&id).unwrap_or_default();
        for (ordinal, saved) in faction.advisor_slots.iter().enumerate() {
            let label = format!("{label}[{ordinal}]");
            let row = actual.remove(&(ordinal as u32));
            report.scalar_checks += 1;
            let (row, advisor) = match (row, saved) {
                (None, None) => continue,
                (Some(row), Some(advisor)) => (row, advisor),
                (row, advisor) => {
                    report.difference(
                        label,
                        row.map(|token| String::from_utf8_lossy(token).into_owned()),
                        advisor
                            .as_ref()
                            .map(|token| String::from_utf8_lossy(token).into_owned()),
                    );
                    continue;
                }
            };
            let ideas: Vec<&[u8]> = match by_token.get(advisor.as_slice()).map(Vec::as_slice) {
                Some([character]) => character
                    .advisors
                    .iter()
                    .map(|role| role.idea.as_deref().unwrap_or_default())
                    .collect(),
                _ => {
                    report.difference(
                        format!("{label} advisor character"),
                        String::from_utf8_lossy(row).into_owned(),
                        format!(
                            "no single saved character {}",
                            String::from_utf8_lossy(advisor)
                        ),
                    );
                    continue;
                }
            };
            let matches = match ideas.as_slice() {
                [idea] => *idea == row,
                ideas => {
                    ambiguous.push(label.clone());
                    ideas.contains(&row)
                }
            };
            if !matches {
                report.difference(
                    format!("{label}.token"),
                    String::from_utf8_lossy(row).into_owned(),
                    ideas
                        .iter()
                        .map(|idea| String::from_utf8_lossy(idea).into_owned())
                        .collect::<Vec<_>>(),
                );
            }
        }
        for (ordinal, token) in actual {
            report.difference(
                format!("{label}[{ordinal}]"),
                String::from_utf8_lossy(token).into_owned(),
                "no saved slot",
            );
        }
    }
    for (id, slots) in recorded {
        report.difference(
            format!("FactionAdvisors {}", id >> 32),
            slots.len(),
            "faction absent from save",
        );
    }
    if !ambiguous.is_empty() {
        report.limitation(
            "the save names a faction slot's advisor by its character, and that character has several advisor roles, so the slot's idea token is only checked to be one of them",
            ambiguous.join(", "),
        );
    }
    report.compared("FactionAdvisors", rows.len());
    Ok(())
}

fn advisor_token_key(token: &[u8]) -> (u32, Vec<u8>) {
    let hash = token.iter().fold(0x811c_9dc5_u32, |hash, byte| {
        (hash ^ u32::from(byte.to_ascii_lowercase())).wrapping_mul(0x0100_0193)
    });
    (
        hash,
        content_reader_parser::parser::c_string(token).to_ascii_lowercase(),
    )
}

fn advisor_tokens(frame: &DecodedFrame, pack: &saved::Pack, report: &mut Report) -> io::Result<()> {
    let rows = complete::<tables::AdvisorTokens>(frame)?;
    let mut recorded = BTreeMap::new();
    for row in rows {
        if recorded
            .insert(advisor_token_key(&row.token), row.token.as_slice())
            .is_some()
        {
            return Err(invalid("AdvisorTokens records a token twice"));
        }
    }
    let manager = pack
        .manager
        .as_ref()
        .ok_or_else(|| invalid("save lacks character_manager"))?;
    let mut expected = BTreeMap::new();
    let mut listed = BTreeSet::new();
    let lists = [
        ("character_status", &pack.character_status, false),
        (
            "retired_character_status",
            &pack.retired_character_status,
            true,
        ),
    ];
    for (list, countries, retired) in lists {
        for (tag, statuses) in report.canonical_countries(countries) {
            for status in statuses {
                listed.insert(status.character);
                match (retired, status.advisor) {
                    (true, _) | (false, Some(true)) => {}
                    (false, Some(false)) => continue,
                    (false, None) => {
                        return Err(invalid(format!(
                            "{} {list} lacks its advisor flag",
                            String::from_utf8_lossy(tag)
                        )));
                    }
                }
                let character = manager.characters.get(&status.character).ok_or_else(|| {
                    invalid(format!(
                        "{} {list} names an unsaved character {}",
                        String::from_utf8_lossy(tag),
                        status.character >> 32
                    ))
                })?;
                for role in &character.advisors {
                    let idea = role.idea.as_deref().unwrap_or_default();
                    expected.entry(advisor_token_key(idea)).or_insert(idea);
                }
            }
        }
    }
    report.scalar_checks += 1;
    for (key, missing) in &expected {
        if recorded.contains_key(key) {
            continue;
        }
        report.difference(
            "AdvisorTokens",
            "absent",
            String::from_utf8_lossy(missing).into_owned(),
        );
    }
    let mut recorded_roles = None;
    for (key, extra) in &recorded {
        if expected.contains_key(key) {
            continue;
        }
        let runtime_only = !report.load_hour && {
            let roles = match recorded_roles {
                Some(roles) => roles,
                None => *recorded_roles.insert(complete::<tables::AdvisorRoles>(frame)?),
            };
            let holders = manager
                .characters
                .iter()
                .filter(|(_, character)| {
                    character.advisors.iter().any(|role| {
                        advisor_token_key(role.idea.as_deref().unwrap_or_default()) == *key
                    })
                })
                .map(|(&handle, _)| handle)
                .chain(
                    roles
                        .iter()
                        .filter(|role| advisor_token_key(&role.idea) == *key)
                        .map(|role| (u64::from(role.character) << 32) | 73),
                )
                .collect::<BTreeSet<_>>();
            !holders.is_empty() && holders.is_disjoint(&listed)
        };
        let token = String::from_utf8_lossy(extra).into_owned();
        if runtime_only {
            report.limitation(
                "runtime-only advisor token: character not in the saved rosters",
                format!("AdvisorTokens {token}"),
            );
        } else {
            report.difference("AdvisorTokens", token, "absent");
        }
    }
    report.limitation(
        "no writer saves the advisor idea-token set; it is compared with the set loading the save builds (the country-character loader): the idea tokens of the saved advisor roles of every character_status marked advisor=yes (advisor-status updating) and of every retired_character_status character, using the native ASCII-folded hash and case-insensitive key; role strings are saved exactly, but set spelling depends on unsaved insertion history; exactly at a load hour all membership mismatches are differences, elsewhere a recorded token whose holders are in neither list is a runtime-only limitation (dynamic-country resetting drops a country's lists without an erase); the game omits empty idea strings, but the game inserts their empty key",
        "AdvisorTokens",
    );
    report.compared("AdvisorTokens", rows.len());
    Ok(())
}

fn civil_wars(
    frame: &DecodedFrame,
    countries: &BTreeMap<Vec<u8>, content_reader_save::Country>,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::CountryCivilWars>(frame)?;
    let mut recorded = by_country(rows, links, "CountryCivilWars", |row| {
        (row.country, row.ordinal)
    })?;
    for (tag, country) in report.canonical_countries(countries) {
        let label = format!("CountryCivilWars {}", String::from_utf8_lossy(tag));
        let mut actual = Vec::new();
        for row in recorded.remove(tag.as_slice()).unwrap_or_default() {
            actual.push(
                country_tag(row.target, links)?
                    .ok_or_else(|| invalid(format!("{label} records a null reference")))?,
            );
        }
        let expected: Vec<&[u8]> = country
            .civil_war_targets
            .iter()
            .map(Vec::as_slice)
            .collect();
        report.scalar_checks += 1;
        if actual != expected {
            let names = |tags: &[&[u8]]| {
                tags.iter()
                    .map(|tag| String::from_utf8_lossy(tag).into_owned())
                    .collect::<Vec<_>>()
            };
            report.difference(label, names(&actual), names(&expected));
        }
    }
    for (tag, list) in recorded {
        report.difference(
            format!("CountryCivilWars {}", String::from_utf8_lossy(tag)),
            list.len(),
            "country absent from save",
        );
    }
    report.compared("CountryCivilWars", rows.len());
    Ok(())
}

fn character_handle(id: u32) -> u64 {
    (u64::from(id) << 32) | u64::from(engine_native::ccharacter::REFERENCE_TYPE)
}

fn by_country<'a, R>(
    rows: &'a [R],
    links: &BTreeMap<u32, &'a CountryRow>,
    table: &str,
    key: impl Fn(&R) -> (u32, u32),
) -> io::Result<BTreeMap<&'a [u8], Vec<&'a R>>> {
    let mut grouped = BTreeMap::<&[u8], (u32, Vec<&R>)>::new();
    for row in rows {
        let (country, ordinal) = key(row);
        let tag = required_country_tag(country, links)?;
        let (raw, list) = grouped.entry(tag).or_insert((country, Vec::new()));
        if *raw != country {
            return Err(invalid(format!(
                "{table} records two country references for {}",
                String::from_utf8_lossy(tag)
            )));
        }
        if ordinal as usize != list.len() {
            return Err(invalid(format!(
                "{table} ordinals are not contiguous from zero within a country"
            )));
        }
        list.push(row);
    }
    Ok(grouped
        .into_iter()
        .map(|(tag, (_, list))| (tag, list))
        .collect())
}

fn character_records<T>(
    frame: &DecodedFrame,
    saved: &BTreeMap<Vec<u8>, Vec<saved::CharacterStatus>>,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()>
where
    T: replay_data::rows::TableSchema<Row = replay_data::rows::CountryCharacterRow>,
{
    let name = format!("{:?}", T::ID);
    let rows = complete::<T>(frame)?;
    let mut recorded = by_country(rows, links, &name, |row| (row.country, row.ordinal))?;
    for (tag, expected) in saved {
        let label = format!("{name} {}", String::from_utf8_lossy(tag));
        let actual = recorded.remove(tag.as_slice()).unwrap_or_default();
        let mut set = BTreeSet::new();
        for row in &actual {
            match row.character {
                Some(id) => {
                    set.insert(character_handle(id));
                }
                None => report.difference(
                    format!("{label}[{}]", row.ordinal),
                    "null record",
                    "the writer dereferences every record",
                ),
            }
        }
        let expected: BTreeSet<u64> = expected.iter().map(|status| status.character).collect();
        for missing in expected.difference(&set) {
            report.difference(format!("{label} character"), "absent", missing >> 32);
        }
        for extra in set.difference(&expected) {
            report.difference(format!("{label} character"), extra >> 32, "absent");
        }
    }
    for (tag, list) in recorded {
        report.difference(
            format!("{name} {}", String::from_utf8_lossy(tag)),
            list.len(),
            "country absent from save",
        );
    }
    report.limitation(
        "each record list is written through a map keyed by the character reference (the country character save writer), so the native record order (sorted by name token) and duplicate records are not compared; the records compare as a set",
        name.as_str(),
    );
    report.compared(&name, rows.len());
    Ok(())
}

fn party_leaders(
    frame: &DecodedFrame,
    governance: &governance::Pack,
    characters: &saved::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::PartyLeaders>(frame)?;
    let mut tokens = BTreeMap::new();
    for party in complete::<tables::PoliticalParties>(frame)? {
        if tokens
            .insert((party.country, party.id), party.token.as_slice())
            .is_some()
        {
            return Err(invalid("duplicate PoliticalParties key"));
        }
    }
    let mut recorded = BTreeMap::<(&[u8], &[u8]), Vec<&PartyLeaderRow>>::new();
    let mut raws = BTreeMap::<&[u8], u32>::new();
    for row in rows {
        let tag = required_country_tag(row.country, links)?;
        if *raws.entry(tag).or_insert(row.country) != row.country {
            return Err(invalid(format!(
                "PartyLeaders records two country references for {}",
                String::from_utf8_lossy(tag)
            )));
        }
        let token = tokens.get(&(row.country, row.party)).ok_or_else(|| {
            invalid(format!(
                "PartyLeaders party {} of {} has no PoliticalParties row",
                row.party,
                String::from_utf8_lossy(tag)
            ))
        })?;
        let list = recorded.entry((tag, token)).or_default();
        if row.ordinal as usize != list.len() {
            return Err(invalid(
                "PartyLeaders ordinals are not contiguous from zero within a party",
            ));
        }
        list.push(row);
    }
    let roles = characters.manager.as_ref();
    let keys = super::characters::leader_role_keys(frame)?;
    let mut unjoined = Vec::new();
    let mut compared = 0;
    for (tag, country) in report.canonical_countries(&governance.countries) {
        let Some(politics) = &country.politics else {
            continue;
        };
        for (party, expected) in &politics.leaders {
            let label = format!(
                "PartyLeaders {} {}",
                String::from_utf8_lossy(tag),
                String::from_utf8_lossy(party)
            );
            let actual = recorded
                .remove(&(tag.as_slice(), party.as_slice()))
                .unwrap_or_default();
            if actual.len() != expected.len() {
                report.difference(format!("{label} count"), actual.len(), expected.len());
            }
            for (ordinal, (row, saved)) in actual.iter().zip(expected).enumerate() {
                compared += 1;
                let label = format!("{label}[{ordinal}]");
                let reference = (saved.character != (0, 0)).then_some(saved.character);
                let recorded_reference = row
                    .character
                    .map(|id| (id, engine_native::ccharacter::REFERENCE_TYPE));
                if recorded_reference != reference {
                    report.difference(
                        format!("{label}.character"),
                        row.character,
                        reference.map(|(id, _)| id),
                    );
                }
                let role = reference.and_then(|(id, _)| {
                    let character = roles?.characters.get(&character_handle(id))?;
                    let keys = keys.get(&character_handle(id))?;
                    if keys.len() != character.country_leaders.len() {
                        return None;
                    }
                    let position = keys.binary_search(&row.role?).ok()?;
                    character.country_leaders.get(position)
                });
                if let Some(role) = role {
                    if role.ideology != saved.ideology {
                        report.difference(format!("{label}.role"), &role.ideology, &saved.ideology);
                    }
                    if row.leader_id != role.id.unwrap_or(-1) {
                        report.difference(
                            format!("{label}.leader_id"),
                            row.leader_id,
                            role.id.unwrap_or(-1),
                        );
                    }
                } else if reference.is_some() {
                    report.difference(
                        format!("{label}.role"),
                        row.role,
                        "no matching saved role position",
                    );
                } else {
                    unjoined.push(format!("{label}.leader_id"));
                }
            }
            for (ordinal, extra) in actual.iter().enumerate().skip(expected.len()) {
                report.difference(format!("{label}[{ordinal}]"), extra.character, "absent");
            }
            for (ordinal, missing) in expected.iter().enumerate().skip(actual.len()) {
                report.difference(format!("{label}[{ordinal}]"), "absent", missing.character.0);
            }
        }
    }
    for ((tag, party), list) in recorded {
        report.difference(
            format!(
                "PartyLeaders {} {}",
                String::from_utf8_lossy(tag),
                String::from_utf8_lossy(party)
            ),
            list.len(),
            "party absent from save",
        );
    }
    if !unjoined.is_empty() {
        report.limitation(
            "the party writer saves no leader id and a null character has no serialized role, so its leader_id is unverified",
            unjoined.join(", "),
        );
    }
    report.compared("PartyLeaders", compared);
    Ok(())
}

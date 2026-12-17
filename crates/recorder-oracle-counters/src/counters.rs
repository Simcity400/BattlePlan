use super::*;
pub fn eq<T: PartialEq + std::fmt::Debug>(r: &mut Report, label: &str, a: T, b: T) {
    r.scalar_checks += 1;
    if a != b {
        r.difference(label, a, b);
    }
}
pub fn compare(frame: &DecodedFrame, save: &Save, report: &mut Report) {
    report.attempt_table(TableId::CountryCounterInputs, |r| {
        sent_expeditionaries(frame, save, r)
    });
    report.attempt_table(TableId::SentVolunteers, |r| sent_volunteers(frame, save, r));
    report.attempt_table(TableId::ProvinceUnitOrder, |r| provinces(frame, save, r));
    report.attempt_table(TableId::CharacterPortraits, |r| characters(frame, save, r));
    report.attempt_table(TableId::LeaderPortraits, |r| leaders(frame, save, r));
}
fn sent_expeditionaries(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::CountryCounterInputs>()?;
    let context = country_context(frame)?;
    for row in rows {
        let tag = required_country_tag(row.country, &context.links)?;
        let label = format!(
            "CountryCounterInputs {} sent expeditionaries",
            String::from_utf8_lossy(tag)
        );
        let expected = save
            .counter_inputs
            .sent_expeditionaries
            .get(tag)
            .map_or(&[][..], Vec::as_slice);
        let actual = row
            .sent_expeditionaries
            .require(&label)
            .map_err(invalid)?
            .as_ref()
            .map(|values| &values[..]);
        eq(r, &label, actual, Some(expected));
    }
    r.compared("CountryCounterInputs.sent_expeditionaries", rows.len());
    Ok(())
}
fn sent_volunteers(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::SentVolunteers>()?;
    let context = country_context(frame)?;
    let mut actual = BTreeMap::new();
    for row in rows {
        let tag = required_country_tag(row.country, &context.links)?;
        let handles: &mut Vec<u64> = actual.entry(tag.to_vec()).or_default();
        if handles.len() != row.ordinal as usize {
            return Err(invalid("SentVolunteers ordinals are not contiguous"));
        }
        handles.push(row.division);
    }
    compare_sent_volunteers(&actual, &save.counter_inputs.sent_volunteers, r);
    r.compared("SentVolunteers", rows.len());
    Ok(())
}
fn compare_sent_volunteers(
    actual: &BTreeMap<Vec<u8>, Vec<u64>>,
    expected: &BTreeMap<Vec<u8>, Vec<u64>>,
    r: &mut Report,
) {
    let tags: BTreeSet<_> = actual.keys().chain(expected.keys()).collect();
    for tag in tags {
        eq(
            r,
            &format!("SentVolunteers {} order", String::from_utf8_lossy(tag)),
            actual.get(tag).map_or(&[][..], Vec::as_slice),
            expected.get(tag).map_or(&[][..], Vec::as_slice),
        );
    }
}
fn provinces(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::ProvinceUnitOrder>()?;
    let province_ids: BTreeSet<_> = frame
        .complete::<tables::Provinces>()?
        .iter()
        .map(|p| p.id)
        .collect();
    eq(
        r,
        "ProvinceUnitOrder province census",
        rows.iter().map(|p| p.province).collect::<BTreeSet<_>>(),
        province_ids,
    );
    let mut seen_divisions = BTreeSet::new();
    let mut seen_tasks = BTreeSet::new();
    let mut seen_guns = BTreeSet::new();
    for row in rows {
        for &handle in &row.mixed {
            if let Some(d) = save.divisions.get(&handle) {
                if !seen_divisions.insert(handle) {
                    return Err(invalid("division repeated in province mixed roster"));
                }
                eq(
                    r,
                    &format!("ProvinceUnitOrder {handle} division location"),
                    Some(row.province),
                    d.province,
                );
            } else if let Some(t) = save.task_forces.get(&handle) {
                if !seen_tasks.insert(handle) {
                    return Err(invalid("task force repeated in province mixed roster"));
                }
                eq(
                    r,
                    &format!("ProvinceUnitOrder {handle} task location"),
                    Some(row.province),
                    t.province,
                );
            } else if let Some(g) = save.railway_guns.get(&handle) {
                if !seen_guns.insert(handle) {
                    return Err(invalid("railway gun repeated in province mixed roster"));
                }
                eq(
                    r,
                    &format!("ProvinceUnitOrder {handle} railway gun location"),
                    Some(row.province),
                    g.province,
                );
            } else {
                r.difference(
                    format!("ProvinceUnitOrder {handle} mixed occupant"),
                    "present",
                    "no saved division, task force or railway gun",
                );
            }
        }
        let expected: BTreeSet<_> = save
            .task_forces
            .values()
            .filter(|t| t.province == Some(row.province))
            .map(|t| t.id)
            .collect();
        eq(
            r,
            &format!("ProvinceUnitOrder {} naval membership", row.province),
            row.naval.iter().copied().collect::<BTreeSet<_>>(),
            expected,
        );
        if row.naval.iter().collect::<BTreeSet<_>>().len() != row.naval.len() {
            return Err(invalid("duplicate naval province occupant"));
        }
    }
    eq(
        r,
        "ProvinceUnitOrder located division census",
        seen_divisions,
        save.divisions
            .values()
            .filter(|d| d.province.is_some())
            .map(|d| d.id)
            .collect(),
    );
    eq(
        r,
        "ProvinceUnitOrder located task-force census",
        seen_tasks,
        save.task_forces
            .values()
            .filter(|t| t.province.is_some())
            .map(|t| t.id)
            .collect(),
    );
    eq(
        r,
        "ProvinceUnitOrder located railway-gun census",
        seen_guns,
        save.railway_guns
            .values()
            .filter(|g| g.province.is_some())
            .map(|g| g.id)
            .collect(),
    );
    r.compared("ProvinceUnitOrder", rows.len());
    r.limitation("The province writer omits occupant arrays; the unit writer saves location but no province insertion ordinal. Country unit serialization order is not an independent witness of the current province order. Membership/location are checked; mixed/naval ordinals remain unverified", "ProvinceUnitOrder order");
    Ok(())
}
fn characters(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::CharacterPortraits>()?;
    let manager = save
        .characters
        .manager
        .as_ref()
        .ok_or_else(|| invalid("save lacks character manager"))?;
    let expected: BTreeSet<_> = manager
        .characters
        .keys()
        .map(|id| (id >> 32) as u32)
        .collect();
    eq(
        r,
        "CharacterPortraits character census",
        rows.iter().map(|p| p.character).collect::<BTreeSet<_>>(),
        expected,
    );
    const ROLES: [&[u8]; 6] = [
        b"civilian",
        b"army",
        b"navy",
        b"air",
        b"operative",
        b"scientist",
    ];
    const SIZES: [&[u8]; 2] = [b"small", b"large"];
    for row in rows {
        let Some(character) = manager
            .characters
            .get(&((u64::from(row.character) << 32) | 73))
        else {
            continue;
        };
        let saved = character
            .portraits
            .as_ref()
            .ok_or_else(|| invalid("character save lacks portrait holder"))?;
        let mut projected = Vec::new();
        for entry in &row.portraits {
            let role = ROLES
                .get(entry.category as usize)
                .ok_or_else(|| invalid("portrait category outside serializer mapping"))?;
            let size = SIZES
                .get(entry.size as usize)
                .ok_or_else(|| invalid("portrait size outside serializer mapping"))?;
            if entry.kind > 1 {
                return Err(invalid("portrait kind has no serialized scalar"));
            }
            projected.push(save::characters::Portrait {
                category: role.to_vec(),
                size: size.to_vec(),
                identity: content_reader_parser::parser::c_string(&entry.identity).to_vec(),
            });
        }
        eq(
            r,
            &format!("CharacterPortraits {} ordered identities", row.character),
            &projected,
            saved,
        );
    }
    r.compared("CharacterPortraits", rows.len());
    r.limitation("The portrait writers serialize category, size and the identity string for kinds0/1; the set byte and kind distinction are not serialized. Text identity comparison ends at embedded NUL; trailing resource/cache pointers are not part of the contract", "CharacterPortraits descriptor");
    Ok(())
}
pub fn hq_leader_scope(
    frame: &DecodedFrame,
    save: &Save,
    r: &mut Report,
    label: &str,
    actual: BTreeSet<u64>,
) -> io::Result<()> {
    let recorded: BTreeSet<_> = frame
        .complete::<tables::OrdersGroups>()?
        .iter()
        .filter(|group| group.hq_provider != 0 && group.leader != 0)
        .map(|group| group.leader)
        .collect();
    eq(r, &format!("{label} HQ census"), &actual, &recorded);
    let countries = save
        .naval_history
        .theatre_countries
        .as_ref()
        .ok_or_else(|| invalid("save lacks theatre countries for HQ portrait scope"))?;
    let saved: BTreeSet<_> = countries
        .values()
        .flat_map(|country| &country.land)
        .flat_map(|theatre| &theatre.definitions)
        .filter(|group| group.leader_unit.is_some_and(|unit| unit != 0))
        .filter_map(|group| group.leader.filter(|leader| *leader != 0))
        .collect();
    for leader in saved {
        eq(
            r,
            &format!("{label} {leader} saved HQ leader"),
            actual.contains(&leader),
            true,
        );
    }
    Ok(())
}

fn leaders(frame: &DecodedFrame, save: &Save, r: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::LeaderPortraits>()?;
    let by_id: BTreeMap<_, _> = rows.iter().map(|p| (p.leader, p)).collect();
    hq_leader_scope(
        frame,
        save,
        r,
        "LeaderPortraits",
        by_id.keys().copied().collect(),
    )?;
    for (&id, row) in &by_id {
        let Some(saved) = save.characters.portraits.get(&id) else {
            r.limitation(
                "HQ leader has no serialized portrait wrapper",
                format!("LeaderPortraits {id}"),
            );
            continue;
        };
        for (index, actual) in [&row.portrait_c0, &row.portrait_e0, &row.portrait_100]
            .into_iter()
            .enumerate()
        {
            eq(
                r,
                &format!("LeaderPortraits {id} string{index}"),
                content_reader_parser::parser::c_string(actual),
                saved[index].as_slice(),
            );
        }
    }
    r.compared("LeaderPortraits", rows.len());
    r.limitation("the unit-leader writer omits empty portrait_path/picture/gfx; comparison uses their proven empty-string default and text bytes through NUL. Only current HQ leaders are captured; all saved HQ leaders are required. Unsaved HQ leaders and raw character references cannot be verified by these strings", "LeaderPortraits");
    Ok(())
}

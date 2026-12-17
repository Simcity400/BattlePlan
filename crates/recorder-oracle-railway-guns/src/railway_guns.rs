
use super::*;

pub fn compare(frame: &DecodedFrame, save: &Save, report: &mut Report) {
    report.attempt_table(TableId::RailwayGunCounterInputs, |r| {
        r.compared("RailwayGunCounterInputs", validate(frame)?);
        compare_saved(frame, save, r)?;
        r.limitation(
            "The save omits naval transfer, the unit combat vector (its count, the first combat's side and province, and the attacking byte), the assignee pointer, the stat definition and its maximum strength, the received-supply ratio and the railway building level at the gun; retreat is not compared by this oracle; its combat list is the gun's own reference array, compared by its stored count; compare the rest against paused memory at the sampled hour",
            "RailwayGunCounterInputs live-only operands",
        );
        Ok(())
    });
    report.attempt("RailwayGunCounterInputs fresh", |r| compare_fresh(frame, r));
    report.attempt_table(TableId::OwnerTransportSpeeds, |r| {
        r.compared("OwnerTransportSpeeds", owner_transport(frame)?);
        r.limitation(
            "Owner transport speeds are runtime getter results (regional weather and every enemy navy's regional operands) the save omits; compare them against paused memory at the sampled hour",
            "OwnerTransportSpeeds runtime speeds",
        );
        Ok(())
    });
}

fn owner_transport(frame: &DecodedFrame) -> io::Result<usize> {
    let rows = frame.complete::<tables::OwnerTransportSpeeds>()?;
    let owners: BTreeSet<u32> = frame
        .complete::<tables::RailwayGunCounterInputs>()?
        .iter()
        .filter(|gun| {
            gun.province != 0
                || gun.ordinary_path.iter().any(|&p| p != 0)
                || gun.alternate_path.iter().any(|&p| p != 0)
        })
        .map(|gun| gun.logical_owner)
        .filter(|&owner| owner as i32 > 0)
        .collect();
    if rows
        .windows(2)
        .any(|pair| (pair[0].owner, pair[0].region) >= (pair[1].owner, pair[1].region))
    {
        return Err(invalid("OwnerTransportSpeeds rows are not in key order"));
    }
    let recorded: BTreeSet<u32> = rows.iter().map(|row| row.owner).collect();
    if recorded != owners {
        return Err(invalid(
            "OwnerTransportSpeeds owners differ from the railway guns' logical owners",
        ));
    }
    Ok(rows.len())
}

fn compare_fresh(frame: &DecodedFrame, report: &mut Report) -> io::Result<()> {
    let rows = frame.complete::<tables::RailwayGunCounterInputs>()?;
    for row in rows {
        let label = format!("RailwayGunCounterInputs {}.fresh", row.gun);
        let Some(packet) = report.recorded(&row.fresh, "RailwayGunCounterInputs.fresh", &label)
        else {
            continue;
        };
        let Some(packet) = packet else {
            report.difference(
                &label,
                "unavailable",
                "required current-hour railway-gun packet",
            );
            continue;
        };
        if !report.packet_fresh(&label, packet.sample_hour, frame.hour) {
            continue;
        }
        if row.naval_transfer == 0 {
            for (name, missing) in [
                ("maximum_speed", packet.maximum_speed.is_none()),
                ("land_supply_factor", packet.land_supply_factor.is_none()),
            ] {
                if missing {
                    report.difference(
                        format!("{label}.{name}"),
                        "unavailable",
                        "required land getter operand",
                    );
                }
            }
        } else {
            report.limitation("nonnull native transfer selects transport and does not reach land maximum-speed or land-supply getters", &label);
        }
        if packet.orders_group.is_none() {
            report.difference(
                format!("{label}.orders_group"),
                "unavailable",
                "required genuine unit group identity",
            );
        }
        report.limitation("fresh variant maximum speed and composed land-supply factor are runtime getters, independently of saved equipment or strength; the unit parent group is distinct from the railway assignee and has no proved text-save join in this comparison", &label);
    }
    report.compared("RailwayGunCounterInputs.fresh", rows.len());
    Ok(())
}

fn validate(frame: &DecodedFrame) -> io::Result<usize> {
    let guns = frame.complete::<tables::RailwayGunCounterInputs>()?;
    let countries = country_context(frame)?;
    let provinces: BTreeSet<_> = frame
        .complete::<tables::Provinces>()?
        .iter()
        .map(|row| row.id)
        .collect();
    let groups: BTreeSet<_> = frame
        .complete::<tables::OrdersGroups>()?
        .iter()
        .map(|row| row.handle)
        .collect();
    let tokens: BTreeSet<_> = frame
        .complete::<tables::LexicalTokens>()?
        .iter()
        .map(|row| row.token)
        .collect();
    let mut located = BTreeMap::new();
    for row in frame.complete::<tables::ProvinceUnitOrder>()? {
        for &handle in &row.mixed {
            located.insert(handle, row.province);
        }
    }
    for row in guns {
        let label = format!("RailwayGunCounterInputs gun {}", row.gun);
        let fail = |what: String| Err(invalid(format!("{label} {what}")));
        if row.roster_owner == 0 || !countries.links.contains_key(&row.roster_owner) {
            return fail("has no live roster owner".into());
        }
        for (name, owner) in [
            ("expeditionary owner", row.expeditionary_owner),
            ("logical owner", row.logical_owner),
        ] {
            if (owner as i32) > 0 && !countries.links.contains_key(&owner) {
                return fail(format!("has unknown {name} {owner}"));
            }
        }
        if row.province != 0 && !provinces.contains(&row.province) {
            return fail(format!("has unknown province {}", row.province));
        }
        if located.get(&row.gun).copied().unwrap_or(0) != row.province {
            return fail(format!(
                "location {} disagrees with the mixed province roster",
                row.province
            ));
        }
        if row.province == 0 && row.railway_building_level.is_some() {
            return fail("has a railway building level without a province".into());
        }
        if row.assignee_group != 0 && !groups.contains(&row.assignee_group) {
            return fail(format!("has unknown assignee group {}", row.assignee_group));
        }
        if row.subunit_token == 0 || !tokens.contains(&row.subunit_token) {
            return fail(format!("has unknown subunit token {}", row.subunit_token));
        }
        if row.target != 0 && !provinces.contains(&row.target) {
            return fail(format!("has unknown target {}", row.target));
        }
        if row.combat_role > 2
            || (row.combat_role == 0) != (row.combat_province == 0)
            || (row.combat_role == 0) != (row.combat_count == 0)
        {
            return fail(format!(
                "combat role {} disagrees with combat province {} or count {}",
                row.combat_role, row.combat_province, row.combat_count
            ));
        }
        if row.attacking > 1
            || (row.combat_role == 1 && row.attacking == 0)
            || (row.combat_count == 0 && row.attacking != 0)
            || (row.combat_count == 1 && row.attacking != u8::from(row.combat_role == 1))
        {
            return fail(format!(
                "attacking byte {} disagrees with combat role {} and count {}",
                row.attacking, row.combat_role, row.combat_count
            ));
        }
        if row.combat_province != 0 && !provinces.contains(&row.combat_province) {
            return fail(format!(
                "has unknown combat province {}",
                row.combat_province
            ));
        }
        if row.naval_transfer == 0 && row.transfer_action_status != 0 {
            return fail("has a transfer action without a naval transfer".into());
        }
        for (name, value) in [
            ("naval transfer", row.naval_transfer),
            ("transfer action", row.transfer_action_status),
            ("exile", row.exiled),
            ("retreat", row.retreat),
            ("strategic redeployment", row.strategic_redeployment),
        ] {
            if value > 1 {
                return fail(format!("has non-boolean {name} byte {value}"));
            }
        }
    }
    Ok(guns.len())
}

fn check<T: PartialEq + std::fmt::Debug>(report: &mut Report, label: &str, actual: T, saved: T) {
    report.scalar_checks += 1;
    if actual != saved {
        report.difference(label, actual, saved);
    }
}

fn compare_saved(frame: &DecodedFrame, save: &Save, report: &mut Report) -> io::Result<()> {
    let countries = country_context(frame)?;
    let mut recorded: BTreeMap<_, _> = frame
        .complete::<tables::RailwayGunCounterInputs>()?
        .iter()
        .map(|row| (row.gun, row))
        .collect();
    for (&id, saved) in &save.railway_guns {
        let label = format!("railway gun type={} id={}", id as u32, id >> 32);
        let Some(row) = recorded.remove(&id) else {
            report.difference(&label, "absent", "present");
            continue;
        };
        match &row.name {
            replay_data::rows::Recorded::NotRecorded => report.limitation(
                "stored railway gun name not recorded by this format",
                format!("{label}.name"),
            ),
            replay_data::rows::Recorded::Value(None) => report.difference(
                format!("{label}.name: guarded read or name arena refusal"),
                "unavailable",
                &saved.name,
            ),
            replay_data::rows::Recorded::Value(Some(name)) => {
                let label = format!("{label}.name");
                let name = (!name.is_empty()).then(|| super::serialized_text(report, &label, name));
                check(report, &label, name, saved.name.as_deref());
            }
        }
        for (field, raw, expected) in [
            (
                "roster_owner",
                row.roster_owner,
                Some(saved.roster_owner.as_slice()),
            ),
            (
                "logical_owner",
                row.logical_owner,
                Some(saved.logical_owner.as_slice()),
            ),
            (
                "expeditionary_owner",
                row.expeditionary_owner,
                saved.expeditionary_owner.as_deref(),
            ),
        ] {
            if field == "expeditionary_owner" && (raw as i32) < 0 {
                report.limitation(
                    "the save omits signed-nonpositive expeditionary country references; the raw bits need paused-memory verification",
                    format!("{label}.{field}"),
                );
                continue;
            }
            let actual = country_tag(raw, &countries.links)?;
            check(
                report,
                &format!("{label}.{field}"),
                tag_text(actual),
                tag_text(expected),
            );
        }
        check(
            report,
            &format!("{label}.province"),
            row.province,
            saved.province.unwrap_or(0),
        );
        check(
            report,
            &format!("{label}.ordinary_path"),
            row.ordinary_path.as_slice(),
            saved.path.as_slice(),
        );
        check(
            report,
            &format!("{label}.target"),
            row.target,
            saved.support_attack.unwrap_or(0),
        );
        check(
            report,
            &format!("{label}.alternate_path"),
            row.alternate_path.as_slice(),
            saved.full_path.as_slice(),
        );
        check(
            report,
            &format!("{label}.strategic_redeployment"),
            row.strategic_redeployment != 0,
            saved.strategic_redeployment,
        );
        check(
            report,
            &format!("{label}.exiled truth"),
            row.exiled != 0,
            saved.exile,
        );
        if let Some(value) = report.recorded(
            &row.withdrawal,
            "RailwayGunCounterInputs.withdrawal",
            format!("{label}.withdrawal"),
        ) {
            match value {
                Some(raw) => check(
                    report,
                    &format!("{label}.withdrawal"),
                    *raw != 0,
                    saved.withdrawal,
                ),
                None => report.difference(
                    format!("{label}.withdrawal: guarded read refusal"),
                    "unavailable",
                    saved.withdrawal,
                ),
            }
        }
        if let Some(value) = report.recorded(
            &row.queued_actions,
            "RailwayGunCounterInputs.queued_actions",
            format!("{label}.queued_actions"),
        ) {
            match value {
                Some(count) => check(
                    report,
                    &format!("{label}.queued_actions"),
                    usize::try_from(*count).ok(),
                    Some(saved.queued_actions),
                ),
                None => report.difference(
                    format!("{label}.queued_actions: guarded read refusal"),
                    "unavailable",
                    saved.queued_actions,
                ),
            }
        }
        report.scalar(
            &label,
            "current_strength",
            Some(row.current_strength),
            Some(&saved.strength),
        );
        check(
            report,
            &format!("{label}.reference_entry_count"),
            i64::from(row.reference_entry_count),
            saved.combats.len() as i64,
        );
    }
    for id in recorded.keys() {
        report.difference(
            format!("railway gun type={} id={}", *id as u32, *id >> 32),
            "present",
            "absent",
        );
    }
    report.limitation("the unit save writer saves withdraw only as zero/nonzero truth, not raw nonzero byte identity", "RailwayGunCounterInputs.withdrawal raw byte");
    Ok(())
}

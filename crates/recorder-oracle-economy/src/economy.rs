
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};
mod market;

use content_reader_save::{Save, economy};
use replay_data::{rows::CountryResourceRow, rows::CountryRow, rows::tables};
use replay_frame::frame::DecodedFrame;

use super::{Report, TokenNames, compare_text, complete, equal, invalid, required_country_tag, FixedToken, fixed};

pub type FuelDemand = fn(&DecodedFrame, &Save, &BTreeMap<u32, &CountryRow>, &mut Report) -> io::Result<()>;

pub fn compare(
    frame: &DecodedFrame,
    saved: &Save,
    links: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
    fuel_demand: FuelDemand,
) -> io::Result<()> {
    let market_complete = market::compare(frame, saved, links, tokens, report).is_ok();
    let mut all_complete = market_complete
        & report.attempt("economy CountryFuel", |report| {
            compare_fuel(frame, &saved.economy, links, report)?;
            fuel_demand(frame, saved, links, report)
        });
    all_complete &= report.attempt("economy CountryFuelConsumers", |report| {
        compare_fuel_consumers(frame, &saved.economy, links, report)
    });
    all_complete &= report.attempt("economy CountryExperience", |report| {
        compare_experience(frame, &saved.economy, links, report)
    });
    all_complete &= report.attempt("economy CountryExperienceGains", |report| {
        let rows = complete::<tables::CountryExperienceGains>(frame)?;
        let mut countries = std::collections::BTreeSet::new();
        for row in rows {
            let country = links.get(&row.country).ok_or_else(|| invalid("experience gain country is unresolved"))?;
            if !countries.insert(country.canonical_slot) {
                return Err(invalid("experience gain country has more than one native instance"));
            }
        }
        let expected = complete::<tables::Countries>(frame)?.iter().map(|row| row.canonical_slot)
            .collect::<std::collections::BTreeSet<_>>();
        equal(report, "CountryExperienceGains country census", countries, expected);
        report.compared("CountryExperienceGains", 0);
        report.limitation("accepted experience awards and native country-instance words are not serialized; this checks recording census/ownership only, not gain agreement. Daily counters may clamp or reset and bank deltas include spending/caps, so neither is substituted as a gain oracle", format!("CountryExperienceGains: {} rows, zero save comparisons", rows.len()));
        Ok(())
    });
    all_complete &= report.attempt("economy PurchaseContracts", |report| {
        compare_purchases(frame, &saved.economy, links, report)
    });
    all_complete &= report.attempt("economy CountryResources", |report| {
        compare_resources(frame, &saved.economy, links, tokens, report)
    });
    all_complete &= report.attempt("economy ResourceExchanges", |report| {
        compare_exchanges(frame, &saved.economy, links, tokens, report)
    });
    all_complete &= report.attempt("economy LogisticsEquipment", |report| {
        compare_logistics(frame, &saved.economy, links, tokens, report)
    });
    all_complete &= report.attempt("economy EquipmentAvailability", |report| {
        compare_availability(frame, links, tokens, report)
    });
    let owners = state_owners(saved);
    all_complete &= report.attempt("economy HubMotorization", |report| {
        compare_motorization(frame, &saved.economy, &owners, links, report)
    });
    all_complete &= report.attempt("economy DisruptedSupply", |report| {
        compare_disrupted(frame, &saved.economy, &owners, links, report)
    });
    all_complete &= report.attempt("economy ForeignHomebases", |report| {
        compare_foreign(frame, &saved.economy, &owners, links, report)
    });
    for (name, rows, reason) in [
        (
            "ProvinceSupply",
            complete::<tables::ProvinceSupply>(frame).map(<[_]>::len),
            "province supply rows are runtime simulation caches; the save has no established direct representation of controller and capital-country indices, supply-node and naval-base levels or flags; authored map levels and UI supply are not substituted",
        ),
        (
            "ResourceDefinitions",
            complete::<tables::ResourceDefinitions>(frame).map(<[_]>::len),
            "resource definitions are a native content database; the save does not directly certify numeric resource/token IDs, active flags or factory-cost operands",
        ),
    ] {
        all_complete &= report.attempt(&format!("economy {name}"), |report| {
            let rows = rows?;
            report.compared(name, 0);
            report.limitation(
                reason,
                format!("{name}: {rows} decoded rows, zero save comparisons"),
            );
            Ok(())
        });
    }
    report.limitation("economy save country tags compare resolved identity and cannot certify equivalent raw country-link aliases", "CountryFuel, CountryFuelConsumers, CountryExperience, LogisticsEquipment, ResourceExchanges, PurchaseContracts, HubMotorization, DisruptedSupply, ForeignHomebases");
    if all_complete {
        Ok(())
    } else {
        Err(invalid("one or more economy table comparisons failed"))
    }
}

fn compare_experience(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut actual = BTreeMap::new();
    for row in complete::<tables::CountryExperience>(frame)? {
        let tag = required_country_tag(row.country, links)?;
        if actual.insert(tag, row).is_some() {
            return Err(invalid("duplicate resolved country in experience table"));
        }
    }
    let mut count = 0;
    for (tag, country) in report.canonical_countries(&saved.countries) {
        let label = format!("{}.experience", String::from_utf8_lossy(tag));
        let Some(actual) = actual.remove(tag.as_slice()) else {
            report.difference(label, "absent", "saved country present");
            continue;
        };
        let Some(expected) = &country.experience else {
            report.difference(label, "present", "experience_status absent");
            continue;
        };
        count += 1;
        for (name, actual, expected) in [
            ("army_raw", actual.army_raw, expected.army_raw),
            (
                "army_daily_raw",
                actual.army_daily_raw,
                expected.army_daily_raw,
            ),
            (
                "army_daily_training_raw",
                actual.army_daily_training_raw,
                expected.army_daily_training_raw,
            ),
            ("navy_raw", actual.navy_raw, expected.navy_raw),
            (
                "navy_daily_raw",
                actual.navy_daily_raw,
                expected.navy_daily_raw,
            ),
            (
                "navy_daily_training_raw",
                actual.navy_daily_training_raw,
                expected.navy_daily_training_raw,
            ),
            ("air_raw", actual.air_raw, expected.air_raw),
            (
                "air_daily_raw",
                actual.air_daily_raw,
                expected.air_daily_raw,
            ),
        ] {
            equal(
                report,
                format!("{label}.{name}"),
                actual,
                expected.unwrap_or(0),
            );
        }
        equal(
            report,
            format!("{label}.armies_for_training_raw"),
            actual.armies_for_training_raw,
            expected.armies_for_training_raw,
        );
    }
    for tag in actual.keys() {
        report.difference(
            format!("{}.experience", String::from_utf8_lossy(tag)),
            "present",
            "country absent",
        );
    }
    report.compared("CountryExperience", count);
    report.limitation("all nine experience scalars compare exact signed /32768 values; native i64::MIN has malformed text serialization and is refused; num_armies_for_training is the fractional training divisor, not an integer count of exercising units", "CountryExperience");
    Ok(())
}

type ResourceField = (
    &'static str,
    fn(&CountryResourceRow) -> i64,
    fn(&economy::ResourcePools) -> &economy::ResourcePool,
);

const RESOURCE_FIELDS: [ResourceField; 9] = [
    ("produced", |row| row.produced, |pools| &pools.produced),
    (
        "adjustment",
        |row| row.adjustment,
        |pools| &pools.transfer_overlord_subject,
    ),
    ("imported", |row| row.imported, |pools| &pools.imported),
    ("used", |row| row.used, |pools| &pools.to_use[0]),
    (
        "special_total - used",
        |row| row.special_total.wrapping_sub(row.used),
        |pools| &pools.to_use[1],
    ),
    (
        "production_demand",
        |row| row.production_demand,
        |pools| &pools.to_use[2],
    ),
    ("to_export", |row| row.to_export, |pools| &pools.to_export),
    (
        "base_export",
        |row| row.base_export,
        |pools| &pools.base_export,
    ),
    ("exported", |row| row.exported, |pools| &pools.exported),
];

const AMBIGUOUS_RESOURCE_JOIN: &str = "a resource name declared more than once (loader appends each declaration) repeats in the saved pools, and the pool writer omits zero amounts, so a pool with fewer occurrences than declarations cannot attribute its amounts to declarations; its nonzero amounts are compared in index order instead";

fn compare_resources(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut definitions = BTreeMap::new();
    for row in complete::<tables::ResourceDefinitions>(frame)? {
        if definitions.insert(row.id, row.token).is_some() {
            return Err(invalid("duplicate resource definition id"));
        }
    }
    let mut spelled = BTreeMap::<&[u8], Vec<u32>>::new();
    let mut unspelled = BTreeMap::new();
    for (&id, &token) in &definitions {
        match tokens.get(&token) {
            Some(name) => spelled.entry(*name).or_default().push(id),
            None => {
                unspelled.insert(id, token);
            }
        }
    }
    let label = |tag: &[u8], id: u32| {
        let tag = String::from_utf8_lossy(tag);
        match tokens.get(&definitions[&id]) {
            Some(name) if spelled[name].len() > 1 => {
                format!("{tag}.resources[{} id={id}]", String::from_utf8_lossy(name))
            }
            Some(name) => format!("{tag}.resources[{}]", String::from_utf8_lossy(name)),
            None => format!("{tag}.resources token={}", definitions[&id]),
        }
    };
    let mut rows = BTreeMap::new();
    for row in complete::<tables::CountryResources>(frame)? {
        let tag = required_country_tag(row.country, links)?;
        if !definitions.contains_key(&row.resource) {
            return Err(invalid(format!(
                "country resource row {} references absent resource definition {}",
                String::from_utf8_lossy(tag),
                row.resource
            )));
        }
        if rows.insert((tag, row.resource), row).is_some() {
            return Err(invalid(format!(
                "two country resource rows resolve to {} and resource definition {}",
                String::from_utf8_lossy(tag),
                row.resource
            )));
        }
    }
    let countries = links
        .values()
        .map(|country| country.tag.as_slice())
        .collect::<std::collections::BTreeSet<_>>();
    for &tag in &countries {
        for &id in definitions.keys() {
            if !rows.contains_key(&(tag, id)) {
                report.difference(
                    label(tag, id),
                    "absent",
                    "one row per captured country and resource definition",
                );
            }
        }
    }
    let mut count = 0;
    for &tag in &countries {
        let pools = saved
            .countries
            .get(tag)
            .and_then(|country| country.pools.as_ref());
        for (&id, token) in &unspelled {
            if rows.contains_key(&(tag, id)) {
                report.limitation(
                    "resource name comparison lacks the captured lexical token spelling",
                    format!("{}.resources token={token}", String::from_utf8_lossy(tag)),
                );
            }
        }
        for (&name, ids) in &spelled {
            let Some(group) = ids
                .iter()
                .map(|&id| rows.get(&(tag, id)).copied())
                .collect::<Option<Vec<_>>>()
            else {
                continue;
            };
            let Some(pools) = pools else {
                for &id in ids {
                    report.difference(label(tag, id), "present", "save resources object absent");
                }
                continue;
            };
            count += ids.len();
            compare_resource_name(report, tag, name, ids, &group, pools, &label);
        }
    }
    for (tag, country) in report.canonical_countries(&saved.countries) {
        let Some(pools) = &country.pools else {
            continue;
        };
        let captured = countries.contains(tag.as_slice());
        let mut unmatched = std::collections::BTreeSet::new();
        for (_, _, pool) in RESOURCE_FIELDS {
            for (name, _) in pool(pools) {
                if !captured || !spelled.contains_key(name.as_slice()) {
                    unmatched.insert(name.as_slice());
                }
            }
        }
        for name in unmatched {
            let subject = format!(
                "{}.resources[{}]",
                String::from_utf8_lossy(tag),
                String::from_utf8_lossy(name)
            );
            if captured && !unspelled.is_empty() {
                report.limitation(
                    "saved resource name matches no spelled resource definition while some definitions lack the captured lexical token spelling",
                    subject,
                );
            } else {
                report.difference(subject, "absent", "present");
            }
        }
    }
    report.compared("CountryResources", count);
    Ok(())
}

fn compare_resource_name(
    report: &mut Report,
    tag: &[u8],
    name: &[u8],
    ids: &[u32],
    rows: &[&CountryResourceRow],
    pools: &economy::ResourcePools,
    label: &impl Fn(&[u8], u32) -> String,
) {
    let mut ambiguous = Vec::new();
    for (field, value, pool) in RESOURCE_FIELDS {
        let saved = pool(pools)
            .iter()
            .filter(|(key, _)| key.as_slice() == name)
            .map(|(_, amount)| amount.raw)
            .collect::<Vec<_>>();
        let recorded = rows.iter().map(|row| value(row)).collect::<Vec<_>>();
        if saved.len() == ids.len() {
            for ((&id, recorded), saved) in ids.iter().zip(recorded).zip(saved) {
                equal(
                    report,
                    format!("{}.{field}", label(tag, id)),
                    recorded,
                    saved,
                );
            }
        } else if let ([id], []) = (ids, saved.as_slice()) {
            equal(
                report,
                format!("{}.{field}", label(tag, *id)),
                recorded[0],
                0,
            );
        } else {
            let group = format!(
                "{}.resources[{}].{field}",
                String::from_utf8_lossy(tag),
                String::from_utf8_lossy(name)
            );
            if saved.len() > ids.len() {
                report.difference(
                    format!("{group} ({} definitions)", ids.len()),
                    recorded,
                    format!("{} saved occurrences {saved:?}", saved.len()),
                );
                continue;
            }
            ambiguous.push(format!("{field} {}/{}", saved.len(), ids.len()));
            let nonzero = recorded
                .into_iter()
                .filter(|&amount| amount != 0)
                .collect::<Vec<_>>();
            equal(
                report,
                format!("{group} nonzero in index order"),
                nonzero,
                saved,
            );
        }
    }
    if !ambiguous.is_empty() {
        report.limitation(
            AMBIGUOUS_RESOURCE_JOIN,
            format!(
                "{}.resources[{}] ids {ids:?}: {} (saved occurrences/definitions)",
                String::from_utf8_lossy(tag),
                String::from_utf8_lossy(name),
                ambiguous.join(", ")
            ),
        );
    }
}

fn compare_exchanges(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut resources = BTreeMap::new();
    for row in complete::<tables::ResourceDefinitions>(frame)? {
        if resources.insert(row.id, row.token).is_some() {
            return Err(invalid("duplicate resource definition id"));
        }
    }
    let mut actual = BTreeMap::new();
    for row in complete::<tables::ResourceExchanges>(frame)? {
        if row.id == 0 || actual.insert(row.id, row).is_some() {
            return Err(invalid("null or duplicate full resource exchange handle"));
        }
    }
    let mut count = 0;
    let mut saved_ids = std::collections::BTreeSet::new();
    for (tag, country) in report.canonical_countries(&saved.countries) {
        let Some(exports) = &country.exports else {
            report.difference(
                format!("{}.resources", String::from_utf8_lossy(tag)),
                "captured resource census",
                "save resources object absent",
            );
            continue;
        };
        for expected in exports {
            if !saved_ids.insert(expected.id) {
                return Err(invalid(
                    "duplicate full resource exchange handle across saved countries",
                ));
            }
            let label = format!(
                "resource exchange type={} id={}",
                expected.id as u32,
                expected.id >> 32
            );
            let Some(actual) = actual.remove(&expected.id) else {
                report.difference(label, "absent", "present");
                continue;
            };
            count += 1;
            equal(
                report,
                format!("{label}.exporter"),
                required_country_tag(actual.exporter, links)?,
                tag.as_slice(),
            );
            equal(
                report,
                format!("{label}.importer"),
                Some(required_country_tag(actual.importer, links)?),
                expected.receiver.as_deref(),
            );
            let resource_token = resources
                .get(&actual.resource)
                .copied()
                .ok_or_else(|| invalid("exchange references absent resource definition"))?;
            if let Some(expected) = expected.resource.as_deref() {
                if let Some(resource) = tokens.get(&resource_token) {
                    compare_text(report, &format!("{label}.resource"), resource, expected);
                } else {
                    report.limitation(
                        "resource name comparison lacks the captured lexical token spelling",
                        format!("{label}.resource token={resource_token}"),
                    );
                }
            } else {
                report.difference(format!("{label}.resource"), "present", "absent");
            }
            for (name, actual, expected) in [
                ("efficiency_a", actual.efficiency_a, expected.efficiency.raw),
                (
                    "efficiency_b",
                    actual.efficiency_b,
                    expected.efficiency_due_to_lost_convoys.raw,
                ),
                ("delivered", actual.delivered, expected.delivered.raw),
            ] {
                equal(report, format!("{label}.{name}"), actual, expected);
            }
            equal(
                report,
                format!("{label}.required_factories"),
                actual.required_factories,
                expected.required_cic,
            );
            equal(
                report,
                format!("{label}.assigned_factories"),
                actual.assigned_factories,
                expected.lended_cic,
            );
            for (name, actual, expected) in [
                (
                    "convoys_assigned",
                    actual.convoys_assigned,
                    expected.convoys.assigned,
                ),
                (
                    "convoys_required",
                    actual.convoys_required,
                    expected.convoys.required,
                ),
            ] {
                equal(report, format!("{label}.{name}"), actual, expected);
            }
        }
    }
    for id in actual.keys() {
        report.difference(format!("resource exchange {id:#018x}"), "present", "absent");
    }
    report.compared("ResourceExchanges", count);
    report.limitation("resource exchange no_trade_influence/no_resources bytes and directional native vector ordinals are not directly serialized", "ResourceExchanges");
    report.limitation("save resource names and country tags cannot certify equivalent raw numeric token/resource identities or country-link alias bits", "ResourceExchanges");
    Ok(())
}

const STATELESS_SUPPLY: &str = "the supply writer saves a country's supply block only while the country owns a state, so the live supply rows of a country that owns none have no save counterpart";

fn state_owners(saved: &Save) -> BTreeSet<&[u8]> {
    saved
        .states
        .values()
        .filter_map(|state| state.owner.as_deref())
        .collect()
}

fn unsaved_supply(
    systems: &BTreeMap<Vec<u8>, economy::Supply>,
    owners: &BTreeSet<&[u8]>,
    tag: &[u8],
) -> bool {
    !systems.contains_key(tag) && !owners.contains(tag)
}

fn compare_motorization(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    owners: &BTreeSet<&[u8]>,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let motorization = complete::<tables::HubMotorization>(frame)?;
    let Some(systems) = &saved.supply else {
        report.difference(
            "HubMotorization",
            motorization.len(),
            "save supply root absent",
        );
        report.compared("HubMotorization", 0);
        return Ok(());
    };
    let mut actual_settings = BTreeMap::new();
    for row in motorization {
        let owner = required_country_tag(row.owner, links)?;
        required_country_tag(row.actor, links)?;
        if actual_settings
            .insert((owner, row.node_index, row.map_entry_index), row)
            .is_some()
        {
            return Err(invalid("duplicate motorization source position"));
        }
    }
    let mut setting_count = 0;
    for (tag, supply) in systems {
        let country = String::from_utf8_lossy(tag);
        for expected in &supply.motorization {
            let label = format!(
                "{country}.motorization[{}/{}]",
                expected.node_index, expected.map_entry_index
            );
            let Some(actual) = actual_settings.remove(&(
                tag.as_slice(),
                expected.node_index,
                expected.map_entry_index,
            )) else {
                report.difference(label, "absent", "present");
                continue;
            };
            setting_count += 1;
            equal(
                report,
                format!("{label}.province"),
                actual.province,
                expected.province,
            );
            equal(
                report,
                format!("{label}.node_type"),
                actual.node_type,
                expected.node_type,
            );
            equal(
                report,
                format!("{label}.actor"),
                required_country_tag(actual.actor, links)?,
                expected.actor.as_slice(),
            );
            equal(
                report,
                format!("{label}.level"),
                actual.level,
                expected.level,
            );
        }
    }
    for ((tag, node, entry), actual) in &actual_settings {
        let label = format!(
            "{}.motorization[{node}/{entry}]",
            String::from_utf8_lossy(tag)
        );
        if unsaved_supply(systems, owners, tag) {
            report.limitation(STATELESS_SUPPLY, label);
            continue;
        }
        report.difference(label, *actual, "absent");
    }
    report.compared("HubMotorization", setting_count);
    report.limitation("hub rows capture explicit actor settings, not derived effective motorization or disabled-for-allies; save country tags cannot certify equivalent raw actor alias bits", "HubMotorization");
    Ok(())
}

fn compare_disrupted(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    owners: &BTreeSet<&[u8]>,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let disrupted = complete::<tables::DisruptedSupply>(frame)?;
    let Some(systems) = &saved.supply else {
        report.difference(
            "DisruptedSupply",
            disrupted.len(),
            "save supply root absent",
        );
        report.compared("DisruptedSupply", 0);
        return Ok(());
    };
    let mut actual_disrupted = BTreeMap::new();
    for row in disrupted {
        let country = required_country_tag(row.country, links)?;
        if actual_disrupted
            .insert((country, row.province, row.node_type), row)
            .is_some()
        {
            return Err(invalid("duplicate full disrupted supply key"));
        }
    }
    let mut disrupted_count = 0;
    for (tag, supply) in systems {
        let country = String::from_utf8_lossy(tag);
        let mut saved_keys = std::collections::BTreeSet::new();
        for expected in &supply.disrupted {
            let key = (
                tag.as_slice(),
                expected.province as u32,
                expected.node_type as u32,
            );
            if !saved_keys.insert(key) {
                return Err(invalid("duplicate full disrupted supply key in save"));
            }
            let label = format!(
                "{country}.disrupted_supply[{}/{}]",
                expected.province, expected.node_type
            );
            let Some(actual) = actual_disrupted.remove(&key) else {
                report.difference(label, "absent", "present");
                continue;
            };
            disrupted_count += 1;
            equal(
                report,
                format!("{label}.value"),
                actual.value,
                expected.value.raw,
            );
        }
    }
    for (tag, province, node_type) in actual_disrupted.keys() {
        let label = format!(
            "{}.disrupted_supply[{province}/{node_type}]",
            String::from_utf8_lossy(tag)
        );
        if unsaved_supply(systems, owners, tag) {
            report.limitation(STATELESS_SUPPLY, label);
            continue;
        }
        report.difference(label, "present", "absent");
    }
    report.compared("DisruptedSupply", disrupted_count);
    Ok(())
}

fn compare_foreign(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    owners: &BTreeSet<&[u8]>,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let foreign = complete::<tables::ForeignHomebases>(frame)?;
    let Some(systems) = &saved.supply else {
        report.difference("ForeignHomebases", foreign.len(), "save supply root absent");
        report.compared("ForeignHomebases", 0);
        return Ok(());
    };
    let mut actual_foreign = BTreeMap::new();
    for row in foreign {
        let country = required_country_tag(row.country, links)?;
        if actual_foreign.insert((country, row.ordinal), row).is_some() {
            return Err(invalid("duplicate foreign homebase source position"));
        }
    }
    let mut foreign_count = 0;
    for (tag, supply) in systems {
        let country = String::from_utf8_lossy(tag);
        for expected in &supply.foreign_homebases {
            let label = format!("{country}.foreign_homebase[{}]", expected.ordinal);
            let Some(actual) = actual_foreign.remove(&(tag.as_slice(), expected.ordinal)) else {
                report.difference(label, "absent", "present");
                continue;
            };
            foreign_count += 1;
            equal(
                report,
                format!("{label}.province"),
                actual.province,
                expected.province,
            );
            equal(
                report,
                format!("{label}.inner_province"),
                actual.province,
                expected.inner_province,
            );
            equal(
                report,
                format!("{label}.base"),
                actual.base,
                u8::from(expected.base),
            );
            compare_text(
                report,
                &format!("{label}.source (save add)"),
                &actual.source,
                &expected.source,
            );
            for (name, actual, expected) in [
                ("supply", actual.supply, expected.supply.raw),
                ("start", actual.start, expected.start.raw),
                ("penalty", actual.penalty, expected.penalty.raw),
                ("duration", actual.duration, expected.duration.raw),
                ("hours", actual.hours, expected.hours.raw),
                ("decay", actual.decay, expected.decay.raw),
            ] {
                equal(report, format!("{label}.{name}"), actual, expected);
            }
        }
    }
    for (tag, ordinal) in actual_foreign.keys() {
        let label = format!(
            "{}.foreign_homebase[{ordinal}]",
            String::from_utf8_lossy(tag)
        );
        if unsaved_supply(systems, owners, tag) {
            report.limitation(STATELESS_SUPPLY, label);
            continue;
        }
        report.difference(label, "present", "absent");
    }
    report.compared("ForeignHomebases", foreign_count);
    report.limitation("foreign homebase serializer omits added_penalty; source is serialized under add and compares through its first NUL; the other captured fields compare literally, including native array order and duplicate provinces", "ForeignHomebases");
    Ok(())
}

fn compare_fuel(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut actual = BTreeMap::new();
    for row in complete::<tables::CountryFuel>(frame)? {
        let tag = required_country_tag(row.country, links)?;
        if actual.insert(tag, row).is_some() {
            return Err(invalid("duplicate resolved country in fuel table"));
        }
    }
    let mut count = 0;
    for (tag, country) in report.canonical_countries(&saved.countries) {
        let label = format!("{}.fuel", String::from_utf8_lossy(tag));
        let Some(actual) = actual.remove(tag.as_slice()) else {
            report.difference(label, "absent", "saved country present");
            continue;
        };
        let Some(expected) = &country.fuel else {
            report.difference(label, "present", "fuel_status absent");
            continue;
        };
        count += 1;
        for (name, actual, expected) in [
            ("current_raw", actual.current_raw, expected.current.raw()?),
            ("maximum_raw", actual.maximum_raw, expected.maximum.raw()?),
            (
                "lend_lease_gain_raw",
                actual.lend_lease_gain_raw,
                expected.lend_lease_gain.raw()?,
            ),
        ] {
            equal(report, format!("{label}.{name}"), actual, expected);
        }
        let mut sums = [0_i128; 6];
        for entry in expected.history.iter().filter(|entry| entry.index != -1) {
            let values = [
                entry.gain.raw,
                entry.consumed.raw()?,
                entry.other.raw()?,
                entry.received[0].raw,
                entry.received[1].raw,
                entry.received[2].raw,
            ];
            for (sum, value) in sums.iter_mut().zip(values) {
                *sum += i128::from(value);
            }
        }
        for ((name, actual), expected) in [
            ("ring_gain_raw", actual.ring_gain_raw),
            ("ring_consumed_raw", actual.ring_consumed_raw),
            ("ring_other_raw", actual.ring_other_raw),
            ("ring_received_0_raw", actual.ring_received_0_raw),
            ("ring_received_1_raw", actual.ring_received_1_raw),
            ("ring_received_2_raw", actual.ring_received_2_raw),
        ]
        .into_iter()
        .zip(sums)
        {
            equal(
                report,
                format!("{label}.{name}"),
                i128::from(actual),
                expected,
            );
        }
        report_fuel_award_witness(actual, report);
    }
    for tag in actual.keys() {
        report.difference(
            format!("{}.fuel", String::from_utf8_lossy(tag)),
            "present",
            "country absent",
        );
    }
    report.compared("CountryFuel", count);
    report.limitation(
        "fuel quantities compare exact /32768 bits through the injective native five-decimal formatter; native i64::MIN has malformed text serialization and is refused",
        "CountryFuel",
    );
    report.limitation(
        "the per-hour fuel history ring entries are not recorded, only the exact sums of the 24 ring slots, so a sum difference cannot be attributed to an hour",
        "CountryFuel",
    );
    report.limitation(
        "the pending fuel history entry (saved index=-1) of the hour in progress is not recorded",
        "CountryFuel",
    );
    Ok(())
}

fn report_fuel_award_witness(row: &replay_data::rows::CountryFuelRow, report: &mut Report) {
    let reason = match &row.award_day {
        replay_data::rows::Recorded::Value(_) => {
            "applied fuel updates are recorded as day sums; their per-update source witness, which only the save comparison read, is not recorded"
        }
        replay_data::rows::Recorded::NotRecorded => {
            "applied fuel source and recipient history not recorded"
        }
    };
    report.limitation(reason, "CountryFuel");
}

fn compare_fuel_consumers(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let mut actual = BTreeMap::new();
    for row in complete::<tables::CountryFuelConsumers>(frame)? {
        let tag = required_country_tag(row.country, links)?;
        if actual.insert((tag, row.index), row).is_some() {
            return Err(invalid("duplicate resolved fuel consumer"));
        }
    }
    let mut count = 0;
    for (tag, country) in report.canonical_countries(&saved.countries) {
        let Some(fuel) = &country.fuel else {
            continue;
        };
        for expected in &fuel.consumers {
            let label = format!(
                "{}.fuel_consumer[{}]",
                String::from_utf8_lossy(tag),
                expected.index
            );
            let Some(actual) = actual.remove(&(tag.as_slice(), expected.index)) else {
                report.difference(label, "absent", "saved consumer present");
                continue;
            };
            count += 1;
            equal(
                report,
                format!("{label}.priority"),
                actual.priority,
                expected.priority,
            );
            for (name, actual, expected) in [
                (
                    "requested_raw",
                    actual.requested_raw,
                    expected.requested.raw,
                ),
                ("received_raw", actual.received_raw, expected.received.raw),
            ] {
                equal(report, format!("{label}.{name}"), actual, expected);
            }
        }
    }
    for (tag, index) in actual.keys() {
        report.difference(
            format!("{}.fuel_consumer[{index}]", String::from_utf8_lossy(tag)),
            "present",
            "absent",
        );
    }
    report.compared("CountryFuelConsumers", count);
    Ok(())
}

fn compare_availability(
    frame: &DecodedFrame,
    links: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    use replay_data::rows::{EquipmentAvailabilityRow, Recorded};
    let mut held: BTreeMap<(u32, u32), &EquipmentAvailabilityRow> = BTreeMap::new();
    for row in complete::<tables::EquipmentAvailability>(frame)? {
        required_country_tag(row.country, links)?;
        if held.insert((row.country, row.archetype), row).is_some() {
            return Err(invalid("equipment availability holds one archetype of a country twice"));
        }
    }
    let mut count = 0;
    for row in complete::<tables::LogisticsEquipment>(frame)? {
        let tag = required_country_tag(row.country, links)?;
        let archetype = tokens.get(&row.token).map_or_else(
            || row.archetype.to_string(),
            |token| String::from_utf8_lossy(token).into_owned(),
        );
        let label = format!("{}.equipment_availability[{archetype}]", String::from_utf8_lossy(tag));
        let recorded = held.get(&(row.country, row.archetype)).copied();
        if let Some(recorded) = recorded {
            equal(report, format!("{label}.token"), recorded.token, row.token);
        }
        let Recorded::Value(Some(available)) = row.available_raw else {
            report.limitation("the game's available operand was not retained for this archetype at this read", label);
            continue;
        };
        match recorded.map(|row| row.state) {
            Some(EquipmentAvailabilityRow::UNDECIDED) => report.limitation(
                "the country's convoy pool cache was stale at the read, so whether its convoys are available was not decided",
                label,
            ),
            state => equal(report, format!("{label}.available"), state == Some(EquipmentAvailabilityRow::AVAILABLE), available > 0),
        }
        count += 1;
    }
    report.compared("EquipmentAvailability", count);
    report.limitation(
        "the save holds no available stockpile, and no logistics history for AI-controlled countries; availability is compared with the available operand the game computed in the same daily pass (LogisticsEquipment.available_raw), which it computes only for countries outside AI control",
        "EquipmentAvailability",
    );
    Ok(())
}

const LOGISTICS_STOCK_SERIES: u32 = 15;
const LOGISTICS_BALANCE_SERIES: u32 = 16;
const LOGISTICS_DAILY_RECORDS: i32 = 30;

fn compare_logistics(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    tokens: &TokenNames<'_>,
    report: &mut Report,
) -> io::Result<()> {
    let mut actual: BTreeMap<&[u8], Vec<&replay_data::rows::LogisticsEquipmentRow>> =
        BTreeMap::new();
    for row in complete::<tables::LogisticsEquipment>(frame)? {
        let tag = required_country_tag(row.country, links)?;
        actual.entry(tag).or_default().push(row);
    }
    for rows in actual.values_mut() {
        rows.sort_by_key(|row| row.archetype);
        if rows
            .iter()
            .zip(0..)
            .any(|(row, index)| row.archetype != index)
        {
            return Err(invalid(
                "logistics rows of a country are not every archetype index from zero",
            ));
        }
    }
    let mut count = 0;
    for (tag, country) in report.canonical_countries(&saved.countries) {
        let name = String::from_utf8_lossy(tag);
        let history = match &country.logistics {
            Some(economy::Logistics::History(history)) => Some(history),
            Some(economy::Logistics::Empty) | None => None,
        };
        let (history, rows) = match (history, actual.remove(tag.as_slice())) {
            (None, None) => continue,
            (Some(_), None) => {
                report.difference(
                    format!("{name}.logistics"),
                    "no rows",
                    "saved history (not AI-controlled)",
                );
                continue;
            }
            (None, Some(_)) => {
                report.difference(
                    format!("{name}.logistics"),
                    "rows",
                    "no saved history (AI-controlled)",
                );
                continue;
            }
            (Some(history), Some(rows)) => (history, rows),
        };
        let fields = rows.len();
        let mut records = [None, None];
        for (record, series) in records
            .iter_mut()
            .zip([LOGISTICS_STOCK_SERIES, LOGISTICS_BALANCE_SERIES])
        {
            let label = format!("{name}.logistics.series[{series}]");
            let Some(window) = history.get(&series).map(|history| &history.windows[0]) else {
                report.difference(label, "read", "series absent");
                continue;
            };
            equal(
                report,
                format!("{label}.max_elements"),
                window.max_elements,
                LOGISTICS_DAILY_RECORDS,
            );
            let slot = usize::try_from(window.offset)
                .map_err(|_| invalid("saved logistics offset is negative"))?;
            match window.record(slot, fields) {
                Ok(values) => *record = Some(values),
                Err(error) => {
                    report.difference(
                        format!("{label}.data"),
                        format!("{fields} archetypes"),
                        error.to_string(),
                    );
                }
            }
        }
        let [Some(stock), Some(balance)] = records else {
            continue;
        };
        for (row, (stock, balance)) in rows.iter().zip(stock.iter().zip(&balance)) {
            let archetype = tokens.get(&row.token).map_or_else(
                || row.archetype.to_string(),
                |token| String::from_utf8_lossy(token).into_owned(),
            );
            let label = format!("{name}.logistics[{archetype}]");
            equal(report, format!("{label}.stock_raw"), row.stock_raw, *stock);
            equal(
                report,
                format!("{label}.balance_raw"),
                row.balance_raw,
                *balance,
            );
            if matches!(row.available_raw, replay_data::rows::Recorded::Value(None)) {
                report.limitation("available_raw is unsaved and no matching native write operand is retained at this read", format!("{label}.available_raw"));
            }
            count += 1;
        }
    }
    for tag in actual.keys() {
        report.difference(
            format!("{}.logistics", String::from_utf8_lossy(tag)),
            "rows",
            "country absent",
        );
    }
    report.compared("LogisticsEquipment", count);
    report.limitation(
        "historical available_raw is a temporary operand at history writes, not a loop-history field; the serializer writes only 19 histories and never this operand. Current saved convoy/supply state cannot replace it. Validate it independently at matched native writes; all saved stock15/balance16 differences remain fatal",
        "LogisticsEquipment.available_raw",
    );
    report.limitation(
        "the save does not name equipment archetypes: rows compare by record index, and the recorded archetype token has no save counterpart",
        "LogisticsEquipment",
    );
    report.limitation(
        "only the current daily record of the stock and balance series is recorded; the save's other daily records, its twelve- and seven-record windows and its other 17 series are not compared",
        "LogisticsEquipment",
    );
    Ok(())
}

fn compare_purchases(
    frame: &DecodedFrame,
    saved: &economy::Pack,
    links: &BTreeMap<u32, &CountryRow>,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::PurchaseContracts>(frame)?;
    let Some(expected) = &saved.purchases else {
        report.difference("purchase contracts", rows.len(), "equipment_market absent");
        report.compared("PurchaseContracts", 0);
        return Ok(());
    };
    let mut actual = BTreeMap::new();
    for row in rows {
        if row.id == 0 || actual.insert(row.id, row).is_some() {
            return Err(invalid("null or duplicate full purchase contract handle"));
        }
    }
    let mut count = 0;
    for (id, expected) in expected {
        let label = format!("purchase contract type={} id={}", *id as u32, *id >> 32);
        let Some(actual) = actual.remove(id) else {
            report.difference(label, "absent", "present");
            continue;
        };
        count += 1;
        equal(
            report,
            format!("{label}.seller"),
            required_country_tag(actual.seller, links)?,
            expected.seller.as_slice(),
        );
        equal(
            report,
            format!("{label}.buyer"),
            required_country_tag(actual.buyer, links)?,
            expected.buyer.as_slice(),
        );
        for (name, actual, expected) in [
            ("speed", actual.speed, expected.speed),
            ("route_days", actual.route_days, expected.route_days),
            (
                "completed_deliveries",
                actual.completed_deliveries,
                expected.completed_deliveries,
            ),
        ] {
            equal(report, format!("{label}.{name}"), actual, expected);
        }
        for (name, actual, expected) in [
            (
                "route_efficiency_sum_raw",
                actual.route_efficiency_sum_raw,
                expected.route_efficiency_sum.raw,
            ),
            (
                "factory_cic_progress_raw",
                actual.factory_cic_progress_raw,
                expected.factory_cic_progress.raw,
            ),
            (
                "equipment_transfer_progress_raw",
                actual.equipment_transfer_progress_raw,
                expected.equipment_transfer_progress.raw,
            ),
            (
                "collected_raw",
                actual.collected_raw,
                expected.collected.raw,
            ),
        ] {
            equal(report, format!("{label}.{name}"), actual, expected);
        }
    }
    for id in actual.keys() {
        report.difference(format!("purchase contract {id:#018x}"), "present", "absent");
    }
    report.compared("PurchaseContracts", count);
    report.limitation("purchase convoy assigned/total counters have no established direct save mapping; route efficiency is the native accumulated sum and route days remain separate", "PurchaseContracts");
    report.limitation("save country tags identify resolved countries but cannot certify equivalent raw country-link alias bits", "PurchaseContracts");
    Ok(())
}

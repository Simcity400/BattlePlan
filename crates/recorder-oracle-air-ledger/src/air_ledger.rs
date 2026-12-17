use super::{ContentRead, Report, complete, country_context, invalid};
use engine_air_history::air_loss_sites::FIELD_COUNT;
use content_reader_save::air::Pack;
use replay::campaign::recorded::Recorded as Recording;
use replay_data::{rows::TableId, rows::tables};
use replay_frame::frame::DecodedFrame;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

fn event_hour(frame: &DecodedFrame, game_hour: i32, label: &str) -> io::Result<()> {
    if game_hour > frame.hour {
        return Err(invalid(format!(
            "{label} event hour {game_hour} is after its supplying read"
        )));
    }
    Ok(())
}

const ORACLE_TABLES: [TableId; 4] = [
    TableId::Countries,
    TableId::CountryLinks,
    TableId::AirLossEvents,
    TableId::AirDailyRoster,
];

fn loss_only_ordinal(index: usize) -> bool {
    !matches!(index, 0|1|2|36..=39|41..=43|77..=80)
}

pub fn compare_air_losses(
    replay: &Recording,
    frame: &DecodedFrame,
    save: &Pack,
    regions: ContentRead<'_, content_reader_regions::regions::StrategicRegions>,
    report: &mut Report,
) -> io::Result<()> {
    let regions = regions.map_err(|error| {
        invalid(format!(
            "air ledger strategic-region content refused: {error}"
        ))
    })?;
    let mut check = DailyCheck::new(frame.hour)?;
    check.event_losses = replay.event_losses(frame.branch).collect();
    let mut blocks: Vec<_> = replay
        .index
        .iter()
        .filter(|block| {
            block.branch == frame.branch
                && block.first_hour <= frame.hour
                && block.last_hour >= check.start
        })
        .collect();
    blocks.sort_by_key(|block| block.first_hour);
    for block in blocks {
        replay.visit(
            &[block],
            &ORACLE_TABLES,
            |_, hour_frame| {
            if hour_frame.hour > frame.hour {
                return Ok(false);
            }
            let decoded = Ok::<&replay_frame::frame::DecodedFrame, std::io::Error>(hour_frame)?;
            if decoded.hour >= check.start {
                check.observe(decoded, regions)?;
            }
                Ok(true)
            },
            || Ok(()),
        )?;
    }
    check.finish(save, report)
}

struct DailyCheck {
    start: i32,
    midnight: i32,
    end: i32,
    next: i64,
    roster: BTreeMap<Vec<u8>, bool>,
    seen: BTreeSet<(i32, Vec<u8>)>,
    ids: BTreeSet<u64>,
    sums: BTreeMap<(Vec<u8>, u32, u32), [i64; FIELD_COUNT]>,
    event_losses: Vec<(i32, i32)>,
}
impl DailyCheck {
    fn new(end: i32) -> io::Result<Self> {
        let midnight = end
            .checked_sub(end.rem_euclid(24))
            .ok_or_else(|| invalid("air daily oracle midnight underflow"))?;
        let start = midnight
            .checked_sub(24)
            .ok_or_else(|| invalid("air daily oracle hour underflow"))?;
        Ok(Self {
            start,
            midnight,
            end,
            next: i64::from(start),
            roster: BTreeMap::new(),
            seen: BTreeSet::new(),
            ids: BTreeSet::new(),
            sums: BTreeMap::new(),
            event_losses: Vec::new(),
        })
    }
    fn observe(
        &mut self,
        frame: &DecodedFrame,
        regions: &content_reader_regions::regions::StrategicRegions,
    ) -> io::Result<()> {
        if i64::from(frame.hour) != self.next {
            return Err(invalid("air daily oracle missing or repeated hour"));
        }
        self.next += 1;
        let countries = country_context(frame)?;
        if frame.hour == self.start || frame.hour == self.midnight {
            let roster = complete::<tables::AirDailyRoster>(frame)?;
            let mut witnessed = BTreeSet::new();
            for row in roster {
                let country = countries
                    .links
                    .get(&row.country)
                    .ok_or_else(|| invalid("air daily roster country has no CountryLink"))?;
                let tag = country.tag.clone();
                if !witnessed.insert(tag.clone()) {
                    return Err(invalid("air daily roster country repeated"));
                }
                self.seen.insert((frame.hour, tag.clone()));
                self.roster
                    .entry(tag)
                    .and_modify(|eligible| *eligible &= row.eligible)
                    .or_insert(row.eligible);
            }
            for country in complete::<tables::Countries>(frame)? {
                if !witnessed.contains(&country.tag) {
                    return Err(invalid("air daily roster lacks country witness"));
                }
            }
        }
        if let Some(&(after, lost)) = self
            .event_losses
            .iter()
            .find(|&&(_, lost)| lost == frame.hour)
        {
            return Err(invalid(format!(
                "the air day window includes a recorded event loss between the reads of hours {after} and {lost}: the recorder was detached for part of it, so its air losses are incomplete"
            )));
        }
        for row in complete::<tables::AirLossEvents>(frame)? {
            event_hour(frame, row.game_hour, "AirLossEvents")?;
            if !self.ids.insert(row.id) {
                return Err(invalid("AirLossEvents has a duplicate event id"));
            }
            if !regions.regions.contains_key(&row.region) {
                return Err(invalid("AirLossEvents region absent from verified content"));
            }
            let country = countries
                .links
                .get(&row.country)
                .ok_or_else(|| invalid("AirLossEvents country has no CountryLink"))?;
            if row
                .opponent
                .is_some_and(|tag| !countries.links.contains_key(&tag))
            {
                return Err(invalid("AirLossEvents opponent has no CountryLink"));
            }
            if row.game_hour < self.start {
                continue;
            }
            let sums = self
                .sums
                .entry((country.tag.clone(), row.region, row.daily_slot))
                .or_insert([0; FIELD_COUNT]);
            for index in [row.family_base, row.family_base + row.native_cause] {
                sums[index as usize] = sums[index as usize]
                    .checked_add(row.amount_raw)
                    .ok_or_else(|| invalid("air daily oracle event sum overflow"))?;
            }
        }
        Ok(())
    }
    fn finish(mut self, save: &Pack, report: &mut Report) -> io::Result<()> {
        if !save.daily_errors.is_empty() {
            return Err(invalid(format!(
                "AirDailySaveMalformed: {}",
                save.daily_errors.join("; ")
            )));
        }
        if self.next != i64::from(self.end) + 1 {
            return Err(invalid(
                "air daily oracle lacks complete two-midnight coverage",
            ));
        }
        let data_tags: BTreeSet<_> = self
            .sums
            .keys()
            .map(|(tag, _, _)| tag.clone())
            .chain(save.daily_statistics.iter().map(|row| row.country.clone()))
            .collect();
        for tag in &data_tags {
            self.roster.entry(tag.clone()).or_insert(false);
        }
        for (tag, eligible) in &mut self.roster {
            *eligible &= self.seen.contains(&(self.start, tag.clone()))
                && self.seen.contains(&(self.midnight, tag.clone()));
            if !*eligible && data_tags.contains(tag) {
                report.limitation("AirDailyCountryOutsideRoster: the country did not advance at both recorded midnights; the saved slots may include events before the covered window",
                    String::from_utf8_lossy(tag).into_owned());
            }
        }
        let mut saved_keys = BTreeSet::new();
        let mut compared = 0;
        for row in &save.daily_statistics {
            if !saved_keys.insert((row.country.clone(), row.region)) {
                return Err(invalid("air daily save has duplicate country/region"));
            }
            if self.roster.get(&row.country) != Some(&true) {
                continue;
            }
            let capacity = engine_air_history::cloop_history::DAILY_WINDOW_CAPACITY;
            let previous_slot = (row.current_slot + capacity - 1) % capacity;
            for (current, slot, fields) in [
                (false, previous_slot, &row.previous_fields),
                (true, row.current_slot, &row.current_fields),
            ] {
                let sums = self
                    .sums
                    .remove(&(row.country.clone(), row.region, slot))
                    .unwrap_or([0; FIELD_COUNT]);
                for (index, (sum, saved)) in sums.iter().zip(fields).enumerate() {
                    if !loss_only_ordinal(index) {
                        continue;
                    }
                    if sum != saved {
                        report.difference(
                            format!(
                                "AirLossEvents {} region {} {} slot field {index}",
                                String::from_utf8_lossy(&row.country),
                                row.region,
                                if current { "current" } else { "previous" }
                            ),
                            *sum,
                            *saved,
                        );
                    }
                    compared += 1;
                }
            }
        }
        for row in &save.statistics {
            if self.roster.get(&row.country) == Some(&true)
                && !saved_keys.contains(&(row.country.clone(), row.region))
            {
                report.difference(
                    format!(
                        "AirLossEvents {} region {} daily window",
                        String::from_utf8_lossy(&row.country),
                        row.region
                    ),
                    "native history present",
                    "saved daily window absent",
                );
            }
        }
        for ((tag, region, slot), sums) in self.sums {
            if self.roster.get(&tag) != Some(&true) {
                continue;
            }
            if saved_keys.contains(&(tag.clone(), region)) {
                continue;
            }
            for (index, amount) in sums.into_iter().enumerate() {
                if amount != 0 && loss_only_ordinal(index) {
                    report.difference(
                        format!(
                            "AirLossEvents {} region {region} daily slot {slot} field {index}",
                            String::from_utf8_lossy(&tag)
                        ),
                        amount,
                        "saved queue absent",
                    );
                }
            }
        }
        report.compared("AirLossEvents", compared);
        Ok(())
    }
}

pub fn compare_bombing_damage(
    frame: &DecodedFrame,
    buildings: ContentRead<'_, content_reader_key_names::buildings::Buildings>,
    report: &mut Report,
) -> io::Result<()> {
    let rows = complete::<tables::BuildingBombingDamage>(frame)?;
    let countries = country_context(frame)?;
    let buildings = buildings
        .map_err(|error| invalid(format!("air ledger building content refused: {error}")))?;
    let mut tokens = std::collections::BTreeMap::new();
    for row in complete::<tables::LexicalTokens>(frame)? {
        if tokens.insert(row.token, row.literal.as_slice()).is_some() {
            return Err(invalid("air ledger has an ambiguous lexical token"));
        }
    }
    let building_names: BTreeSet<_> = buildings
        .types
        .keys()
        .map(|name| name.as_bytes().to_ascii_lowercase())
        .collect();
    let states: BTreeSet<_> = complete::<tables::States>(frame)?
        .iter()
        .map(|row| row.id)
        .collect();
    let provinces: BTreeSet<_> = complete::<tables::Provinces>(frame)?
        .iter()
        .map(|row| row.id)
        .collect();
    let mut ids = BTreeSet::new();
    let mut null_victims = 0;
    for row in rows {
        if !ids.insert(row.id) {
            return Err(invalid("BuildingBombingDamage has a duplicate event id"));
        }
        event_hour(frame, row.game_hour, "BuildingBombingDamage")?;
        if row.amount_raw == 0 {
            return Err(invalid(
                "BuildingBombingDamage contains a zero applied health change",
            ));
        }
        null_victims += usize::from(row.victim == 0);
        for country in row
            .attacker
            .into_iter()
            .chain((row.victim != 0).then_some(row.victim))
        {
            if !countries.links.contains_key(&country) {
                return Err(invalid(format!(
                    "BuildingBombingDamage country {country} has no CountryLink"
                )));
            }
        }
        let name = tokens.get(&row.building_type).ok_or_else(|| {
            invalid(format!(
                "BuildingBombingDamage type token {} has no LexicalToken",
                row.building_type
            ))
        })?;
        if !building_names.contains(&name.to_ascii_lowercase()) {
            return Err(invalid(format!(
                "BuildingBombingDamage type {} is absent from verified building content",
                String::from_utf8_lossy(name)
            )));
        }
        let state_known = if row.state == 0 {
            row.province.is_some()
        } else {
            states.contains(&row.state)
        };
        if !state_known {
            return Err(invalid(format!(
                "BuildingBombingDamage state {} has no State row",
                row.state
            )));
        }
        if let Some(province) = row.province
            && !provinces.contains(&province)
        {
            return Err(invalid(format!(
                "BuildingBombingDamage province {province} has no Province row"
            )));
        }
    }
    report.compared("BuildingBombingDamage", rows.len());
    if null_victims != 0 {
        report.limitation(
            &format!("BuildingBombingNullVictim: {null_victims} applied damage events retain native victim 0, the reserved null country. Their amounts remain recorded without inventing a credited victim country"),
            "BuildingBombingDamage.victim",
        );
    }
    report.limitation(
        "BuildingBombingEventHistoryNotSaved: the building save writer serializes current total level, healthy level and partial health. The existing StateBuildings / ProvinceBuildings comparisons certify those saved quantities independently. It writes no damage event, attacker, native cause, applied health drop or credited return value. Repair, construction, scripts and other damage prevent health deltas from certifying bombing events; no health difference is waived",
        "BuildingBombingDamage.amount_raw / credited_raw",
    );
    report.limitation(
        "BuildingBombingHookCoverage: recording self-check only (positive applied health drops, event ids/hours, country/state/province joins and building-type tokens resolved through LexicalTokens and verified content). Null attackers and unknown causes remain explicit. Effective-country attribution requires coordinated live hook evidence; a passing self-check does not establish event completeness or zero lost events",
        "BuildingBombingDamage.attacker / victim / building_type / cause",
    );
    Ok(())
}

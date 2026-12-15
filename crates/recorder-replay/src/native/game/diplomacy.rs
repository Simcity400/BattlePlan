use super::{Block, Game, Result, Snapshot};
use engine_native::{
    cfaction,
    crelation::{self, status},
    cwar_relation,
};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array};
use engine_native_parts::{cdiplomacy_status_layout as diplomacy, cfaction_template};
use engine_sites::Rva;
use engine_stability::{cthreat_source as source, cworld_threat as threat};
use replay_data::rows::{
    AirCountryRelationRow, CountryWarRow, FactionMemberRow, FactionRow, OrderedEnemyInputs, PacketHour, Recorded,
    SliceReadRow, TableId, TableRows, ThreatCountryAggregateRow, ThreatSourceRow, WarRelationRow, WorldTensionRow,
};
use std::collections::HashMap;

const SYSTEM: Rva = Rva(0x436afd8);
const FACTION: Rva = Rva(0x43693c8);
const TEMPLATE: Rva = Rva(0x436b5d0);
const COLOR: Rva = Rva(0x44f0c88);
const WAR: Rva = Rva(0x4374498);
const RELATION_STATUS: Rva = Rva(0x4374e58);
const SCORE: Rva = Rva(0x4375b20);
const FACTION_SYSTEM: usize = 0x3f0;
const COUNTRY_FACTION: usize = 0x2c8;
const FACTION_TEMPLATE: usize = 0x558;
const FACTION_COLOR_OVERRIDE: usize = 0x988;
const FACTION_COLOR: usize = 0x990;
const FIRST_COUNTRY: usize = 0xc;
const SECOND_COUNTRY: usize = 0x10;
const FIRST_WAS_INSTIGATOR: usize = 0x198;
const STATUS_OWNER: usize = 0x1e0;
const STATUS_WAR: usize = 0x2d8;
const WORLD_THREAT: usize = 0x6a0;
const WORLD_THREAT_TYPE: Rva = Rva(0x4375a90);
const THREAT_SOURCE: Rva = Rva(0x4375a30);
const CAN_OCCUPY_NON_WAR: usize = 0x6a0;
const CIVIL_WAR_LINK: usize = 0x12d0;
type War = Block<{ FIRST_WAS_INSTIGATOR + 1 }>;

const RECIPROCAL_DONORS: usize = 0x13d0;

fn air_relations(memory: &impl Memory, countries: &[(Country, usize)], links: u32) -> Result<TableRows> {
    let mut rows = Vec::new();
    for &(country, status) in countries {
        for (object, offset, kind) in [
            (country.pointer, RECIPROCAL_DONORS, AirCountryRelationRow::DONOR),
            (status, diplomacy::WARTIME_ALLIES, AirCountryRelationRow::ALLY),
            (status, diplomacy::ENEMY_COUNTRIES, AirCountryRelationRow::ENEMY),
        ] {
            let list = Array::read(memory, object + offset, 4).ok_or("invalid native air participant list")?;
            if list.count > links {
                return Err("native air participant list longer than the country links");
            }
            for (ordinal, other) in super::cores::words(memory, list)?.into_iter().enumerate() {
                rows.push(AirCountryRelationRow {
                    country: country.canonical_slot,
                    kind,
                    ordinal: ordinal as u32,
                    other,
                });
            }
        }
    }
    rows.sort_unstable_by_key(|row| (row.country, row.kind, row.ordinal));
    Ok(TableRows::AirCountryRelations(rows))
}

#[test]
fn recorder_oracle_native_air_participants_keep_raw_aliases_for_the_canonical_slot() {
    use engine_native_memory::memory::SliceMemory;
    let mut bytes = vec![0; 0x1800];
    let country = Country {
        id: 5,
        canonical_slot: 3,
        pointer: 0x100,
    };
    for (offset, address, count) in [(0x14d0, 0x1600_u64, 2_u32), (0xb0, 0x1608, 1), (0x98, 0x160c, 1)] {
        bytes[offset..offset + 8].copy_from_slice(&address.to_le_bytes());
        bytes[offset + 8..offset + 12].copy_from_slice(&count.to_le_bytes());
        bytes[offset + 12..offset + 16].copy_from_slice(&count.to_le_bytes());
    }
    for (chunk, raw) in bytes[0x1600..].chunks_exact_mut(4).zip([4_u32, 4, 5, 6]) {
        chunk.copy_from_slice(&raw.to_le_bytes());
    }
    let memory = SliceMemory { base: 0, bytes: &bytes };
    let tables = air_relations(&memory, &[(country, 0)], 7).unwrap();
    let TableRows::AirCountryRelations(rows) = tables else {
        unreachable!()
    };
    assert_eq!(
        rows.iter()
            .map(|r| (r.country, r.kind, r.ordinal, r.other))
            .collect::<Vec<_>>(),
        [
            (3, AirCountryRelationRow::DONOR, 0, 4),
            (3, AirCountryRelationRow::DONOR, 1, 4),
            (3, AirCountryRelationRow::ALLY, 0, 5),
            (3, AirCountryRelationRow::ENEMY, 0, 6)
        ]
    );
    assert!(air_relations(&memory, &[(country, 0)], 1).is_err());
}

impl Game {
    pub(super) fn diplomacy_tables(
        &self,
        state: usize,
        countries: &[(Country, usize)],
        links: Array,
        hour: i32,
        snapshot: &mut Snapshot,
    ) {
        let relations = air_relations(self, countries, links.count);
        if relations.is_ok() {
            snapshot.reads.extend(countries.iter().map(|(country, _)| SliceReadRow {
                table: TableId::AirCountryRelations.index() as u32,
                owner: country.canonical_slot,
                sample_hour: hour,
            }));
        }
        snapshot.record(TableId::AirCountryRelations, relations);
        match self.factions(state, countries) {
            Ok((factions, members)) => snapshot
                .tables
                .extend([TableRows::Factions(factions), TableRows::FactionMembers(members)]),
            Err(reason) => snapshot
                .unavailable
                .extend([(TableId::Factions, reason), (TableId::FactionMembers, reason)]),
        }
        snapshot.group(
            [
                TableId::WorldTension,
                TableId::ThreatSources,
                TableId::ThreatCountryAggregates,
            ],
            self.tension(state),
        );
        snapshot.group(
            [TableId::WarRelations, TableId::CountryWars],
            self.wars(state, countries, links),
        );
    }

    fn tension(&self, state: usize) -> Result<[TableRows; 3]> {
        let manager = self.pointer(state, WORLD_THREAT)?;
        self.check(manager, WORLD_THREAT_TYPE, "native world threat manager type mismatch")?;
        let mut sources = Vec::new();
        for (ordinal, pointer) in self.pointers(manager, threat::SOURCES)?.into_iter().enumerate() {
            let body = Block::<{ source::SIZE }>::read(self, pointer)?;
            if body.pointer(0)? != self.site(THREAT_SOURCE)?
                || body.pointer(source::DATE - 8)? != self.site(super::DATE)?
            {
                return Err("native world threat source or date type mismatch");
            }
            sources.push(ThreatSourceRow {
                ordinal: ordinal as u32,
                country: body.field(source::COUNTRY)?,
                second_country: body.field(source::SECOND_COUNTRY)?,
                current_raw: body.field(source::CURRENT)?,
                final_raw: body.field(source::FINAL)?,
                daily_raw: body.field(source::DAILY)?,
                date: body.field(source::DATE)?,
                reason: body.text(self, pointer, source::REASON)?,
            });
        }
        let entries = self.array(manager, threat::COUNTRY_AGGREGATES, threat::AGGREGATE_STRIDE)?;
        let mut aggregates = Vec::new();
        for country_slot in 0..entries.count {
            let address = entries
                .element(country_slot, threat::AGGREGATE_STRIDE)
                .ok_or("native threat aggregate missing")?;
            aggregates.push(ThreatCountryAggregateRow {
                country_slot,
                total_raw: self.field(address, 0)?,
            });
        }
        Ok([
            TableRows::WorldTension(vec![WorldTensionRow {
                total_raw: self.field(manager, threat::TOTAL)?,
                source_count: sources.len() as i32,
                country_aggregate_count: entries.count as i32,
            }]),
            TableRows::ThreatSources(sources),
            TableRows::ThreatCountryAggregates(aggregates),
        ])
    }

    pub(super) fn country_faction(&self, diplomacy: usize) -> Result<Option<u64>> {
        let pointer = self.pointer(diplomacy, COUNTRY_FACTION)?;
        if pointer == 0 {
            return Ok(None);
        }
        self.reference(pointer, FACTION, cfaction::REFERENCE_TYPE).map(Some)
    }

    fn factions(
        &self,
        state: usize,
        countries: &[(Country, usize)],
    ) -> Result<(Vec<FactionRow>, Vec<FactionMemberRow>)> {
        let system = self.pointer(state, FACTION_SYSTEM)?;
        self.check(system, SYSTEM, "native faction system type mismatch")?;
        let mut memberships = HashMap::new();
        for &(country, diplomacy) in countries {
            let faction = self.pointer(diplomacy, COUNTRY_FACTION)?;
            if faction != 0 {
                memberships.insert(country.pointer, (country.id, faction));
            }
        }
        let mut factions = Vec::new();
        let mut members = Vec::new();
        for object in self.pointers(system, cfaction::system::FACTIONS)? {
            let id = self.reference(object, FACTION, cfaction::REFERENCE_TYPE)?;
            self.check(object + FACTION_COLOR, COLOR, "native faction colour type mismatch")?;
            let colour = Block::<16>(self.field(object, FACTION_COLOR + cfaction::COLOR_COMPONENTS)?);
            let template_token = match self.pointer(object, FACTION_TEMPLATE)? {
                0 => None,
                template => {
                    self.check(template, TEMPLATE, "native faction template type mismatch")?;
                    Some(self.field(template, cfaction_template::IDENTIFIER_TOKEN)?)
                }
            };
            factions.push(FactionRow {
                id,
                name: self.text(object + cfaction::NAME)?,
                template_token,
                color_overridden: self.field(object, FACTION_COLOR_OVERRIDE)?,
                color_red: colour.field(0)?,
                color_green: colour.field(4)?,
                color_blue: colour.field(8)?,
                color_alpha: colour.field(12)?,
            });
            for (ordinal, pointer) in self.pointers(object, cfaction::MEMBERS)?.into_iter().enumerate() {
                let (country, faction) = memberships
                    .remove(&pointer)
                    .ok_or("unknown or duplicate native faction member")?;
                if faction != object {
                    return Err("native faction roster disagrees with member");
                }
                members.push(FactionMemberRow {
                    country,
                    faction: id,
                    ordinal: ordinal as u32,
                });
            }
        }
        factions.sort_unstable_by_key(|row| row.id);
        if !memberships.is_empty() || factions.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err("native faction roster incomplete or duplicated");
        }
        members.sort_unstable_by_key(|row| row.country);
        Ok((factions, members))
    }

    fn country_war(&self, id: u32, pointer: usize, diplomacy: usize, retired: bool) -> Result<CountryWarRow> {
        let read = id != 0 && (retired || self.field::<u32>(pointer, CIVIL_WAR_LINK)? != 0);
        let entries = super::cores::words(self, self.array(diplomacy, diplomacy::ENEMY_COUNTRIES, 4)?)?;
        Ok(CountryWarRow {
            country: id,
            can_occupy_non_war: self.field(pointer, CAN_OCCUPY_NON_WAR)?,
            enemies_read: u8::from(read),
            enemies: if read { entries.clone() } else { Vec::new() },
            ordered: Recorded::Value(Some(OrderedEnemyInputs {
                sample_hour: PacketHour::Host,
                entries,
            })),
        })
    }

    fn wars(&self, state: usize, countries: &[(Country, usize)], links: Array) -> Result<[TableRows; 2]> {
        let canonical = |id| self.field::<u32>(links.element(id, 4).ok_or("native war country outside roster")?, 0);
        let mut wars = HashMap::<usize, Vec<(u32, usize)>>::new();
        let slots = self.array(state, engine_native::cgame_state::COUNTRIES, 8)?;
        let reserved = self.pointer(slots.data, 0)?;
        let mut owners = vec![self.country_war(0, reserved, self.diplomacy(reserved)?, false)?];
        let expected = self.site(WAR)?;
        for &(country, diplomacy) in countries {
            let mut retired = false;
            for relation in self.pointers(diplomacy, diplomacy::OWNED_RELATIONS)? {
                let header = Block::<{ crelation::RETIRED + 1 }>::read(self, relation)?;
                let war = header.pointer(0)? == expected;
                if war != (header.field::<u32>(crelation::TYPE_ID)? == cwar_relation::TYPE) {
                    return Err("native war relation type mismatch");
                }
                if war && header.0[crelation::RETIRED] == 0 {
                    wars.entry(relation)
                        .or_default()
                        .push((country.canonical_slot, diplomacy));
                } else if war {
                    retired = true;
                }
            }
            owners.push(self.country_war(country.id, country.pointer, diplomacy, retired)?);
        }
        let mut rows = Vec::new();
        for (object, owners) in wars {
            let body = War::read(self, object)?;
            let row = war_row(&body)?;
            if body.pointer(0)? != expected
                || body.pointer(crelation::START_DATE)? != self.site(super::DATE)?
                || body.pointer(crelation::END_HOUR - 8)? != self.site(super::DATE)?
                || body.pointer(0x70)? != self.site(SCORE)?
                || body.pointer(0x100)? != self.site(SCORE)?
                || body.field::<u32>(0x78)? != row.first_country
                || body.field::<u32>(0x7c)? != row.second_country
                || body.field::<u32>(0x108)? != row.second_country
                || body.field::<u32>(0x10c)? != row.first_country
            {
                return Err("native war relation, date or score identity mismatch");
            }
            let first = canonical(row.first_country)?;
            let second = canonical(row.second_country)?;
            if first == second || owners.len() != 2 || owners[0].0 == owners[1].0 {
                return Err("native war requires two distinct owners");
            }
            for (slot, diplomacy) in owners {
                let other = if slot == first {
                    second
                } else if slot == second {
                    first
                } else {
                    return Err("native war belongs to another country");
                };
                let matrix = self.array(diplomacy, diplomacy::RELATIONS, 8)?;
                let cell = matrix
                    .element(other, 8)
                    .ok_or("native war target missing from matrix")?;
                let pair = self.pointer(cell, 0)?;
                self.check(pair, RELATION_STATUS, "native war relation status mismatch")?;
                if self.pointer(pair, STATUS_OWNER)? != diplomacy
                    || self.pointer(pair, STATUS_WAR)? != object
                    || canonical(self.field(pair, status::TARGET_COUNTRY)?)? != other
                {
                    return Err("native war countries disagree with diplomatic relations");
                }
                for (offset, count) in [
                    (status::SUBRELATIONS, 1),
                    (status::SERIALIZABLE_RELATIONS, usize::from(slot == first)),
                ] {
                    if self
                        .pointers(pair, offset)?
                        .iter()
                        .filter(|&&entry| entry == object)
                        .count()
                        != count
                    {
                        return Err("native war has inconsistent occurrences in the relation matrix");
                    }
                }
            }
            rows.push(row);
        }
        rows.sort_unstable_by_key(|row| (row.first_country, row.second_country));
        if rows.windows(2).any(|pair| {
            (pair[0].first_country, pair[0].second_country) == (pair[1].first_country, pair[1].second_country)
        }) {
            return Err("duplicate native war relation");
        }
        Ok([TableRows::WarRelations(rows), TableRows::CountryWars(owners)])
    }
}

fn war_row(body: &War) -> Result<WarRelationRow> {
    Ok(WarRelationRow {
        first_country: body.field(FIRST_COUNTRY)?,
        second_country: body.field(SECOND_COUNTRY)?,
        start_hour: body.field(crelation::START_HOUR)?,
        end_hour: body.field(crelation::END_HOUR)?,
        cancel: body.field(crelation::CANCEL)?,
        first_casualties: body.field(cwar_relation::FIRST_CASUALTIES)?,
        second_casualties: body.field(cwar_relation::SECOND_CASUALTIES)?,
        first_unknown_casualties: body.field(cwar_relation::FIRST_UNKNOWN_CASUALTIES)?,
        second_unknown_casualties: body.field(cwar_relation::SECOND_UNKNOWN_CASUALTIES)?,
        first_was_instigator: body.field(FIRST_WAS_INSTIGATOR)?,
    })
}

#[test]
fn recorder_oracle_native_war_preserves_both_endpoints_and_instigator() {
    let mut body = Block([0; 0x199]);
    body.0[0x0c..0x10].copy_from_slice(&16_u32.to_le_bytes());
    body.0[0x10..0x14].copy_from_slice(&44_u32.to_le_bytes());
    body.0[0x20..0x24].copy_from_slice(&60_759_371_i32.to_le_bytes());
    body.0[0x38..0x3c].copy_from_slice(&43_808_760_i32.to_le_bytes());
    body.0[0x50..0x58].copy_from_slice(&(-3_i64).to_le_bytes());
    body.0[0x68..0x70].copy_from_slice(&800_i64.to_le_bytes());
    body.0[0x198] = 1;
    let row = war_row(&body).unwrap();
    assert_eq!(
        (row.first_country, row.second_country, row.first_was_instigator),
        (16, 44, 1)
    );
    assert_eq!((row.start_hour, row.end_hour), (60_759_371, 43_808_760));
    assert_eq!((row.first_casualties, row.second_unknown_casualties), (-3, 800));
}

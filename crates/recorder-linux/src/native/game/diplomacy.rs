mod accounts;
mod counters;
mod factions;
mod goals;
mod overview;
mod peace;
pub(super) mod relations;

use super::{Block, Game, Result, Snapshot};
use engine_native::{
    cfaction,
    crelation::{self, status},
    cwar_relation,
};
use engine_native_memory::{Memory, country_identity::Country, cpdx_array::Array};
use engine_native_parts::{cdiplomacy_status_layout as diplomacy, cfaction_template};
use engine_sites::{FixedToken, Rva};
use engine_stability::{cthreat_source as source, cworld_threat as threat};
use replay_data::rows::{
    AirCountryRelationRow, CountryCivilWarRow, CountryWarRow, FactionMemberRow, FactionRow,
    OrderedEnemyInputs, PacketHour, Recorded, SliceReadRow, TableId, TableRows,
    ThreatCountryAggregateRow, ThreatSourceRow, WarRelationRow, WorldTensionRow,
};
use std::collections::HashMap;

const SYSTEM: Rva = Rva(0x436afd8);
const FACTION: Rva = Rva(0x43693c8);
const TEMPLATE: Rva = Rva(0x436b5d0);
const COLOR: Rva = Rva(0x44f0c88);
pub(super) const WAR: Rva = Rva(0x4374498);
pub(super) const RELATION_STATUS: Rva = Rva(0x4374e58);
const SCORE: Rva = Rva(0x4375b20);
const FACTION_SYSTEM: usize = 0x3f0;
pub(super) const COUNTRY_FACTION: usize = 0x2c8;
const FACTION_TEMPLATE: usize = 0x558;
const FACTION_COLOR_OVERRIDE: usize = 0x988;
const FACTION_COLOR: usize = 0x990;
pub(super) const FIRST_COUNTRY: usize = 0xc;
pub(super) const SECOND_COUNTRY: usize = 0x10;
const FIRST_WAS_INSTIGATOR: usize = 0x198;
pub(super) const STATUS_OWNER: usize = 0x1e0;
pub(super) const STATUS_WAR: usize = 0x2d8;
const WORLD_THREAT: usize = 0x6a0;
const WORLD_THREAT_TYPE: Rva = Rva(0x4375a90);
const THREAT_SOURCE: Rva = Rva(0x4375a30);
const CAN_OCCUPY_NON_WAR: usize = 0x6a0;
const CIVIL_WAR_TARGETS: usize = 0x12b8;
const CIVIL_WAR_LINK: usize = 0x12d0;
const CAPTURED_GENERALS: usize = 0x438;
type War = Block<{ FIRST_WAS_INSTIGATOR + 1 }>;

const RECIPROCAL_DONORS: usize = 0x13d0;

struct Factions {
    system: usize,
    factions: Vec<FactionRow>,
    members: Vec<FactionMemberRow>,
    roster: Vec<(u64, usize)>,
}

struct Diplomacy<'a> {
    game: &'a Game,
    countries: &'a [(Country, usize)],
    links: Vec<u32>,
}

fn canonical_slot(links: &[u32], raw: u32) -> Result<u32> {
    links
        .get(raw as usize)
        .copied()
        .ok_or("native diplomacy country outside roster")
}

impl Diplomacy<'_> {
    fn slot(&self, raw: u32) -> Result<u32> {
        let slot = canonical_slot(&self.links, raw)?;
        (slot != 0)
            .then_some(slot)
            .ok_or("native diplomacy country has no positive link")
    }

    fn country(&self, raw: u32) -> Result<(Country, usize)> {
        let slot = self.slot(raw)?;
        self.countries
            .iter()
            .copied()
            .find(|(country, _)| country.canonical_slot == slot)
            .ok_or("missing native diplomatic owner")
    }

    fn pair(&self, diplomacy: usize, other: u32) -> Result<usize> {
        let matrix = self.game.array(diplomacy, diplomacy::RELATIONS, 8)?;
        let pair = self.game.relation_cell(diplomacy, matrix, other)?;
        if self.slot(self.game.field(pair, status::TARGET_COUNTRY)?)? != other {
            return Err("native diplomatic pair target mismatch");
        }
        Ok(pair)
    }

    fn check_occurrences(&self, pair: usize, object: usize, first: bool) -> Result<()> {
        for (offset, count) in [
            (status::SUBRELATIONS, 1),
            (status::SERIALIZABLE_RELATIONS, usize::from(first)),
        ] {
            if self
                .game
                .pointers(pair, offset)?
                .iter()
                .filter(|&&entry| entry == object)
                .count()
                != count
            {
                return Err("native diplomatic relation has inconsistent occurrences");
            }
        }
        Ok(())
    }
}

fn air_relations(
    memory: &impl Memory,
    countries: &[(Country, usize)],
    links: u32,
) -> Result<TableRows> {
    let mut rows = Vec::new();
    for &(country, status) in countries {
        for (object, offset, kind) in [
            (
                country.pointer,
                RECIPROCAL_DONORS,
                AirCountryRelationRow::DONOR,
            ),
            (
                status,
                diplomacy::WARTIME_ALLIES,
                AirCountryRelationRow::ALLY,
            ),
            (
                status,
                diplomacy::ENEMY_COUNTRIES,
                AirCountryRelationRow::ENEMY,
            ),
        ] {
            let list = Array::read(memory, object + offset, 4)
                .ok_or("invalid native air participant list")?;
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

impl Game {
    pub(super) fn captures_unallocated(
        &self,
        slots: Array,
        countries: &[(Country, usize)],
    ) -> bool {
        let unallocated = |status| self.field::<[u8; 16]>(status, CAPTURED_GENERALS) == Ok([0; 16]);
        self.pointer(slots.data, 0)
            .and_then(|reserved| self.diplomacy(reserved))
            .is_ok_and(unallocated)
            && countries.iter().all(|&(_, status)| unallocated(status))
    }

    fn relation_cell(&self, diplomacy: usize, matrix: Array, slot: u32) -> Result<usize> {
        let cell = matrix
            .element(slot, 8)
            .ok_or("native diplomatic target missing from matrix")?;
        let pair = self.pointer(cell, 0)?;
        self.check(
            pair,
            RELATION_STATUS,
            "native diplomatic relation status mismatch",
        )?;
        if self.pointer(pair, STATUS_OWNER)? != diplomacy {
            return Err("native diplomatic pair owner mismatch");
        }
        Ok(pair)
    }

    pub(super) fn diplomacy_tables(
        &self,
        state: usize,
        countries: &[(Country, usize)],
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let relations = air_relations(self, countries, links.count);
        if relations.is_ok() {
            snapshot
                .reads
                .extend(countries.iter().map(|(country, _)| SliceReadRow {
                    table: TableId::AirCountryRelations.index() as u32,
                    owner: country.canonical_slot,
                    sample_hour: hour,
                }));
        }
        snapshot.record(TableId::AirCountryRelations, relations);
        snapshot.record(TableId::CountryCivilWars, self.civil_wars(countries));
        let links = super::cores::words(self, links);
        match self.factions(state, countries) {
            Ok(Factions {
                system,
                factions,
                members,
                mut roster,
            }) => {
                snapshot.record(
                    TableId::FactionAccounts,
                    self.faction_accounts(
                        system,
                        countries,
                        &members,
                        links.as_deref().map_err(|&reason| reason),
                    ),
                );
                snapshot.tables.extend([
                    TableRows::Factions(factions),
                    TableRows::FactionMembers(members),
                ]);
                roster.sort_unstable_by_key(|&(id, _)| id);
                self.faction_details(system, &roster, snapshot);
            }
            Err(reason) => snapshot.unavailable.extend([
                (TableId::Factions, reason),
                (TableId::FactionMembers, reason),
            ]),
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
            [
                TableId::CountryWargoals,
                TableId::WargoalTargets,
                TableId::WargoalJustifications,
            ],
            self.war_inventory(countries),
        );
        let result = links.and_then(|links| {
            let diplomacy = Diplomacy {
                game: self,
                countries,
                links,
            };
            diplomacy.relations(hour, snapshot);
            let mut wars = overview::Wars::default();
            let rows = self.wars(state, &diplomacy, &mut wars)?;
            diplomacy.overview(state, wars, snapshot);
            Ok(rows)
        });
        snapshot.group([TableId::WarRelations, TableId::CountryWars], result);
        snapshot.scheduled(TableId::PeaceConferences, hour, full, || {
            self.peace_conferences(state)
        });
        snapshot.record(TableId::PeaceBids, self.peace_bids(state, hour));
    }

    fn tension(&self, state: usize) -> Result<[TableRows; 3]> {
        let manager = self.pointer(state, WORLD_THREAT)?;
        self.check(
            manager,
            WORLD_THREAT_TYPE,
            "native world threat manager type mismatch",
        )?;
        let mut sources = Vec::new();
        for (ordinal, pointer) in self
            .pointers(manager, threat::SOURCES)?
            .into_iter()
            .enumerate()
        {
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
        let entries = self.array(
            manager,
            threat::COUNTRY_AGGREGATES,
            threat::AGGREGATE_STRIDE,
        )?;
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
        self.reference(pointer, FACTION, cfaction::REFERENCE_TYPE)
            .map(Some)
    }

    fn factions(&self, state: usize, countries: &[(Country, usize)]) -> Result<Factions> {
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
        let mut roster = Vec::new();
        for object in self.pointers(system, cfaction::system::FACTIONS)? {
            let id = self.reference(object, FACTION, cfaction::REFERENCE_TYPE)?;
            roster.push((id, object));
            self.check(
                object + FACTION_COLOR,
                COLOR,
                "native faction colour type mismatch",
            )?;
            let colour =
                Block::<16>(self.field(object, FACTION_COLOR + cfaction::COLOR_COMPONENTS)?);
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
            for (ordinal, pointer) in self
                .pointers(object, cfaction::MEMBERS)?
                .into_iter()
                .enumerate()
            {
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
        Ok(Factions {
            system,
            factions,
            members,
            roster,
        })
    }

    fn civil_wars(&self, countries: &[(Country, usize)]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for &(country, _) in countries {
            let targets =
                super::cores::words(self, self.array(country.pointer, CIVIL_WAR_TARGETS, 4)?)?;
            for (index, target) in targets.into_iter().enumerate() {
                rows.push(CountryCivilWarRow {
                    country: country.id,
                    ordinal: index as u32,
                    target,
                });
            }
        }
        Ok(TableRows::CountryCivilWars(rows))
    }

    fn country_war(
        &self,
        id: u32,
        pointer: usize,
        diplomacy: usize,
        retired: bool,
    ) -> Result<CountryWarRow> {
        let read = id != 0 && (retired || self.field::<u32>(pointer, CIVIL_WAR_LINK)? != 0);
        let entries =
            super::cores::words(self, self.array(diplomacy, diplomacy::ENEMY_COUNTRIES, 4)?)?;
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

    fn wars(
        &self,
        state: usize,
        world: &Diplomacy,
        details: &mut overview::Wars,
    ) -> Result<[TableRows; 2]> {
        let canonical = |id| world.slot(id);
        let mut wars = HashMap::<usize, Vec<(u32, usize)>>::new();
        let slots = self.array(state, engine_native::cgame_state::COUNTRIES, 8)?;
        let reserved = self.pointer(slots.data, 0)?;
        let mut owners = vec![self.country_war(0, reserved, self.diplomacy(reserved)?, false)?];
        let expected = self.site(WAR)?;
        for &(country, diplomacy) in world.countries {
            let mut retired = false;
            for (ordinal, relation) in self
                .pointers(diplomacy, diplomacy::OWNED_RELATIONS)?
                .into_iter()
                .enumerate()
            {
                let header = Block::<{ crelation::RETIRED + 1 }>::read(self, relation)?;
                let war = header.pointer(0)? == expected;
                if war
                    != (header.field::<u32>(crelation::TYPE_ID)?
                        == engine_sites::proven(FixedToken::WarRelation)?)
                {
                    return Err("native war relation type mismatch");
                }
                if !war {
                    continue;
                }
                details.owned.push((country, ordinal as u32, relation));
                if header.0[crelation::RETIRED] == 0 {
                    wars.entry(relation)
                        .or_default()
                        .push((country.canonical_slot, diplomacy));
                } else {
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
                let pair = world.pair(diplomacy, other)?;
                if self.pointer(pair, STATUS_WAR)? != object {
                    return Err("native war countries disagree with diplomatic relations");
                }
                world.check_occurrences(pair, object, slot == first)?;
            }
            details
                .active
                .push((row.first_country, row.second_country, object));
            rows.push(row);
        }
        rows.sort_unstable_by_key(|row| (row.first_country, row.second_country));
        if rows.windows(2).any(|pair| {
            (pair[0].first_country, pair[0].second_country)
                == (pair[1].first_country, pair[1].second_country)
        }) {
            return Err("duplicate native war relation");
        }
        Ok([
            TableRows::WarRelations(rows),
            TableRows::CountryWars(owners),
        ])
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

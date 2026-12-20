mod database;
mod instances;
mod intelligence;
mod paths;
mod targets;

use super::{
    AIR_BASE, Array, Block, Game, Result, Rva, Snapshot, TableId, TableRows, cair_base_layout,
    cstrategic_air, score,
};
use crate::native::game::{cores::words, projects};
use engine_native::{ccountry_raid_status as country, raid_database};
use engine_native_air::{cair_base, ccountry_air_container};
use engine_native_memory::country_identity::Country;
use engine_projects::{nproject_cprogram as program, nproject_cprogram_status as status};
use replay_data::rows::{
    RaidAirSiteRow, RaidCooldownRow, RaidCountryRow, RaidFacilityRow, SliceReadRow,
};

const SYSTEM: usize = 0x3e8;
const SYSTEM_TYPE: Rva = Rva(0x43b2220);
const COUNTRY_STATUSES: usize = 0xc0;
const COUNTRY_STATUS: Rva = Rva(0x43b16f8);
const RAID_TYPE: Rva = Rva(0x43b1870);
const COOLDOWN: Rva = Rva(0x43b1758);

struct RaidParent {
    slot: u32,
    country: i32,
    pointer: usize,
}

impl Game {
    pub(super) fn raid_rosters(
        &self,
        state: usize,
        links: Array,
        hour: i32,
        full: bool,
        snapshot: &mut Snapshot,
    ) {
        let system = self.pointer(state, SYSTEM).and_then(|system| {
            self.check(system, SYSTEM_TYPE, "native raid system type mismatch")?;
            Ok(system)
        });
        snapshot.scheduled(TableId::RaidTargetStatuses, hour, full, || {
            self.raid_target_statuses(system?)
        });
        snapshot.scheduled(TableId::RaidPathDistances, hour, full, || {
            self.raid_paths(system?)
        });
        snapshot.scheduled(TableId::RaidPlayerAllowedTypes, hour, full, || {
            self.raid_player_types(system?)
        });
        let parents = system.and_then(|system| self.raid_parents(system, links));
        let parents = parents.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::RaidCountries,
            parents.and_then(|list| self.raid_countries(list)),
        );
        snapshot.record(
            TableId::RaidCooldowns,
            parents.and_then(|list| self.raid_cooldowns(list)),
        );
        self.raid_instances(parents, state, links, hour, snapshot);
    }

    pub(super) fn raid_facilities(&self, countries: &[Country], links: Array) -> Result<TableRows> {
        let mut rows = Vec::new();
        for country in countries {
            let pointer = self.pointer(country.pointer, projects::COUNTRY_STATUS)?;
            self.check(
                pointer,
                projects::STATUS,
                "native raid project status type mismatch",
            )?;
            if self.air_slot(links, self.field(pointer, status::OWNER)?)? != country.canonical_slot
            {
                return Err("native raid project status owner mismatch");
            }
            for (ordinal, program) in self
                .pointers(pointer, status::PROGRAMS)?
                .into_iter()
                .enumerate()
            {
                let reference =
                    self.reference(program, projects::PROGRAM, program::REFERENCE_TYPE)?;
                let active_project = match self.field::<u8>(program, program::ACTIVE_FLAG)? {
                    0 => None,
                    1 => Some(self.field(program, program::ACTIVE_PROJECT_HANDLE)?),
                    _ => return Err("native raid facility project presence invalid"),
                };
                let owner = self.field(program, projects::OWNER)?;
                let slot = self.air_slot(links, owner)?;
                let owner_country = countries
                    .iter()
                    .find(|country| country.canonical_slot == slot)
                    .ok_or("native raid facility owner missing")?;
                let mut project_definition = None;
                if let Some(token) = active_project
                    && let Some((definition, project_owner)) =
                        projects::active_definition(self, owner_country.pointer, token)?
                {
                    if self.air_slot(links, project_owner)? != slot {
                        return Err("native raid facility project and owner differ");
                    }
                    project_definition = Some(definition);
                }
                rows.push(RaidFacilityRow {
                    country: country.id,
                    ordinal: ordinal as u32,
                    id: (reference >> 32) as u32,
                    owner,
                    province: self.field(program, projects::PROVINCE)?,
                    active_project,
                    project_definition,
                });
            }
        }
        rows.sort_unstable_by_key(|row| (row.country, row.ordinal));
        Ok(TableRows::RaidFacilities(rows))
    }

    fn raid_parents(&self, system: usize, links: Array) -> Result<Vec<RaidParent>> {
        let statuses = self.array(system, COUNTRY_STATUSES, country::STRIDE)?;
        let mut parents = Vec::with_capacity(statuses.count as usize);
        for slot in 0..statuses.count {
            let pointer = statuses
                .element(slot, country::STRIDE)
                .ok_or("invalid native raid parent address")?;
            let header = Block::<12>::read(self, pointer)?;
            let country: i32 = header.field(country::COUNTRY)?;
            if header.pointer(0)? != self.site(COUNTRY_STATUS)?
                || (country > 0 && self.air_slot(links, country as u32)? != slot)
            {
                return Err("native raid country identity mismatch");
            }
            parents.push(RaidParent {
                slot,
                country,
                pointer,
            });
        }
        Ok(parents)
    }

    fn raid_type(&self, definition: usize) -> Result<u32> {
        self.check(definition, RAID_TYPE, "invalid native raid type definition")?;
        self.field(definition, raid_database::TYPE_TOKEN)
    }

    fn raid_countries(&self, parents: &[RaidParent]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(parents.len());
        let mut tokens = std::collections::HashMap::new();
        for parent in parents {
            let mut types = |offset| -> Result<Vec<u32>> {
                let mut types = Vec::new();
                for pointer in self.pointers(parent.pointer, offset)? {
                    let token = match tokens.get(&pointer) {
                        Some(&token) => token,
                        None => {
                            let token = self.raid_type(pointer)?;
                            tokens.insert(pointer, token);
                            token
                        }
                    };
                    types.push(token);
                }
                Ok(types)
            };
            rows.push(RaidCountryRow {
                canonical_slot: parent.slot,
                country: parent.country,
                eligible_types: types(country::ELIGIBLE_TYPES)?,
                used_types: types(country::USED_TYPES)?,
            });
        }
        Ok(TableRows::RaidCountries(rows))
    }

    fn raid_cooldowns(&self, parents: &[RaidParent]) -> Result<TableRows> {
        let mut rows = Vec::new();
        for parent in parents {
            let cooldowns = self.array(
                parent.pointer,
                country::TARGET_COOLDOWNS,
                country::TARGET_COOLDOWN_STRIDE,
            )?;
            for ordinal in 0..cooldowns.count {
                let pointer = cooldowns
                    .element(ordinal, country::TARGET_COOLDOWN_STRIDE)
                    .ok_or("invalid native raid cooldown address")?;
                let body = Block::<{ country::TARGET_COOLDOWN_STRIDE }>::read(self, pointer)?;
                if body.pointer(0)? != self.site(COOLDOWN)? {
                    return Err("native raid cooldown type mismatch");
                }
                rows.push(RaidCooldownRow {
                    owner_slot: parent.slot,
                    ordinal,
                    raid_type: self.raid_type(body.pointer(country::COOLDOWN_TYPE)?)?,
                    scope: self.raid_scope(&body, country::COOLDOWN_SCOPE)?,
                    days: body.field(country::COOLDOWN_DAYS)?,
                });
            }
        }
        Ok(TableRows::RaidCooldowns(rows))
    }

    pub(super) fn raid_air_sites(
        &self,
        owners: &[usize],
        countries: &[usize],
        links: Array,
        hour: i32,
        snapshot: &mut Snapshot,
    ) -> Result<TableRows> {
        let links = words(self, links)?;
        if links.len() < countries.len() {
            return Err("native raid site country links incomplete");
        }
        let slots =
            (1..countries.len()).filter(|&slot| countries[slot] != 0 && links[slot] == slot as u32);
        let mut rows = Vec::new();
        for slot in slots.clone() {
            let owner = owners[slot];
            if owner == 0 {
                continue;
            }
            let canonical_slot = slot as u32;
            let mut ordinal = 0_u32;
            for (list, offset) in [
                (0, cstrategic_air::FIRST_AIR_SITES),
                (1, cstrategic_air::SECOND_AIR_SITES),
            ] {
                for site in self.pointers(owner, offset)? {
                    let base = self.reference(site, AIR_BASE, cair_base_layout::TYPE)?;
                    let containers = self.array(site, cair_base::COUNTRY_CONTAINERS, 8)?;
                    let container = match containers.element(canonical_slot, 8) {
                        Some(entry) => self.pointer(entry, 0)?,
                        None => 0,
                    };
                    let capacity = if container == 0 {
                        None
                    } else {
                        self.check(
                            container,
                            score::AIR_CONTAINER,
                            "native raid air container type mismatch",
                        )?;
                        Some(self.field(container, ccountry_air_container::CAPACITY_RAW)?)
                    };
                    rows.push(RaidAirSiteRow {
                        canonical_slot,
                        ordinal,
                        list,
                        base,
                        container_capacity_raw: capacity,
                    });
                    ordinal = ordinal
                        .checked_add(1)
                        .ok_or("native raid air site ordinal overflow")?;
                }
            }
        }
        snapshot.reads.extend(slots.map(|slot| SliceReadRow {
            table: TableId::RaidAirSites.index() as u32,
            owner: slot as u32,
            sample_hour: hour,
        }));
        Ok(TableRows::RaidAirSites(rows))
    }
}

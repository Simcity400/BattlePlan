mod bases;
mod modifiers;
mod patrol;
mod supply;

use super::{
    AIR_BASE, AIR_FLAGS, AIR_MISSION, AirWingRow, Array, Block, Country, Game, PROVINCE_REGION,
    Recorded, Result, Rva, SUBUNIT, Snapshot, TableId, TableRows, WING_POOL, Wing, air_mission,
    cair_base_layout, cgame_state, creference_registry, fog::VOLUNTEER_HOSTS, history::Missions,
    pool, score,
};
use crate::native::game::{COUNTRY, cores::words, land, modifiers::Modifiers, naval};
use engine_map_air::map_air_sortie_inputs::{SORTIE_MODIFIER_KEY, read_reached};
use engine_native::{ccountry, cnaval_combat, cunit, modifier_accumulator};
use engine_native_air::{cair_base, ccountry_air_container as container};
use replay_data::rows::{
    AIR_MISSION_MAP_FLAGS, AIR_MISSION_NAVAL_PATROL, AIR_MISSION_REACHED_IDS, AirGroundCrewRow,
    AirMissionInputRow, AirMissionNormalization, AirNavalPatrolCombatRow, AirNormalizationEntry,
    AirSortieBaseCountryRow, AirSortieModifierMetadataRow,
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

const COVERAGE: usize = 0x50;
const REASSIGNMENT_PENALTY: usize = 0xc0;
const CAS_RATIO: usize = 0xd0;
const INTERCEPTION_TRACE_COUNT: usize = 0x64;
const REACHED_STRIDE: usize = 0x10;
const DEFAULT_STATS: usize = 0x370;
const NIGHT_OPERATIONS: usize = 0x4d;
pub(super) const WING_MODIFIERS: usize = 0x230;
const COUNTRY_REGIONS: usize = 0x4d8;
const FIRST_REGION_NODE: usize = 0x10;
const REGION_NODE_COUNT: usize = 0x18;
const REGION_KEY: usize = 8;
const REGION_VALUE: usize = 0x10;
const REGION_ALLOCATOR: Rva = Rva(0x4428a38);
const GROUND_CREWS: usize = 0x38;

struct Registered<'a> {
    wing: &'a AirWingRow,
    mission: usize,
    slot: u32,
    effective: u32,
}

impl Game {
    pub(super) fn sorties(
        &self,
        state: usize,
        wings: &[AirWingRow],
        missions: &Missions,
        roster: &[Country],
        snapshot: &mut Snapshot,
    ) {
        let registrations = self.registered_missions(state, wings, missions, &snapshot.tables);
        let wanted = registrations.as_deref().map_err(|&reason| reason);
        snapshot.record(
            TableId::AirMissionInputs,
            wanted.and_then(|rows| self.mission_inputs(state, rows)),
        );
        snapshot.record(
            TableId::AirGroundCrews,
            wanted.and_then(|rows| self.ground_crews(state, rows, roster)),
        );
        snapshot.record(
            TableId::AirNavalPatrolCombats,
            wanted.and_then(|rows| self.patrol_combats(state, rows)),
        );
        let bases = wanted.and_then(|rows| self.sortie_bases(rows));
        snapshot.record(
            TableId::AirSortieModifiers,
            wanted.and_then(|rows| {
                self.sortie_modifiers(state, rows, bases.as_ref().map_err(|&reason| reason)?)
            }),
        );
        snapshot.record(
            TableId::AirSortieBaseCountries,
            bases
                .as_ref()
                .map_err(|&reason| reason)
                .and_then(|bases| self.sortie_containers(state, bases)),
        );
        snapshot.record(
            TableId::AirSortieSpecialBases,
            bases.and_then(|bases| self.special_bases(state, &bases)),
        );
    }

    fn registered_missions<'a>(
        &self,
        state: usize,
        wings: &'a [AirWingRow],
        missions: &Missions,
        tables: &[TableRows],
    ) -> Result<Vec<Registered<'a>>> {
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let rows = tables
            .iter()
            .find_map(|table| match table {
                TableRows::AirRegionalMissions(rows) => Some(rows),
                _ => None,
            })
            .ok_or("native regional air mission roster unavailable")?;
        let pointers: HashMap<_, _> = missions
            .iter()
            .map(|(&address, &(id, _, _))| (id, address))
            .collect();
        if pointers.len() != wings.len() {
            return Err("native mission or wing repeated in census");
        }
        let mut registered = Vec::with_capacity(rows.len());
        for row in rows {
            let index = wings
                .binary_search_by_key(&row.wing, |wing| wing.id)
                .map_err(|_| "native registered air mission wing missing")?;
            let wing = &wings[index];
            let effective = if wing.country_override > 0 {
                wing.country_override as u32
            } else {
                wing.owner
            };
            let slot = self.air_slot(links, wing.owner)?;
            let effective = self.air_slot(links, effective)?;
            if slot == 0 || effective == 0 {
                return Err("native registered air mission has no linked owner");
            }
            let mission = *pointers
                .get(&wing.id)
                .ok_or("native mission object missing")?;
            registered.push(Registered {
                wing,
                mission,
                slot,
                effective,
            });
        }
        Ok(registered)
    }

    pub(super) fn sortie_metadata(&self) -> Result<TableRows> {
        let registry = Modifiers::read(self)?;
        let operands = registry.operands(
            self,
            SORTIE_MODIFIER_KEY,
            b"MODIFIER_AIR_MISSION_EFFICIENCY",
        )?;
        Ok(TableRows::AirSortieModifierMetadata(vec![
            AirSortieModifierMetadataRow {
                flags: operands.flags,
                feature_selector: operands.selector,
                callback_kind: if operands.selector == 0 {
                    0
                } else {
                    registry.eligibility
                },
            },
        ]))
    }

    fn mission_inputs(&self, state: usize, registered: &[Registered<'_>]) -> Result<TableRows> {
        let mut rows = Vec::with_capacity(registered.len());
        for registration in registered {
            let wing = registration.wing;
            let pointer = registration.mission - AIR_MISSION;
            let body = Wing::read(self, pointer)?;
            let pool = body.pointer(WING_POOL)?;
            if self.wing_id(&body, pool)? != wing.id
                || body.pointer(AIR_MISSION)? != self.site(super::MISSION)?
                || body.pointer(super::MISSION_WING)? != pointer
                || body.field::<u32>(super::MISSION_MASK)? != wing.mission_mask
            {
                return Err("native air mission changed during capture");
            }
            self.check(pool, super::POOL, "native air mission pool type mismatch")?;
            let definition = self.pointer(pool, pool::DEFINITION)?;
            self.check(
                definition,
                SUBUNIT,
                "native mission definition type mismatch",
            )?;
            let flags = self.field::<u64>(definition, AIR_FLAGS)?;
            let reached = Array::from_header(
                body.field(AIR_MISSION + air_mission::REACHED_PROVINCES_DATA)?,
                REACHED_STRIDE,
            )
            .ok_or("native air mission reached vector invalid")?;
            let mut reached_provinces = Vec::new();
            if wing.mission_mask & AIR_MISSION_REACHED_IDS != 0 {
                reached_provinces.resize(reached.count as usize, 0);
                read_reached(self, reached, &mut reached_provinces)?;
            }
            let current: u32 = body.field(AIR_MISSION + air_mission::CURRENT_TYPE)?;
            let count = (current != 0)
                .then(|| body.field::<i32>(AIR_MISSION + air_mission::EFFECTIVE_AIRCRAFTS))
                .transpose()?;
            let active = count.is_some_and(|value| value != 0);
            let stats = active
                .then(|| self.mission_stats(pointer, &body, current).ok())
                .flatten();
            let normalization = active.then(|| self.normalization(pointer, stats));
            let mut row = AirMissionInputRow {
                wing: wing.id,
                coverage_raw: body.field(AIR_MISSION + COVERAGE)?,
                reassignment_penalty_raw: body.field(AIR_MISSION + REASSIGNMENT_PENALTY)?,
                last_target_province: body
                    .field(AIR_MISSION + air_mission::LAST_TARGET_PROVINCE)?,
                reached_count: reached.count as i32,
                reached_provinces,
                definition_map_flags: flags & AIR_MISSION_MAP_FLAGS,
                cas_ratio_raw: Recorded::Value(Some(body.field(AIR_MISSION + CAS_RATIO)?)),
                interception_alert_gate: Recorded::Value(Some(u32::from(
                    body.field::<i32>(AIR_MISSION + INTERCEPTION_TRACE_COUNT)? > 1,
                ))),
                current_type: Recorded::Value(Some(current)),
                effective_aircraft: Recorded::Value(count),
                normalization: Recorded::Value(normalization),
                detection_stat_13: Recorded::Value(None),
                detection_stat_14: Recorded::Value(None),
                patrol_disruption_raw: Recorded::Value(None),
                patrol_attack_raw: Recorded::Value(None),
                patrol_defence_raw: Recorded::Value(None),
                patrol_speed_raw: Recorded::Value(None),
                patrol_wing_attack_raw: Recorded::Value(None),
                patrol_wing_defence_raw: Recorded::Value(None),
                patrol_night_applied_raw: Recorded::Value(None),
            };
            if active && self.spotting_mission(current)? {
                self.patrol_inputs(state, registration, &body, stats, &mut row)?;
            }
            rows.push(row);
        }
        Ok(TableRows::AirMissionInputs(rows))
    }

    pub(super) fn mission_stats(&self, wing: usize, body: &Wing, current: u32) -> Result<usize> {
        if !current.is_power_of_two() {
            return Err("native air mission has multiple current types");
        }
        let index =
            body.field::<i8>(score::MISSION_STAT_INDICES + current.trailing_zeros() as usize)?;
        if index == -1 {
            Ok(wing + DEFAULT_STATS)
        } else {
            engine_native::air_wing_mission_stats::mission_stat_entry(
                body.field(score::MISSION_STATS)?,
                index,
            )
            .map_err(engine_native::air_wing_mission_stats::MissionStatError::reason)
        }
    }

    fn normalization(&self, wing: usize, stats: Option<usize>) -> AirMissionNormalization {
        let modifiers = engine_native::air_wing_mission_stats::NORMALIZATION_MODIFIERS.map(|key| {
            let operand =
                modifier_accumulator::lookup_requested_at(self, wing + WING_MODIFIERS, key).ok()?;
            let enabled = operand.present
                && Modifiers::read(self)
                    .ok()?
                    .registered_operands(self, key)
                    .ok()?
                    .enabled();
            Some(AirNormalizationEntry {
                present: operand.present,
                raw: enabled.then_some(operand.raw),
            })
        });
        AirMissionNormalization {
            night_stat: stats.and_then(|stats| self.field(stats, NIGHT_OPERATIONS * 8).ok()),
            modifiers,
        }
    }

    pub(super) fn air_country(&self, countries: Array, slot: u32) -> Result<usize> {
        let address = countries
            .element(slot, 8)
            .ok_or("native mission country outside roster")?;
        let country = self.pointer(address, 0)?;
        self.check(country, COUNTRY, "native mission country type mismatch")?;
        Ok(country)
    }

    fn ground_crews(
        &self,
        state: usize,
        registered: &[Registered<'_>],
        roster: &[Country],
    ) -> Result<TableRows> {
        let countries = self.array(state, cgame_state::COUNTRIES, 8)?;
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let mut rows = supply::capture(self, state, countries, regions, roster).unwrap_or_default();
        let mut demand = BTreeMap::<u32, BTreeSet<u32>>::new();
        for row in registered {
            if let Some(id) = row.wing.mission_region {
                demand.entry(row.slot).or_default().insert(id);
                rows.entry(row.slot).or_default();
            }
        }
        for (&slot, summaries) in &mut rows {
            let wanted = demand.get(&slot);
            if wanted.is_none() && summaries.len() == 1 {
                continue;
            }
            let country = self.air_country(countries, slot)?;
            let mut flags = BTreeMap::new();
            let result = self.region_modifiers(country, regions, |region, object| {
                if summaries.contains_key(&region)
                    || wanted.is_some_and(|ids| ids.contains(&region))
                {
                    let enabled = self.field::<u8>(object, GROUND_CREWS)?;
                    if enabled > 1 {
                        return Err("native ground crews setting invalid");
                    }
                    flags.insert(region, u32::from(enabled));
                }
                Ok(())
            });
            if let Some(wanted) = wanted {
                result?;
                for &region in wanted {
                    if flags.get(&region) == Some(&1) {
                        summaries.entry(region).or_insert_with(|| {
                            AirGroundCrewRow::without_supply(slot, region, Some(1))
                        });
                    }
                }
            }
            if result.is_ok() {
                for (&region, row) in summaries {
                    if region != u32::MAX {
                        row.enabled = Some(flags.get(&region).copied().unwrap_or(0));
                    }
                }
            }
        }
        Ok(TableRows::AirGroundCrews(
            rows.into_values().flat_map(BTreeMap::into_values).collect(),
        ))
    }

    fn region_modifiers(
        &self,
        country: usize,
        regions: Array,
        mut visit: impl FnMut(u32, usize) -> Result<()>,
    ) -> Result<()> {
        let map = country + COUNTRY_REGIONS;
        let mut node = self.pointer(map, FIRST_REGION_NODE)?;
        let count = self.field::<u64>(map, REGION_NODE_COUNT)?;
        if count > u64::from(regions.count) {
            return Err("native region modifier map longer than region roster");
        }
        for _ in 0..count {
            let region = self
                .mission_region(self.pointer(node, REGION_KEY)?, regions)?
                .ok_or("native region modifier key missing")?;
            let object = self.pointer(node, REGION_VALUE)?;
            if object != 0 {
                self.check(
                    object,
                    REGION_ALLOCATOR,
                    "native country region modifier type mismatch",
                )?;
                visit(region, object)?;
            }
            node = self.pointer(node, 0)?;
        }
        if node != 0 {
            return Err("native country region map length mismatch");
        }
        Ok(())
    }

    fn patrol_combats(&self, state: usize, registered: &[Registered<'_>]) -> Result<TableRows> {
        let countries = self.array(state, cgame_state::COUNTRIES, 8)?;
        let provinces = self.array(state, cgame_state::PROVINCES, 8)?;
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let mut demand = BTreeMap::<u32, BTreeSet<u32>>::new();
        for row in registered {
            if row.wing.mission_mask & AIR_MISSION_NAVAL_PATROL != 0
                && let Some(id) = row.wing.mission_region
            {
                demand.entry(row.effective).or_default().insert(id);
            }
        }
        let mut rows = Vec::new();
        for (country, patrolled) in demand {
            let owner = self.air_country(countries, country)?;
            let mut ordinal = 0;
            for fleet in self.pointers(owner, ccountry::FLEETS)? {
                self.check(fleet, naval::FLEET, "native patrol fleet type mismatch")?;
                for force in self.pointers(fleet, naval::TASK_FORCES)? {
                    if self.unit(force)?.1 != 1 {
                        return Err("native patrol force type mismatch");
                    }
                    let combats = self.array(force, cunit::COMBAT_REFERENCE_DATA, 8)?;
                    let Some(first) = combats.element(0, 8) else {
                        continue;
                    };
                    let combat = self.pointer(first, 0)?;
                    if self.pointer(combat, 0)? != self.site(land::NAVAL)? {
                        continue;
                    }
                    let pointer = self.pointer(combat, cnaval_combat::PROVINCE)?;
                    let province = self.province_id(pointer, provinces)?;
                    let region = self
                        .mission_region(self.pointer(pointer, PROVINCE_REGION)?, regions)?
                        .unwrap_or(0);
                    if patrolled.contains(&region) {
                        rows.push(AirNavalPatrolCombatRow {
                            country,
                            ordinal,
                            province,
                            region,
                        });
                        ordinal += 1;
                    }
                }
            }
        }
        Ok(TableRows::AirNavalPatrolCombats(rows))
    }
}

struct Site {
    pointer: usize,
    owners: BTreeSet<u32>,
}

impl Game {
    fn sortie_bases(&self, registered: &[Registered<'_>]) -> Result<BTreeMap<u64, Site>> {
        let mut sites = BTreeMap::new();
        for registration in registered {
            let handle = registration.wing.air_base;
            let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)?
            else {
                continue;
            };
            if self.reference(pointer, AIR_BASE, cair_base_layout::TYPE)? != handle {
                return Err("native air mission base handle changed");
            }
            let site = sites.entry(handle).or_insert_with(|| Site {
                pointer,
                owners: BTreeSet::new(),
            });
            site.owners.insert(registration.effective);
        }
        Ok(sites)
    }

    fn sortie_containers(&self, state: usize, sites: &BTreeMap<u64, Site>) -> Result<TableRows> {
        let countries = self.array(state, cgame_state::COUNTRIES, 8)?;
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let mut rows = Vec::new();
        for (&base, site) in sites {
            let mut demand = site.owners.clone();
            for &owner in &site.owners {
                let country = self.air_country(countries, owner)?;
                for host in words(self, self.array(country, VOLUNTEER_HOSTS, 4)?)? {
                    let slot = self.air_slot(links, host)?;
                    if slot != 0 {
                        demand.insert(slot);
                    }
                }
            }
            let containers = self.array(site.pointer, cair_base::COUNTRY_CONTAINERS, 8)?;
            for country in demand {
                let entry = containers
                    .element(country, 8)
                    .ok_or("native sortie country outside base roster")?;
                let pointer = self.pointer(entry, 0)?;
                if pointer == 0 {
                    continue;
                }
                let body = Block::<{ container::FUEL_ALLOCATED_RAW + 8 }>::read(self, pointer)?;
                if body.pointer(0)? != self.site(score::AIR_CONTAINER)?
                    || self.air_slot(links, body.field(container::COUNTRY)?)? != country
                {
                    return Err("native sortie container country or type mismatch");
                }
                let fuel = site.owners.contains(&country);
                let row = AirSortieBaseCountryRow {
                    base,
                    country,
                    capacity_raw: body.field(container::SORTIE_CAPACITY_FACTOR_RAW)?,
                    supply_raw: body.field(container::SUPPLY_RATIO_RAW)?,
                    fuel_demand_raw: fuel
                        .then(|| body.field(container::FUEL_DEMAND_RAW))
                        .transpose()?,
                    fuel_allocated_raw: fuel
                        .then(|| body.field(container::FUEL_ALLOCATED_RAW))
                        .transpose()?,
                };
                if row.capacity_raw != 0
                    || row.supply_raw != 0
                    || row.fuel_demand_raw.unwrap_or(0) != 0
                    || row.fuel_allocated_raw.unwrap_or(0) != 0
                {
                    rows.push(row);
                }
            }
        }
        Ok(TableRows::AirSortieBaseCountries(rows))
    }
}

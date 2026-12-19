mod bombing;
mod destinations;
mod fog;
pub(super) mod fuel;
mod history;
mod losses;
mod missions;
mod power;
mod raids;
mod rosters;
pub(super) mod score;

use super::{Block, Clock, Game, Result, Snapshot};
pub(super) use bombing::{Body as BuildingBody, PROVINCE_CONTROLLER, value as building_health};
pub(in crate::native) use bombing::{BuildingDamage, DamageOutput};
use engine_native::{cgame_state, creference_registry};
use engine_native_air::{air_mission, craid_instance, cstrategic_air};
use engine_native_memory::{country_identity::Country, cpdx_array::Array};
use engine_native_parts::{cair_base_layout, cair_wing_layout, cair_wing_pool as pool};
use engine_sites::Rva;
pub(in crate::native) use losses::{AirLosses, LossOutput};
use replay_data::cadence;
use replay_data::rows::{
    AirBaseCarrierInputs, AirBaseRow, AirWingRaidReference, AirWingRow, Recorded, SliceReadRow,
    TableId, TableRows, WingCumulativeRow, WingEquipmentRow,
};
use std::collections::HashSet;

pub(super) const TABLES: &[TableId] = &[
    TableId::AirBaseRegistrations,
    TableId::AirBases,
    TableId::AirWings,
    TableId::WingCumulative,
    TableId::AirRegionalMissions,
    TableId::AirGroundCrews,
    TableId::AirMissionInputs,
    TableId::AirNavalPatrolCombats,
    TableId::AirNavalPatrolHistories,
    TableId::AirSortieBaseCountries,
    TableId::AirSortieSpecialBases,
    TableId::AirSortieModifiers,
    TableId::AirStatistics,
    TableId::AirRegionCombat,
    TableId::AirReferenceWitnesses,
    TableId::AirTransferInputs,
    TableId::RaidAirScores,
    TableId::RaidAirSites,
    TableId::WingEquipment,
    TableId::AirWingGameScoreStats,
];

const MANAGER: Rva = Rva(0x4486e48);
const COUNTRY_AIR: Rva = Rva(0x4486d90);
pub(super) const AIR_BASE: Rva = Rva(0x4486d28);
pub(super) const POOL: Rva = Rva(0x44243d8);
const WING: Rva = Rva(0x4424310);
const WING_BODY: Rva = Rva(0x4424370);
const MISSION: Rva = Rva(0x4423b10);
const REGION: Rva = Rva(0x43a6f80);
const RAID: Rva = Rva(0x43b2070);
pub(super) const SUBUNIT: Rva = Rva(0x448a870);

pub(in crate::native::game) const AIR_MANAGER: usize = 0x680;
const COUNTRY_LIST: usize = 0x30;
const BASE_ROSTERS: [usize; 4] = [0x90, 0xa8, 0xc0, 0xd8];
const BASE_STATE: usize = 0x68;
const BASE_PROVINCE: usize = 0x70;
const CAPACITY: usize = 0x78;
const KIND: usize = 0x7c;
const STATE_ID: usize = 0x48;
const REGION_ID: usize = 0x48;
const PROVINCE_REGION: usize = 0xe8;
const CARRIER_AIR_BASE: usize = 0x720;
const BASE_REFERENCE: usize = 0x14;
pub(super) const SUBUNIT_INDEX: usize = 0x57c;
pub(super) const AIR_FLAGS: usize = 0x598;
const TRANSPORT: u32 = 1 << 20;
pub(super) const WING_POOL: usize = 0x30;
const BASE_OVERRIDE: usize = 0x40;
const ELIGIBILITY_COUNTER: usize = 0x58;
const ELIGIBILITY_LIMIT: usize = 0x5c;
const ELIGIBILITY_VETO: usize = 0x71;
const PLANES: usize = 0x74;
pub(super) const MANPOWER: usize = 0x78;
const ACCIDENTS: usize = 0x7c;
const AIR_MISSION: usize = 0x88;
const MISSION_MASK: usize = 0x98;
const ACTIVE: usize = 0xa8;
const MISSION_WING: usize = 0xb0;
const MISSION_REGION: usize = 0xb8;
const TRAINING_STOP: usize = 0x104;
pub(super) const EQUIPMENT_POOL: usize = 0x1d0;
const EXPERIENCE: usize = 0x210;
const ACE: usize = 0x2d0;
const BASE_RANGE: usize = 0x4e0;
const MAXIMUM_SPEED: usize = 0x568;
const BASE_FUEL: usize = 0x5a0;
const NAME: usize = 0x970;
const ATTACHED_GROUP: usize = 0x990;
const ATTACHMENT_COVERAGE: usize = 0x998;
const COUNTRY_OVERRIDE: usize = 0x99c;
const EXILE_COUNTRY: usize = 0x9a0;
const REPLACEMENT: usize = 0x9a4;
const RAID_REFERENCE: usize = 0xa04;
type Wing = Block<{ RAID_REFERENCE + 8 }>;

pub(super) fn carrier_names(naval: &[TableRows], air: &mut [TableRows]) {
    let Some(TableRows::Ships(ships)) = naval
        .iter()
        .find(|table| matches!(table, TableRows::Ships(_)))
    else {
        return;
    };
    let Some(TableRows::AirBases(bases)) = air
        .iter_mut()
        .find(|table| matches!(table, TableRows::AirBases(_)))
    else {
        return;
    };
    for base in bases
        .iter_mut()
        .filter(|base| base.state.is_none() && base.host != 0)
    {
        if let Recorded::Value(Some(inputs)) = &mut base.carrier
            && let Ok(index) = ships.binary_search_by_key(&base.host, |ship| ship.id)
            && let Recorded::Value(name) = &ships[index].name
        {
            inputs.host_name.clone_from(name);
        }
    }
}

impl Game {
    fn verify_air_owner(&self, state: usize, air: usize, country: Country) -> Result<()> {
        let owner = self.field(air, cstrategic_air::COUNTRY)?;
        if owner == country.id {
            return Ok(());
        }
        let slots = self.array(state, cgame_state::COUNTRIES, 8)?;
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let reader = self.country_reader(slots, links)?;
        if cstrategic_air::resolve_owner(&reader, country.canonical_slot, owner)? != country {
            return Err("native strategic air country changed during capture");
        }
        Ok(())
    }

    pub(super) fn wing_country(&self, wing: usize) -> Result<u32> {
        let override_country: i32 = self.field(wing, COUNTRY_OVERRIDE)?;
        if override_country > 0 {
            return Ok(override_country as u32);
        }
        let pool = self.pointer(wing, WING_POOL)?;
        self.check(pool, POOL, "native air wing pool mismatch")?;
        let holder = self.pointer(pool, pool::OWNER)?;
        self.check(holder, COUNTRY_AIR, "native air wing holder mismatch")?;
        self.field(holder, cstrategic_air::COUNTRY)
    }

    fn resolve_wing(&self, handle: u64) -> Result<Option<usize>> {
        let Some(pointer) = creference_registry::resolve_linux(self, &self.image, handle)? else {
            return Ok(None);
        };
        let object = pointer
            .checked_sub(cair_wing_layout::SECONDARY)
            .ok_or("invalid native air wing pointer")?;
        let body = Block::<{ WING_POOL + 8 }>::read(self, object)?;
        if self.wing_id(&body, body.pointer(WING_POOL)?)? != handle {
            return Err("native air wing identity mismatch");
        }
        Ok(Some(object))
    }

    fn raid_resolves(&self, raw: u64) -> Result<bool> {
        if raw as u32 != craid_instance::REFERENCE_TYPE_VALUE {
            return Err("native air wing raid reference type mismatch");
        }
        let Some(pointer) = creference_registry::resolve_linux(self, &self.image, raw)? else {
            return Ok(false);
        };
        if self.reference(pointer, RAID, craid_instance::REFERENCE_TYPE_VALUE)? != raw {
            return Err("native air wing raid identity mismatch");
        }
        Ok(true)
    }

    pub(super) fn wing_id<const N: usize>(&self, body: &Block<N>, pool: usize) -> Result<u64> {
        let id = body.field::<u64>(cair_wing_layout::REFERENCE_TYPE)?;
        if body.pointer(0)? != self.site(WING)?
            || body.pointer(cair_wing_layout::SECONDARY)? != self.site(WING_BODY)?
            || id as u32 != cair_wing_layout::TYPE
            || id >> 32 == 0
            || body.pointer(WING_POOL)? != pool
        {
            return Err("native wing identity or pool mismatch");
        }
        Ok(id)
    }

    pub(super) fn air(&self, clock: &Clock, full: bool, snapshot: &mut Snapshot) -> Result<()> {
        let state = clock.state;
        let manager = self.pointer(state, AIR_MANAGER)?;
        self.check(
            manager,
            MANAGER,
            "native strategic air manager type mismatch",
        )?;
        let links = self.array(state, cgame_state::COUNTRY_LINKS, 4)?;
        let mut bases = self.air_bases(state, manager, links, snapshot)?;
        let owners = self.slots(manager, COUNTRY_LIST)?;
        let countries = self.array(state, cgame_state::COUNTRIES, 8)?;
        if owners.len() != countries.count as usize {
            return Err("native air roster differs from the country roster");
        }
        let country_slots = self.read_slots(countries)?;
        let reader = self.country_reader(countries, links)?;
        let regions = self.array(state, cgame_state::STRATEGIC_REGIONS, 8)?;
        let mut wings = Vec::new();
        let mut equipment = Ok(Vec::new());
        let mut stats = Vec::new();
        let mut cumulative = cadence::should_walk(TableId::WingCumulative, clock.row.hour, full)
            .then(Vec::new)
            .ok_or(cadence::SKIPPED_REASON);
        let mut roots = Vec::new();
        let mut roster = Vec::new();
        let mut missions = std::collections::HashMap::new();
        for (slot, (&air, &pointer)) in owners.iter().zip(&country_slots).enumerate() {
            if air == 0 {
                continue;
            }
            let slot = slot as u32;
            self.check(air, COUNTRY_AIR, "native country air type mismatch")?;
            let owner = self.field(air, cstrategic_air::COUNTRY)?;
            let country = if slot == 0 && owner == 0 {
                reader.reserved()?
            } else {
                cstrategic_air::resolve_owner(&reader, slot, owner)?
            };
            if country.pointer != pointer {
                return Err("native strategic air country changed during capture");
            }
            if slot != 0 {
                roster.push(country);
            }
            roots.push((owner, air));
            let mut ordinal = 0;
            let mut training_groups = HashSet::new();
            for pool in self.pointers(air, cstrategic_air::POOLS)? {
                self.check(pool, POOL, "native air wing pool type mismatch")?;
                if self.pointer(pool, pool::OWNER)? != air {
                    return Err("native air wing pool belongs to another country");
                }
                let definition = self.pointer(pool, pool::DEFINITION)?;
                self.check(
                    definition,
                    SUBUNIT,
                    "native air wing definition type mismatch",
                )?;
                let subunit = self.field(definition, SUBUNIT_INDEX)?;
                let transport =
                    subunit != 0 && self.field::<u32>(definition, AIR_FLAGS)? & TRANSPORT != 0;
                let air_base = self.field(pool, BASE_REFERENCE)?;
                for wing in self.pointers(pool, pool::WINGS)? {
                    let body = Wing::read(self, wing)?;
                    let id = self.wing_id(&body, pool)?;
                    if let Ok(rows) = &mut equipment
                        && let Err(reason) =
                            self.inventory(wing + EQUIPMENT_POOL, |ordinal, variant, amount_raw| {
                                rows.push(WingEquipmentRow {
                                    wing: id,
                                    ordinal,
                                    variant,
                                    amount_raw,
                                });
                            })
                    {
                        equipment = Err(reason);
                    }
                    if body.pointer(AIR_MISSION)? != self.site(MISSION)?
                        || body.pointer(MISSION_WING)? != wing
                    {
                        return Err("native air mission differs from its wing");
                    }
                    let mission_mask = body.field(MISSION_MASK)?;
                    let group = body.pointer(ATTACHED_GROUP)?;
                    let attached_orders_group = self.orders_group(group).ok();
                    stats.push(self.wing_score(wing, id, &body));
                    let mut row = AirWingRow {
                        id,
                        owner,
                        air_base,
                        mission_mask,
                        attached_orders_group,
                        pool_ordinal: ordinal,
                        name: Recorded::Value(Some(self.text(wing + NAME)?)),
                        pool_subunit: Recorded::Value(Some(subunit)),
                        base_override: body.field(BASE_OVERRIDE)?,
                        country_override: body.field(COUNTRY_OVERRIDE)?,
                        planes: body.field(PLANES)?,
                        acquired_manpower: Recorded::Value(Some(body.field(MANPOWER)?)),
                        exile_country: Recorded::Value(Some(body.field(EXILE_COUNTRY)?)),
                        replacement_setting: Recorded::Value(Some(body.field(REPLACEMENT)?)),
                        mission_region: self
                            .mission_region(body.pointer(MISSION_REGION)?, regions)?,
                        base_range_raw: body.field(BASE_RANGE)?,
                        ace: body.field(ACE)?,
                        mission_active: body.field(ACTIVE)?,
                        eligibility_veto: body.field(ELIGIBILITY_VETO)?,
                        eligibility_counter: body.field(ELIGIBILITY_COUNTER)?,
                        eligibility_limit: body.field(ELIGIBILITY_LIMIT)?,
                        strategic_bombing_raw: Recorded::Value(
                            if mission_mask & 8 != 0 && mission_mask & 0x202 == 0 {
                                self.mission_stats(wing, &body, 8).and_then(|stats| {
                                    let key = engine_native_air::raid_tooltip_operands::WING_STAT_STRATEGIC_BOMBING;
                                    self.field(stats, engine_sites::native_stat_index(key as usize) * size_of::<i64>())
                                }).ok()
                            } else {
                                None
                            },
                        ),
                        ..Default::default()
                    };
                    let training = mission_mask & air_mission::TRAINING_MASK != 0;
                    if training {
                        training_groups.insert((air_base, group));
                    }
                    wing_map(
                        &body,
                        &mut row,
                        transport,
                        training_groups.contains(&(air_base, group)),
                        |raw| self.raid_resolves(raw),
                    )?;
                    wing_fuel(self, wing, &body, &mut row)?;
                    missions.insert(wing + AIR_MISSION, (id, owner, row.mission_region));
                    wings.push(row);
                    if let Ok(rows) = &mut cumulative {
                        rows.push(WingCumulativeRow {
                            id,
                            accidents: body.field(ACCIDENTS)?,
                            experience: body.field(EXPERIENCE)?,
                        });
                    }
                    ordinal = ordinal
                        .checked_add(1)
                        .ok_or("native air wing ordinal overflow")?;
                }
            }
        }
        bases.sort_unstable_by_key(|row| row.id);
        wings.sort_unstable_by_key(|row| row.id);
        self.air_history(&roots, &missions, clock.row.hour, full, snapshot);
        let histories = self.patrol_histories(&owners);
        if histories.is_ok() {
            snapshot
                .reads
                .extend((0..countries.count).map(|owner| SliceReadRow {
                    table: TableId::AirNavalPatrolHistories.index() as u32,
                    owner,
                    sample_hour: clock.row.hour,
                }));
        }
        snapshot.record(TableId::AirNavalPatrolHistories, histories);
        self.sorties(state, &wings, &missions, &roster, snapshot);
        self.destinations(state, manager, &bases, &wings, &missions, snapshot);
        let sites = self.raid_air_sites(&owners, &country_slots, links, clock.row.hour, snapshot);
        snapshot.record(TableId::RaidAirSites, sites);
        snapshot.record(TableId::RaidAirScores, self.regional_power(regions, &roots));
        fuel::Fuel::read(self, state, countries).capture(&wings, &mut snapshot.tables);
        snapshot.record(
            TableId::WingEquipment,
            equipment.map(|mut rows| {
                rows.sort_unstable_by_key(|row| (row.wing, row.ordinal));
                TableRows::WingEquipment(rows)
            }),
        );
        snapshot.record(
            TableId::WingCumulative,
            cumulative.map(|mut rows| {
                rows.sort_unstable_by_key(|row| row.id);
                TableRows::WingCumulative(rows)
            }),
        );
        let stats: Result<Vec<_>> = stats.into_iter().collect();
        snapshot.record(
            TableId::AirWingGameScoreStats,
            stats.map(|mut rows| {
                rows.sort_unstable_by_key(|row| row.id);
                TableRows::AirWingGameScoreStats(rows)
            }),
        );
        snapshot
            .tables
            .extend([TableRows::AirBases(bases), TableRows::AirWings(wings)]);
        Ok(())
    }

    pub(super) fn mission_region(&self, region: usize, regions: Array) -> Result<Option<u32>> {
        if region == 0 {
            return Ok(None);
        }
        self.check(region, REGION, "native mission region type mismatch")?;
        let id = self.field(region, REGION_ID)?;
        let slot = regions
            .element(id, 8)
            .ok_or("native mission region missing")?;
        if self.pointer(slot, 0)? != region {
            return Err("native mission region differs from its registered slot");
        }
        Ok(Some(id))
    }

    fn air_base(&self, site: usize, states: Array, provinces: Array) -> Result<AirBaseRow> {
        let id = self.reference(site, AIR_BASE, cair_base_layout::TYPE)?;
        let state = match self.pointer(site, BASE_STATE)? {
            0 => None,
            pointer => {
                self.check(pointer, super::STATE, "native air base state type mismatch")?;
                let id = self.field(pointer, STATE_ID)?;
                let address = states
                    .element(id, 8)
                    .ok_or("native air base state outside roster")?;
                if self.pointer(address, 0)? != pointer {
                    return Err("native air base state does not match roster");
                }
                Some(id)
            }
        };
        let province = match self.pointer(site, BASE_PROVINCE)? {
            0 => None,
            pointer => Some(self.province_id(pointer, provinces)?),
        };
        Ok(AirBaseRow {
            id,
            state,
            province,
            host: self.field(site, cair_base_layout::HOST_REFERENCE)?,
            capacity: self.field(site, CAPACITY)?,
            kind: self.field(site, KIND)?,
            carrier: Recorded::NotRecorded,
        })
    }

    fn air_bases(
        &self,
        state: usize,
        manager: usize,
        links: Array,
        snapshot: &mut Snapshot,
    ) -> Result<Vec<AirBaseRow>> {
        let provinces = self.array(state, cgame_state::PROVINCES, 8)?;
        let states = self.array(state, cgame_state::STATES, 8)?;
        let mut bases = Vec::new();
        let mut registrations = Ok(Vec::new());
        for roster in BASE_ROSTERS {
            let sites = self.array(manager, roster, 8)?;
            for slot in 0..sites.count {
                let site = self.pointer(sites.data, slot as usize * 8)?;
                if site == 0 {
                    continue;
                }
                let mut base = self.air_base(site, states, provinces)?;
                if let Ok(rows) = &mut registrations {
                    match self.registrations(site, base.id, links, base.state.is_some(), rows) {
                        Ok(countries) => {
                            base.carrier = Recorded::Value(Some(AirBaseCarrierInputs {
                                registered_countries: Some(countries),
                                host_name: None,
                            }));
                        }
                        Err(reason) => registrations = Err(reason),
                    }
                }
                bases.push(base);
            }
        }
        snapshot.record(
            TableId::AirBaseRegistrations,
            registrations.map(|mut rows| {
                rows.sort_unstable_by_key(|row| (row.base, row.slot));
                TableRows::AirBaseRegistrations(rows)
            }),
        );
        Ok(bases)
    }
}

fn wing_map(
    body: &Wing,
    row: &mut AirWingRow,
    transport: bool,
    training_group: bool,
    resolve: impl FnOnce(u64) -> Result<bool>,
) -> Result<()> {
    let eligible = row.eligibility_veto == 0 && row.eligibility_counter <= row.eligibility_limit;
    let coverage = body.pointer(ATTACHED_GROUP)? != 0
        || (eligible
            && row.mission_mask != 0
            && row.mission_mask & air_mission::TRAINING_MASK == 0
            && row.mission_region.is_none());
    let mut flags = 0;
    for (needed, field, bit) in [
        (training_group, TRAINING_STOP, 0),
        (coverage, ATTACHMENT_COVERAGE, 2),
    ] {
        if needed {
            let value = body.field::<u8>(field)? != 0;
            flags |= (1 | (u32::from(value) << 1)) << bit;
        }
    }
    let transport_idle = transport && eligible && row.mission_mask == 0;
    let raw = body.field::<u64>(RAID_REFERENCE)?;
    if row.air_base != 0 || transport_idle {
        let resolved = if raw == 0 { Ok(false) } else { resolve(raw) };
        match resolved {
            Ok(resolves) => {
                if row.air_base != 0 {
                    flags |= (1 | (u32::from(resolves) << 1)) << 4;
                }
                if transport_idle || resolves {
                    row.raid_reference =
                        Recorded::Value(Some(AirWingRaidReference { raw, resolves }));
                }
            }
            Err(_) => row.raid_reference = Recorded::NotRecorded,
        }
    }
    row.map_flags = Recorded::Value(Some(flags));
    Ok(())
}

fn wing_fuel(game: &Game, wing: usize, body: &Wing, row: &mut AirWingRow) -> Result<()> {
    use engine_native_air::cair_wing::{
        Row,
        fuel_inputs::{Gathered, from_gathered_with},
    };
    let inputs = from_gathered_with(
        wing,
        &Row {
            mission_mask: row.mission_mask,
            eligibility_veto: row.eligibility_veto,
            eligibility_counter: row.eligibility_counter,
            eligibility_limit: row.eligibility_limit,
            planes: row.planes,
            base_override: row.base_override,
            ..Default::default()
        },
        &Gathered {
            base_fuel: body.field(BASE_FUEL)?,
            mission_vtable: body.field(AIR_MISSION)?,
            current_type: body.field(AIR_MISSION + air_mission::CURRENT_TYPE)?,
            effective_aircraft: body.field(AIR_MISSION + air_mission::EFFECTIVE_AIRCRAFTS)?,
            context_mode: body.field(AIR_MISSION + air_mission::CONTEXT_MODE)?,
            wing_backlink: body.field(MISSION_WING)?,
            capacity_class: body.field(AIR_MISSION + air_mission::CAPACITY_CLASS)?,
        },
        Some(game.site(MISSION)? as u64),
        |raw| {
            creference_registry::resolve_linux(game, &game.image, raw)
                .ok()
                .map(|p| p.is_some())
        },
    );
    row.fuel_base_raw = Recorded::Value(inputs.base_fuel);
    row.fuel_current_type = Recorded::Value(inputs.current_type);
    row.fuel_effective_aircraft = Recorded::Value(inputs.effective_aircraft);
    row.fuel_override_resolved = Recorded::Value(inputs.override_resolved.map(u32::from));
    row.fuel_capacity_class = Recorded::Value(inputs.capacity_class);
    row.fuel_context_mode = Recorded::Value(inputs.context_mode.map(u32::from));
    Ok(())
}

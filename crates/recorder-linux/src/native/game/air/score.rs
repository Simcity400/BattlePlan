use super::{
    AIR_BASE, BASE_RANGE, Block, COUNTRY_AIR, Game, PLANES, POOL, Result, SUBUNIT, SUBUNIT_INDEX,
    WING_POOL,
};
use crate::native::game::{Snapshot, naval};
use collector_air_records::game_score as project;
use engine_native_air::{
    cair_base, cair_wing::ScoreLeaf, ccountry_air_container as container, cstrategic_air,
    game_score_inputs as native,
};
use engine_native_memory::{
    country_identity::Country,
    cpdx_array::{self, Array},
    walk::Buffer,
};
use engine_native_parts::cair_wing_pool;
use engine_sites::Rva;
use replay_data::rows::{
    AirBaseCountryOccurrence, AirBaseRegistrationCarrierInputs, AirBaseRegistrationRow,
    AirWingGameScoreStatsRow, CarrierAirPool, Recorded, Retired, TableId, TableRows,
};

pub(in crate::native::game) const AIR_CONTAINER: Rva = Rva(0x4486ca8);
const TYPE_INDEX: usize = 0x58;
pub(super) const MISSION_STATS: usize = 0x940;
pub(super) const MISSION_STAT_INDICES: usize =
    MISSION_STATS + engine_native_parts::cair_wing_layout::MISSION_STAT_INDEXES;
const DEFAULT_AIR_SUPERIORITY: usize = BASE_RANGE + 40;

impl Game {
    pub(in crate::native::game) fn scores(
        &self,
        state: usize,
        slots: Array,
        countries: &[Country],
        snapshot: &mut Snapshot,
    ) {
        let read = |site, class| {
            let pointer = self.site(site)?;
            self.check(pointer + 8, class, "native game score define mismatch")?;
            self.field(pointer, 0)
        };
        let values = native::Multipliers {
            total_raw: read(Rva(0x45a7bd0), Rva(0x44428d8)),
            army_raw: read(Rva(0x45a7be0), Rva(0x4442910)),
            navy_raw: read(Rva(0x45a7bf0), Rva(0x4442948)),
            air_raw: read(Rva(0x45a7c00), Rva(0x4442980)),
            industry_raw: read(Rva(0x45a7c10), Rva(0x44429b8)),
            land_raw: read(Rva(0x45a7c20), Rva(0x44429f0)),
        };
        snapshot
            .tables
            .push(TableRows::GameScoreMultipliers(vec![project::multipliers(
                &values,
            )]));
        snapshot.record(
            TableId::CountryGameScoreInputs,
            self.country_scores(state, slots, countries),
        );
    }

    fn country_scores(
        &self,
        state: usize,
        slots: Array,
        countries: &[Country],
    ) -> Result<TableRows> {
        let layout = native::Layout::Linux {
            fleet_vtable: self.image.at(naval::FLEET),
            air_base_vtable: self.image.at(AIR_BASE),
            task_force_count: naval::TASK_FORCES + cpdx_array::COUNT,
        };
        let owners = (|| {
            let manager = self.pointer(state, super::AIR_MANAGER)?;
            self.check(
                manager,
                super::MANAGER,
                "native strategic air manager type mismatch",
            )?;
            self.array(manager, super::COUNTRY_LIST, 8)
        })();
        let owner = |country: Country| {
            let entry = owners?
                .element(country.canonical_slot, 8)
                .ok_or("native game score country outside air roster")?;
            let air = self.pointer(entry, 0)?;
            if air == 0 {
                return Ok(None);
            }
            self.check(air, COUNTRY_AIR, "native country air type mismatch")?;
            self.verify_air_owner(state, air, country)?;
            Ok(Some(air))
        };
        let reserved = Country {
            id: 0,
            canonical_slot: 0,
            pointer: self.pointer(slots.data, 0)?,
        };
        let mut scores = Vec::with_capacity(countries.len() + 1);
        let mut fleets = Vec::new();
        let mut sites = Vec::new();
        for country in std::iter::once(reserved).chain(countries.iter().copied()) {
            let (row, _) =
                native::read_country(self, layout, country, Buffer::Growing(&mut fleets));
            let air = native::read_first_sites(
                self,
                layout,
                country.canonical_slot,
                owner(country),
                Buffer::Growing(&mut sites),
            );
            scores.push(project::country(
                &row,
                air,
                sites.get(..air.len),
                fleets.get(..row.fleet_len),
            ));
        }
        Ok(TableRows::CountryGameScoreInputs(scores))
    }

    pub(super) fn wing_score<const N: usize>(
        &self,
        wing: usize,
        id: u64,
        body: &Block<N>,
    ) -> Result<AirWingGameScoreStatsRow> {
        let leaf = ScoreLeaf {
            id,
            planes: body.field(PLANES),
            score_stat: Some((
                body.field(MISSION_STAT_INDICES)?,
                body.field(MISSION_STATS)?,
                body.field(DEFAULT_AIR_SUPERIORITY)?,
            )),
        };
        Ok(project::wing(&native::read_wing(self, wing, &leaf)))
    }

    pub(super) fn registrations(
        &self,
        site: usize,
        base: u64,
        links: Array,
        state: bool,
        rows: &mut Vec<AirBaseRegistrationRow>,
    ) -> Result<Vec<AirBaseCountryOccurrence>> {
        let indexed = self.slots(site, cair_base::COUNTRY_CONTAINERS)?;
        for (slot, &pointer) in indexed.iter().enumerate() {
            if pointer == 0 {
                continue;
            }
            let body = Block::<{ container::FUEL_ALLOCATED_RAW + 8 }>::read(self, pointer)?;
            if body.pointer(0)? != self.site(AIR_CONTAINER)? {
                return Err("native air base country container type mismatch");
            }
            let slot = slot as u32;
            let owner = body.field::<u32>(container::COUNTRY)?;
            let link = links
                .element(owner, 4)
                .ok_or("native air base country outside roster")?;
            if self.field::<u32>(link, 0)? != slot {
                return Err("native air base country differs from registration slot");
            }
            let mut wings = Vec::new();
            let mut pools = Vec::new();
            for pool in self.pointers(pointer, container::POOLS)? {
                self.check(pool, POOL, "native air base wing pool type mismatch")?;
                let air = self.pointer(pool, cair_wing_pool::OWNER)?;
                self.check(air, COUNTRY_AIR, "native pool country air type mismatch")?;
                let pool_country = self.field(air, cstrategic_air::COUNTRY)?;
                if (pool_country != owner
                    && (slot == 0 || self.air_slot(links, pool_country)? != slot))
                    || self.field::<u64>(pool, super::BASE_REFERENCE)? != base
                {
                    return Err("native registered wing pool belongs to another country or base");
                }
                let definition = self.pointer(pool, cair_wing_pool::DEFINITION)?;
                self.check(definition, SUBUNIT, "native pool definition type mismatch")?;
                let start = wings.len();
                for wing in self.pointers(pool, cair_wing_pool::WINGS)? {
                    let identity = Block::<{ WING_POOL + 8 }>::read(self, wing)?;
                    wings.push(self.wing_id(&identity, pool)?);
                }
                pools.push(CarrierAirPool {
                    type_index: self.field(definition, TYPE_INDEX)?,
                    subunit_index: self.field(definition, SUBUNIT_INDEX)?,
                    wing_start: u32::try_from(start).map_err(|_| "native wing start overflow")?,
                    wing_count: (wings.len() - start) as u32,
                    current_fuel_raw: None,
                    maximum_fuel_raw: None,
                });
            }
            let mut row = AirBaseRegistrationRow {
                base,
                slot,
                wings,
                capacity_raw: body.field(container::CAPACITY_RAW)?,
                transport_planes: Recorded::Value(Retired),
                ..Default::default()
            };
            register_fuel(
                &mut row,
                state,
                owner,
                pools,
                body.field(container::FUEL_DEMAND_RAW)?,
                body.field(container::FUEL_ALLOCATED_RAW)?,
            );
            rows.push(row);
        }
        self.pointers(site, cair_base::REGISTERED_CONTAINERS)?
            .into_iter()
            .map(|pointer| {
                let country = self.field(pointer, container::COUNTRY)?;
                let link = links
                    .element(country, 4)
                    .ok_or("native registered air country outside roster")?;
                let slot = self.field::<u32>(link, 0)?;
                if indexed.get(slot as usize) != Some(&pointer) {
                    return Err("native air country order differs from indexed registration");
                }
                Ok(AirBaseCountryOccurrence { country, slot })
            })
            .collect()
    }
}

fn register_fuel(
    row: &mut AirBaseRegistrationRow,
    state: bool,
    country: u32,
    pools: Vec<CarrierAirPool>,
    demand: i64,
    allocated: i64,
) {
    row.fuel_demand_raw = Recorded::Value(state.then_some(demand));
    row.fuel_allocated_raw = Recorded::Value(state.then_some(allocated));
    row.carrier = Recorded::Value(Some(AirBaseRegistrationCarrierInputs {
        country,
        fuel_demand_raw: (!state).then_some(demand),
        fuel_allocated_raw: (!state).then_some(allocated),
        pools: Some(pools),
    }));
}

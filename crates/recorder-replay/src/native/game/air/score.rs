use super::{AIR_BASE, BASE_RANGE, Block, COUNTRY_AIR, Game, PLANES, POOL, Result, SUBUNIT, SUBUNIT_INDEX, WING_POOL};
use crate::native::game::{COUNTRY, naval};
use engine_native::{ccountry, cfleet};
use engine_native_air::{cair_base, ccountry_air_container as container, cstrategic_air};
use engine_native_memory::cpdx_array::Array;
use engine_native_parts::{cair_base_layout, cair_wing_pool};
use engine_sites::Rva;
use replay_data::rows::{
    AirBaseCountryOccurrence, AirBaseRegistrationCarrierInputs, AirBaseRegistrationRow, AirWingGameScoreStatsRow,
    CarrierAirPool, CountryGameScoreInputRow, GameScoreAirSite, GameScoreFleetCount, GameScoreMultiplierRow, Recorded,
    Retired, TableRows,
};

const AIR_CONTAINER: Rva = Rva(0x4486ca8);
const TYPE_INDEX: usize = 0x58;
const MISSION_STATS: usize = 0x940;
const AIR_SUPERIORITY_INDEX: usize = 0x958;
const MISSION_STAT_STRIDE: usize = 0x278;
const AIR_SUPERIORITY_STAT: usize = 0x33 * 8;
const DEFAULT_AIR_SUPERIORITY: usize = BASE_RANGE + 40;

impl Game {
    pub(super) fn score_multipliers(&self) -> Result<TableRows> {
        let read = |site, class| {
            let pointer = self.site(site)?;
            self.check(pointer + 8, class, "native game score define mismatch")?;
            self.field(pointer, 0).map(Some)
        };
        Ok(TableRows::GameScoreMultipliers(vec![GameScoreMultiplierRow {
            total_raw: read(Rva(0x45a7bd0), Rva(0x44428d8))?,
            army_raw: read(Rva(0x45a7be0), Rva(0x4442910))?,
            navy_raw: read(Rva(0x45a7bf0), Rva(0x4442948))?,
            air_raw: read(Rva(0x45a7c00), Rva(0x4442980))?,
            industry_raw: read(Rva(0x45a7c10), Rva(0x44429b8))?,
            land_raw: read(Rva(0x45a7c20), Rva(0x44429f0))?,
            ..Default::default()
        }]))
    }

    pub(super) fn country_scores(&self, countries: Array, owners: Array) -> Result<TableRows> {
        let mut scores = Vec::new();
        for (slot, country) in self.read_slots(countries)?.into_iter().enumerate() {
            if country == 0 {
                continue;
            }
            self.check(country, COUNTRY, "native game score country type mismatch")?;
            let mut fleets = Vec::new();
            let mut navy = 0_i32;
            for fleet in self.pointers(country, ccountry::FLEETS)? {
                let handle = self.reference(fleet, naval::FLEET, cfleet::HANDLE_TYPE)?;
                let count = self.array(fleet, naval::TASK_FORCES, 8)?.count as i32;
                navy = navy.wrapping_add(count);
                fleets.push(GameScoreFleetCount {
                    fleet: handle,
                    task_forces: Some(count),
                    error: Vec::new(),
                });
            }
            let air = self.pointer(owners.data, slot * 8)?;
            let mut first_sites = Vec::new();
            let air_state = if air == 0 {
                CountryGameScoreInputRow::AIR_ABSENT
            } else {
                for site in self.pointers(air, cstrategic_air::FIRST_AIR_SITES)? {
                    let base = self.reference(site, AIR_BASE, cair_base_layout::TYPE)?;
                    let access = self.array(site, cair_base::COUNTRY_CONTAINERS, 8)?;
                    let present = slot < access.count as usize && self.pointer(access.data, slot * 8)? != 0;
                    first_sites.push(GameScoreAirSite {
                        base,
                        access: if present {
                            GameScoreAirSite::ACCESS_TRUE
                        } else {
                            GameScoreAirSite::ACCESS_FALSE
                        },
                        error: Vec::new(),
                    });
                }
                CountryGameScoreInputRow::AIR_PRESENT
            };
            scores.push(CountryGameScoreInputRow {
                country: self.field(country, ccountry::ID)?,
                army_count: Some(self.field(country, ccountry::DIVISIONS_COUNT)?),
                land_count: Some(self.field(country, ccountry::CONTROLLED_PROVINCES_COUNT)?),
                navy_count: Some(navy),
                fleets,
                first_sites,
                air_state,
                ..Default::default()
            });
        }
        scores.sort_unstable_by_key(|row| row.country);
        if scores.windows(2).any(|pair| pair[0].country == pair[1].country) {
            return Err("duplicate country in native game score roster");
        }
        Ok(TableRows::CountryGameScoreInputs(scores))
    }

    pub(super) fn wing_score<const N: usize>(&self, id: u64, body: &Block<N>) -> Result<AirWingGameScoreStatsRow> {
        let index = body.field::<i8>(AIR_SUPERIORITY_INDEX)?;
        let stat = if index == -1 {
            body.field(DEFAULT_AIR_SUPERIORITY)?
        } else {
            let address = mission_record(body.field(MISSION_STATS)?, index)?;
            self.field(address, AIR_SUPERIORITY_STAT)?
        };
        Ok(AirWingGameScoreStatsRow {
            id,
            planes: Some(body.field(PLANES)?),
            stat_raw: Some(stat),
            mission_index: Some(i32::from(index)),
            ..Default::default()
        })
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
                if self.field::<u32>(air, cstrategic_air::COUNTRY)? != owner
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

#[test]
fn recorder_oracle_native_carrier_fuel_belongs_to_the_registered_country() {
    for state in [false, true] {
        let mut row = AirBaseRegistrationRow::default();
        register_fuel(&mut row, state, 19, vec![], 38, 0);
        assert_eq!(row.fuel_demand_raw, Recorded::Value(state.then_some(38)));
        assert_eq!(row.fuel_allocated_raw, Recorded::Value(state.then_some(0)));
        let Recorded::Value(Some(carrier)) = row.carrier else {
            panic!("missing air base country");
        };
        assert_eq!(carrier.country, 19);
        assert_eq!(carrier.fuel_demand_raw, (!state).then_some(38));
        assert_eq!(carrier.fuel_allocated_raw, (!state).then_some(0));
    }
}

fn mission_record(header: [u8; 16], index: i8) -> Result<usize> {
    let index = u32::try_from(index).map_err(|_| "negative native air mission stat index")?;
    Array::from_header(header, MISSION_STAT_STRIDE)
        .and_then(|array| array.element(index, MISSION_STAT_STRIDE))
        .ok_or("native air mission stat outside roster")
}

#[test]
fn recorder_oracle_native_score_rejects_mission_stats_outside_the_live_count() {
    let mut header = [0; 16];
    header[..8].copy_from_slice(&0x1000_u64.to_le_bytes());
    header[8..12].copy_from_slice(&3_u32.to_le_bytes());
    header[12..].copy_from_slice(&2_u32.to_le_bytes());
    assert_eq!(mission_record(header, 1), Ok(0x1278));
    assert!(mission_record(header, 2).is_err());
    assert!(mission_record(header, -2).is_err());
}

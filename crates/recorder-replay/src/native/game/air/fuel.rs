use super::{AirWingRow, Array, Game, Recorded, Result, TableRows, air_mission, cgame_state};
use crate::native::game::{COUNTRY, modifiers::Modifiers};
use engine_executable::modifier_keys::AIR_FUEL_CONSUMPTION_FACTOR;
use engine_native_air::air_fuel_inputs as fuel;
use engine_native_parts::modifier_definition::Operands;
use engine_sites::Rva;

const WEIGHT: Rva = Rva(0x45b2758);
const WEIGHT_TYPE: Rva = Rva(0x4463d80);
const COSTS: Rva = Rva(0x45b2738);
const COSTS_TYPE: Rva = Rva(0x4463d48);

struct Costs {
    weight: i64,
    missions: [i64; fuel::MAXIMUM_MISSIONS],
    maximum: i64,
}

impl Costs {
    fn current(&self, wing: &AirWingRow, modified: Option<i64>) -> Option<i64> {
        let Recorded::Value(Some(mission)) = wing.fuel_current_type else {
            return None;
        };
        if mission == 0 {
            let training = wing.mission_mask & air_mission::TRAINING_MASK != 0
                && wing.eligibility_veto == 0
                && wing.eligibility_counter <= wing.eligibility_limit
                && wing.planes > 0;
            return (!training).then_some(0);
        }
        let mission = u32::try_from(mission).ok()?;
        if !mission.is_power_of_two()
            || (wing.mission_region.is_some() && wing.fuel_context_mode != Recorded::Value(Some(2)))
        {
            return None;
        }
        let Recorded::Value(Some(count)) = wing.fuel_effective_aircraft else {
            return None;
        };
        let cost = self.missions.get(mission.trailing_zeros() as usize)?;
        Some(fuel::current_term(
            modified?,
            self.weight,
            i64::from(count).wrapping_mul(*cost),
        ))
    }
}

pub(super) struct Fuel<'a> {
    game: &'a Game,
    countries: Array,
    links: Array,
    modifier: Operands,
    costs: Costs,
}

impl<'a> Fuel<'a> {
    pub(super) fn read(game: &'a Game, state: usize, countries: Array) -> Result<Self> {
        let weight = game.site(WEIGHT)?;
        game.check(weight + 8, WEIGHT_TYPE, "native air fuel cost multiplier type mismatch")?;
        let costs = game.site(COSTS)?;
        game.check(costs + 24, COSTS_TYPE, "native mission fuel costs type mismatch")?;
        let array = game.array(costs, 0, 8)?;
        if array.count < fuel::MAXIMUM_MISSIONS as u32 {
            return Err("native air mission fuel costs incomplete");
        }
        let mut missions = [0_i64; fuel::MAXIMUM_MISSIONS];
        for (index, cost) in missions.iter_mut().enumerate() {
            *cost = game.field(array.data, index * 8)?;
        }
        let modifier = Modifiers::read(game)?.operands(
            game,
            AIR_FUEL_CONSUMPTION_FACTOR,
            b"MODIFIER_AIR_FUEL_CONSUMPTION_FACTOR",
        )?;
        Ok(Self {
            game,
            countries,
            links: game.array(state, cgame_state::COUNTRY_LINKS, 4)?,
            modifier,
            costs: Costs {
                weight: game.field(weight, 0)?,
                maximum: missions.iter().copied().fold(0, i64::max),
                missions,
            },
        })
    }

    fn modified(&self, wing: &AirWingRow) -> Result<i64> {
        if wing.ace != 0 {
            return Err("native carrier ace fuel modifier unavailable");
        }
        let Recorded::Value(Some(base)) = wing.fuel_base_raw else {
            return Err("native carrier base fuel unavailable");
        };
        let owner = if wing.country_override > 0 {
            wing.country_override as u32
        } else {
            wing.owner
        };
        let link = self
            .links
            .element(owner, 4)
            .ok_or("native carrier owner link missing")?;
        let slot = self.game.field(link, 0)?;
        let entry = self
            .countries
            .element(slot, 8)
            .ok_or("native carrier owner slot missing")?;
        let country = self.game.pointer(entry, 0)?;
        self.game
            .check(country, COUNTRY, "native carrier fuel country type mismatch")?;
        let [factor] = self
            .game
            .country_modifiers(country, [AIR_FUEL_CONSUMPTION_FACTOR], [self.modifier])?;
        Ok(fuel::modified_base(base, 0, factor))
    }

    pub(super) fn capture(&self, wings: &[AirWingRow], tables: &mut [TableRows]) {
        let Some(TableRows::AirBaseRegistrations(rows)) = tables
            .iter_mut()
            .find(|table| matches!(table, TableRows::AirBaseRegistrations(_)))
        else {
            return;
        };
        for row in rows {
            let Recorded::Value(Some(inputs)) = &mut row.carrier else {
                continue;
            };
            if inputs.fuel_demand_raw.is_none() {
                continue;
            }
            let Some(pools) = &mut inputs.pools else { continue };
            for pool in pools {
                let start = pool.wing_start as usize;
                let Some(ids) = row.wings.get(start..start + pool.wing_count as usize) else {
                    continue;
                };
                let mut maximum = Some(0_i64);
                let mut current = Some(0_i64);
                for id in ids {
                    let wing = wings
                        .binary_search_by_key(id, |wing| wing.id)
                        .ok()
                        .map(|index| &wings[index])
                        .filter(|wing| wing.air_base == row.base && wing.owner == inputs.country);
                    let Some(wing) = wing else {
                        current = None;
                        maximum = None;
                        break;
                    };
                    let modified = self.modified(wing).ok();
                    current = current
                        .zip(self.costs.current(wing, modified))
                        .map(|(sum, term)| sum.wrapping_add(term));
                    maximum = maximum.zip(modified).map(|(sum, base)| {
                        sum.wrapping_add(fuel::maximum_term(
                            wing.planes,
                            base,
                            self.costs.weight,
                            self.costs.maximum,
                        ))
                    });
                }
                pool.current_fuel_raw = current;
                pool.maximum_fuel_raw = maximum;
            }
        }
    }
}

#[test]
fn recorder_oracle_native_carrier_current_distinguishes_idle_from_unobserved_consumption() {
    let costs = Costs {
        weight: 100_000,
        missions: [50_000; fuel::MAXIMUM_MISSIONS],
        maximum: 50_000,
    };
    let mut wing = AirWingRow {
        planes: 7,
        fuel_current_type: Recorded::Value(Some(0)),
        ..Default::default()
    };
    assert_eq!(costs.current(&wing, None), Some(0));
    wing.mission_mask = air_mission::TRAINING_MASK;
    assert_eq!(costs.current(&wing, Some(100_000)), None);
    wing.fuel_current_type = Recorded::Value(Some(2));
    wing.fuel_effective_aircraft = Recorded::Value(Some(3));
    assert_eq!(costs.current(&wing, Some(100_000)), Some(150_000));
    wing.mission_region = Some(9);
    assert_eq!(costs.current(&wing, Some(100_000)), None);
    wing.fuel_context_mode = Recorded::Value(Some(2));
    assert_eq!(costs.current(&wing, Some(100_000)), Some(150_000));
}

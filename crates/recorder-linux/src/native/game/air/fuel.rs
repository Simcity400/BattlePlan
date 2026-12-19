use super::{
    AirWingRow, Array, Game, Recorded, Result, TableRows, air_mission, cgame_state,
    creference_registry, rosters,
};
use crate::native::game::{
    modifiers::{COUNTRY_MODIFIERS, Modifiers},
    naval,
};
use engine_executable::modifier_keys::{ACE_EFFECTIVENESS_FACTOR, AIR_FUEL_CONSUMPTION_FACTOR};
use engine_native::{ccountry, cship, modifier_accumulator, modifier_definition::Operands};
use engine_native_air::{air_fuel_inputs as fuel, cace};
use engine_native_parts::{
    air_fuel_defines::TRAINING_COST_INDEX, cair_base_layout, cair_wing_pool,
};
use engine_sites::Rva;
use game_base::fuel_demand::{AirInputs, Modifier};
use replay_data::rows::FuelDemandContext;
use std::{cell::OnceCell, collections::HashMap};

const WEIGHT: Rva = Rva(0x45b2758);
const WEIGHT_TYPE: Rva = Rva(0x4463d80);
const COSTS: Rva = Rva(0x45b2738);
const COSTS_TYPE: Rva = Rva(0x4463d48);
const NIGHT: Rva = Rva(0x45b2038);
const NIGHT_TYPE: Rva = Rva(0x4462570);
const ACE_COUNT: Rva = Rva(0x45b22e8);
const ACE_COUNT_TYPE: Rva = Rva(0x4462ea0);
const ACE_CAP: Rva = Rva(0x45b22f8);
const ACE_CAP_TYPE: Rva = Rva(0x4462ed8);
const THRESHOLDS: Rva = Rva(0x45b22c8);
const THRESHOLDS_TYPE: Rva = Rva(0x4462e68);
const SUBTYPE_CAPACITIES: usize = 0x5f0;

pub(in crate::native::game) struct Fuel<'a> {
    game: &'a Game,
    state: usize,
    countries: Array,
    links: Result<Array>,
    modifier: Result<Operands>,
    weight: OnceCell<Result<i64>>,
    costs: OnceCell<Result<Array>>,
    maximum: OnceCell<Result<i64>>,
    forecasts: HashMap<u32, Result<(u32, [i64; 24])>>,
}

impl<'a> Fuel<'a> {
    pub(in crate::native::game) fn read(game: &'a Game, state: usize, countries: Array) -> Self {
        Self {
            game,
            state,
            countries,
            links: game.array(state, cgame_state::COUNTRY_LINKS, 4),
            modifier: Modifiers::read(game).and_then(|modifiers| {
                modifiers.operands(
                    game,
                    AIR_FUEL_CONSUMPTION_FACTOR,
                    b"MODIFIER_AIR_FUEL_CONSUMPTION_FACTOR",
                )
            }),
            forecasts: HashMap::new(),
            costs: OnceCell::new(),
            weight: OnceCell::new(),
            maximum: OnceCell::new(),
        }
    }

    fn costs(&self) -> Result<Array> {
        *self.costs.get_or_init(|| {
            let costs = self.game.site(COSTS)?;
            self.game.check(
                costs + 24,
                COSTS_TYPE,
                "native mission fuel costs type mismatch",
            )?;
            self.game.array(costs, 0, 8)
        })
    }

    fn weight(&self) -> Result<i64> {
        *self.weight.get_or_init(|| self.scalar(WEIGHT, WEIGHT_TYPE))
    }

    fn maximum_cost(&self) -> Result<i64> {
        *self
            .maximum
            .get_or_init(|| fuel::maximum_mission_cost(self.game, self.costs()?))
    }

    fn scalar(&self, value: Rva, class: Rva) -> Result<i64> {
        let address = self.game.site(value)?;
        self.game
            .check(address + 8, class, "native carrier fuel define mismatch")?;
        self.game.field(address, 0)
    }

    fn operand(&self, address: usize, key: u32, definition: Operands) -> Result<Modifier> {
        let value = modifier_accumulator::lookup_requested_at(self.game, address, key)?;
        Ok(Modifier {
            raw: (value.present && definition.enabled()).then_some(value.raw),
            present: value.present,
            effective: definition.effective(value.raw),
        })
    }

    fn ace_term(&self, inputs: &mut AirInputs) -> Result<i64> {
        let game = self.game;
        let Some(ace) = creference_registry::resolve_linux(game, &game.image, inputs.ace)? else {
            return Ok(0);
        };
        game.check(ace, rosters::ACE, "native carrier ace type mismatch")?;
        if game.field::<u64>(ace, cace::REFERENCE)? != inputs.ace {
            return Err("native carrier ace identity mismatch");
        }
        inputs.ace_alive = game.field(ace, rosters::ALIVE)?;
        if inputs.ace_alive == 0 {
            return Ok(0);
        }
        inputs.ace_modifier = self.operand(
            ace + cace::MODIFIERS,
            AIR_FUEL_CONSUMPTION_FACTOR,
            self.modifier?,
        )?;
        inputs.ace_assigned_wing = game.field(ace, rosters::WING)?;
        inputs.ace_assigned_planes = game
            .resolve_wing(inputs.ace_assigned_wing)?
            .map(|wing| game.field::<i32>(wing, super::PLANES))
            .transpose()?;
        let count = if let Some(planes) = inputs.ace_assigned_planes.filter(|&count| count != 0) {
            inputs.ace_count = self.scalar(ACE_COUNT, ACE_COUNT_TYPE)?;
            inputs.ace_cap = self.scalar(ACE_CAP, ACE_CAP_TYPE)?;
            fuel::ace_count_factor(planes, inputs.ace_count, inputs.ace_cap)
        } else {
            engine_native_parts::air_fuel_defines::FIXED_SCALE
        };
        let owner = game.pointer(ace, rosters::ACE_OWNER)?;
        let slot = game.air_slot(self.links?, game.field(owner, ccountry::ID)?)?;
        if game.air_country(self.countries, slot)? != owner {
            return Err("native carrier ace owner mismatch");
        }
        let definition =
            Modifiers::read(game)?.registered_operands(game, ACE_EFFECTIVENESS_FACTOR)?;
        inputs.ace_country_modifier = self.operand(
            owner + COUNTRY_MODIFIERS,
            ACE_EFFECTIVENESS_FACTOR,
            definition,
        )?;
        Ok(fuel::ace_term(
            inputs.ace_modifier.effective,
            count,
            inputs.ace_country_modifier.effective,
        ))
    }

    fn modified(&self, wing: &AirWingRow, inputs: &mut AirInputs) -> Result<i64> {
        let Recorded::Value(Some(base)) = wing.fuel_base_raw else {
            return Err("native carrier base fuel unavailable");
        };
        inputs.base_fuel = base;
        inputs.ace = wing.ace;
        let ace = self.ace_term(inputs)?;
        let slot = self.game.air_slot(self.links?, owner(wing))?;
        let country = self.game.air_country(self.countries, slot)?;
        inputs.country_modifier = self.operand(
            country + COUNTRY_MODIFIERS,
            AIR_FUEL_CONSUMPTION_FACTOR,
            self.modifier?,
        )?;
        Ok(fuel::modified_base(
            base,
            ace,
            inputs.country_modifier.effective,
        ))
    }

    fn capacity(&self, wing: &AirWingRow) -> Result<i32> {
        let game = self.game;
        let base = creference_registry::resolve_linux(game, &game.image, wing.air_base)?
            .ok_or("native carrier training base missing")?;
        if game.reference(base, super::AIR_BASE, cair_base_layout::TYPE)? != wing.air_base {
            return Err("native carrier training base identity mismatch");
        }
        let kind = if game.pointer(base, super::BASE_STATE)? == 0 {
            let handle = game.field(base, cair_base_layout::HOST_REFERENCE)?;
            let host = creference_registry::resolve_linux(game, &game.image, handle)?
                .ok_or("native training carrier missing")?;
            if game.reference(host, naval::SHIP, cship::HANDLE_TYPE)? != handle {
                return Err("native training carrier identity mismatch");
            }
            game.carrier_capacity_kind(host)?
        } else {
            0
        };
        let pointer = game
            .resolve_wing(wing.id)?
            .ok_or("native training wing missing")?;
        let pool = game.pointer(pointer, super::WING_POOL)?;
        game.check(pool, super::POOL, "native training pool type mismatch")?;
        let definition = game.pointer(pool, cair_wing_pool::DEFINITION)?;
        game.check(
            definition,
            super::SUBUNIT,
            "native training subtype mismatch",
        )?;
        let flags = game.field::<u64>(definition, super::AIR_FLAGS)?;
        if flags & (1_u64 << 33) != 0 {
            return game.field(base, super::CAPACITY);
        }
        if flags & 0x1f_0037_fc00 == 0 {
            return Err("native training subtype is not air");
        }
        game.field(definition, SUBTYPE_CAPACITIES + kind as usize * 4)
    }

    fn training_allowed(&self, wing: &AirWingRow, inputs: &mut AirInputs) -> Result<bool> {
        inputs.mask = wing.mission_mask;
        if inputs.mask & air_mission::TRAINING_MASK == 0 {
            return Ok(false);
        }
        inputs.veto = wing.eligibility_veto;
        if inputs.veto != 0 {
            return Ok(false);
        }
        inputs.counter = wing.eligibility_counter;
        inputs.limit = wing.eligibility_limit;
        if inputs.counter > inputs.limit {
            return Ok(false);
        }
        inputs.override_reference = wing.base_override;
        if inputs.override_reference != 0 {
            inputs.override_resolved = match wing.fuel_override_resolved {
                Recorded::Value(Some(value)) => value != 0,
                _ => creference_registry::resolve_linux(
                    self.game,
                    &self.game.image,
                    wing.base_override,
                )?
                .is_some(),
            };
            if inputs.override_resolved {
                return Ok(false);
            }
        }
        inputs.planes = wing.planes;
        if inputs.planes <= 0 {
            return Ok(false);
        }
        let Recorded::Value(Some(class)) = wing.fuel_capacity_class else {
            return Err("native carrier training capacity class unavailable");
        };
        let thresholds = self.game.site(THRESHOLDS)?;
        self.game.check(
            thresholds + 24,
            THRESHOLDS_TYPE,
            "native training thresholds mismatch",
        )?;
        let table = self.game.array(thresholds, 0, 8)?;
        inputs.capacity_threshold = fuel::table_value(self.game, table, class)?;
        inputs.capacity_divisor = self.capacity(wing)?;
        Ok(fuel::capacity_gate(
            inputs.planes,
            inputs.capacity_divisor,
            inputs.capacity_threshold,
        ))
    }

    fn mission(&self, wing: &AirWingRow) -> Result<AirInputs> {
        let Recorded::Value(Some(mission)) = wing.fuel_current_type else {
            return Err("native air fuel mission unavailable");
        };
        let mut inputs = AirInputs {
            mission_first: u32::try_from(mission)
                .map_err(|_| "negative native air fuel mission")?,
            ..Default::default()
        };
        let index = if mission == 0 {
            if !self.training_allowed(wing, &mut inputs)? {
                return Ok(inputs);
            }
            TRAINING_COST_INDEX
        } else {
            let Recorded::Value(Some(count)) = wing.fuel_effective_aircraft else {
                return Err("native air fuel active count unavailable");
            };
            inputs.active_count = count;
            (31 - inputs.mission_first.leading_zeros()) as usize
        };
        inputs.reached = true;
        inputs.mission_selected = inputs.mission_first;
        inputs.mission_cost = fuel::table_value(self.game, self.costs()?, index as i32)?;
        inputs.air_weight = self.weight()?;
        let Recorded::Value(Some(mode)) = wing.fuel_context_mode else {
            return Err("native air fuel day and night mode unavailable");
        };
        inputs.period = u8::try_from(mode).map_err(|_| "invalid native air fuel period")?;
        inputs.region = wing.mission_region;
        if inputs.region.is_some() && inputs.period != 2 {
            inputs.context_thresholds = [self.scalar(NIGHT, NIGHT_TYPE)?; 24];
        }
        Ok(inputs)
    }

    pub(in crate::native::game) fn demand(
        &mut self,
        wing: &AirWingRow,
        contexts: &mut Vec<FuelDemandContext>,
    ) -> Result<(AirInputs, Option<u32>)> {
        let mut inputs = self.mission(wing)?;
        if inputs.reached {
            self.modified(wing, &mut inputs)?;
        }
        let Some(region) = inputs.region.filter(|_| inputs.period != 2) else {
            return Ok((inputs, None));
        };
        let (count, sums) = (*self
            .forecasts
            .entry(region)
            .or_insert_with(|| self.game.forecast(self.state, region)))?;
        inputs.context_counts = [count as i32; 24];
        let index = contexts
            .iter()
            .position(|row| row.region == region)
            .unwrap_or_else(|| {
                let next = contexts.len();
                contexts.push(FuelDemandContext { region, sums });
                next
            });
        Ok((inputs, Some(index as u32)))
    }

    fn current(&self, wing: &AirWingRow, modified: Option<i64>) -> Option<i64> {
        let inputs = self.mission(wing).ok()?;
        if !inputs.reached {
            return Some(0);
        }
        let count = if inputs.mission_selected == 0 {
            inputs.planes
        } else if inputs.mission_selected.is_power_of_two() {
            inputs.active_count
        } else {
            return None;
        };
        let amount = fuel::current_term(
            modified?,
            inputs.air_weight,
            i64::from(count).wrapping_mul(inputs.mission_cost),
        );
        if let Some(region) = inputs.region
            && inputs.period != 2
        {
            let nights = self
                .game
                .forecast_nights(self.state, region, inputs.context_thresholds[0])
                .ok()?;
            return Some(fuel::period_term(amount, inputs.period, nights));
        }
        Some(amount)
    }

    pub(in crate::native::game) fn registered_wing<'w>(
        &self,
        wings: &'w [AirWingRow],
        reference: u64,
        base: u64,
        slot: u32,
        country: u32,
    ) -> Result<&'w AirWingRow> {
        let index = wings
            .binary_search_by_key(&reference, |wing| wing.id)
            .map_err(|_| "native fuel wing missing")?;
        let wing = &wings[index];
        if wing.air_base != base
            || (wing.owner != country && self.game.air_slot(self.links?, wing.owner)? != slot)
        {
            return Err("native fuel wing registration mismatch");
        }
        Ok(wing)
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
            let Some(pools) = &mut inputs.pools else {
                continue;
            };
            for pool in pools {
                let start = pool.wing_start as usize;
                let Some(ids) = row.wings.get(start..start + pool.wing_count as usize) else {
                    continue;
                };
                let mut maximum = Some(0_i64);
                let mut current = Some(0_i64);
                for &id in ids {
                    let Ok(wing) =
                        self.registered_wing(wings, id, row.base, row.slot, inputs.country)
                    else {
                        current = None;
                        maximum = None;
                        break;
                    };
                    let modified = self.modified(wing, &mut AirInputs::default()).ok();
                    current = current
                        .zip(self.current(wing, modified))
                        .map(|(sum, term)| sum.wrapping_add(term));
                    maximum = maximum.zip(modified).and_then(|(sum, base)| {
                        Some(sum.wrapping_add(fuel::maximum_term(
                            wing.planes,
                            base,
                            self.weight().ok()?,
                            self.maximum_cost().ok()?,
                        )))
                    });
                }
                pool.current_fuel_raw = current;
                pool.maximum_fuel_raw = maximum;
            }
        }
    }
}

pub(in crate::native::game) fn owner(wing: &AirWingRow) -> u32 {
    if wing.country_override > 0 {
        wing.country_override as u32
    } else {
        wing.owner
    }
}

pub(in crate::native::game) fn owners(game: &Game, state: usize) -> Result<Vec<usize>> {
    let manager = game.pointer(state, super::AIR_MANAGER)?;
    game.check(
        manager,
        super::MANAGER,
        "native fuel air manager type mismatch",
    )?;
    game.slots(manager, super::COUNTRY_LIST)
}

use super::{Block, Clock, Game, Result, commands::HUMAN_AI, modifiers::FEATURE_FLAGS, weather};
use engine_native::{cgame_state, creference_registry, cweather_manager};
use engine_native_memory::{memory::Raw, read};
use engine_sites::{Rva, linux};
use replay_data::rows::{
    ClockRow, MovementDefines, PacketHour, PoliticalRuntimeScalars, Recorded::Value,
    SimulationFeatureRow, TableRows,
};

const DEBUG_CURRENT_REF_ID: Rva = Rva(0x45be658);
const ORDER_INDEX: Rva = Rva(0x454f5f4);
const FRONT_INDEX: Rva = Rva(0x454f5f8);
const THEATRE_INDEX: Rva = Rva(0x454f5fc);
const MULTIPLAYER_RANDOM_COUNT: Rva = Rva(0x45d4d08);
const LAND_COMBAT_ID: usize = 0x738;
const NAVY_ID: usize = 0x73c;
const DECISION_FAST_REMOVE: Rva = Rva(0x45a1793);

impl Game {
    fn simulation_value<T: Raw>(&self, site: Rva) -> Option<T> {
        read(self, self.image.at(site)?)
    }

    pub(super) fn shared_allocations(&self, last: u32, current: u32) -> Vec<(u32, Rva)> {
        (last..current)
            .map_while(|previous| {
                let serial = previous + 1;
                let handle =
                    (u64::from(serial) << 32) | u64::from(creference_registry::MID_TYPE_LIMIT);
                let pointer =
                    creference_registry::resolve_linux(self, &self.image, handle).ok()??;
                if self.field::<u64>(pointer, 8).ok()? != handle {
                    return None;
                }
                let class = self.image.which(self.pointer(pointer, 0).ok()?)?;
                Some((serial, class))
            })
            .collect()
    }

    pub(super) fn allocation_counters(&self, clock: &Clock) -> ClockRow {
        ClockRow {
            debug_current_ref_id: self.simulation_value(DEBUG_CURRENT_REF_ID),
            unit: self.simulation_value(linux::NEXT_UNIT_ID),
            order_index: self.simulation_value(ORDER_INDEX),
            front_index: self.simulation_value(FRONT_INDEX),
            theatre_index: self.simulation_value(THEATRE_INDEX),
            theater_group_index: self.simulation_value(linux::THEATER_GROUP_INDEX),
            military_deployment_line_index: self
                .simulation_value(linux::MILITARY_DEPLOYMENT_LINE_INDEX),
            military_deployment_conveyor_index: self
                .simulation_value(linux::MILITARY_DEPLOYMENT_CONVEYOR_INDEX),
            equipment_variant_index: self.simulation_value(linux::EQUIPMENT_VARIANT_INDEX),
            country_leader_index: self.simulation_value(linux::COUNTRY_LEADER_INDEX),
            navy_id: self.field(clock.state, NAVY_ID).ok(),
            land_combat_id: self.field(clock.state, LAND_COMBAT_ID).ok(),
            multiplayer_random_count: self.simulation_value(MULTIPLAYER_RANDOM_COUNT),
            ..clock.row.clone()
        }
    }

    pub(super) fn scalar_define<T: Raw>(&self, value: Rva, registry: Rva) -> Option<T> {
        let entry = Block::<16>::read(self, self.image.at(value)?).ok()?;
        if entry.pointer(8).ok()? != self.image.at(registry)? {
            return None;
        }
        entry.field(0).ok()
    }

    fn runtime_scalars(&self) -> PoliticalRuntimeScalars {
        PoliticalRuntimeScalars {
            sample_hour: PacketHour::Host,
            river_small: self.scalar_define(Rva(0x45b09c8), Rva(0x445dbf0)),
            river_large: self.scalar_define(Rva(0x45b09d8), Rva(0x445dc28)),
            night: self.scalar_define(Rva(0x45b0d58), Rva(0x445e868)),
            fort: self.scalar_define(Rva(0x45b0a38), Rva(0x445dd78)),
            move_strength_threshold: self.simulation_value(linux::MOVE_STRENGTH_THRESHOLD),
            move_organisation_threshold: self.simulation_value(linux::MOVE_ORGANISATION_THRESHOLD),
        }
    }

    pub(super) fn movement_defines(&self) -> MovementDefines {
        MovementDefines {
            out_of_supply_speed: self.scalar_define(Rva(0x45b0e18), Rva(0x445eb08)),
            retreat_speed: self.scalar_define(Rva(0x45b0e58), Rva(0x445ebe8)),
            withdrawal_speed: self.scalar_define(Rva(0x45b0e68), Rva(0x445ec20)),
            out_of_fuel_speed: self.scalar_define(Rva(0x45b1b98), Rva(0x4461658)),
            fuel_capacity_scale: self.scalar_define(Rva(0x45b1ac8), Rva(0x4461380)),
            supply_days: self
                .scalar_define::<i32>(Rva(0x45b0df8), Rva(0x445ea98))
                .map(i64::from),
            supply_grace: self
                .scalar_define::<i32>(Rva(0x45b0dc8), Rva(0x445e9f0))
                .map(i64::from),
            air_speed: self.scalar_define(Rva(0x45b0a98), Rva(0x445dec8)),
            air_defense_denominator: self.scalar_define(Rva(0x45b1618), Rva(0x4460660)),
            air_defense_reduction: self.scalar_define(Rva(0x45b1608), Rva(0x4460628)),
            out_of_supply_attrition: self.scalar_define(Rva(0x45b0e08), Rva(0x445ead0)),
        }
    }

    fn weather_suspend(&self, state: usize) -> Result<[u8; 2]> {
        let manager = self.pointer(state, weather::WEATHER_MANAGER)?;
        self.check(
            manager,
            weather::MANAGER,
            "native weather manager type mismatch",
        )?;
        self.field(manager, cweather_manager::SUSPEND_FLAGS)
    }

    pub(super) fn simulation_features(&self, state: usize) -> Result<TableRows> {
        let extent = self
            .array(state, cgame_state::STATES, 8)
            .ok()
            .map(|states| states.count);
        Ok(TableRows::SimulationFeatures(vec![SimulationFeatureRow {
            dlc_mask: self.field(self.site(FEATURE_FLAGS)?, 0)?,
            human_ai: self.field(self.site(HUMAN_AI)?, 0)?,
            state_array_len: Value(extent),
            weather_suspend: Value(self.weather_suspend(state).ok()),
            instant_decisions: Value(self.simulation_value(DECISION_FAST_REMOVE)),
            runtime_scalars: Value(self.runtime_scalars()),
            movement_defines: Value(self.movement_defines()),
        }]))
    }
}

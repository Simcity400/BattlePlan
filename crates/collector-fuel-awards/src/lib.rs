
use collector_hooks::hook;
use collector_lifetime::world_lifetime;
use collector_observers::output_log;
use collector_primitives::country_slots as country_scale;
use collector_primitives::raw_memory;
use collector_primitives::table_capture;
#[cfg(feature = "callback_profile")]
use collector_status::status;
use collector_timing::hook_timing;

pub mod fuel_awards;
pub mod tables;

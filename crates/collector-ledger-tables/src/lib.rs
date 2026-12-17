
use collector_lifetime::world_lifetime;
use collector_primitives::clock;
use collector_primitives::table_capture;
use collector_projection::table_conversion;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod air_losses;
pub mod building_bombing;
pub mod combat_engagement_refreshes;
pub mod event_feed;
pub mod market;
pub mod nuclear_strikes;


pub mod cadence;
#[doc(hidden)]
pub mod checkpoint;
pub use replay_rows::{codec, day_night, display, fixed_point};
pub use replay_rows_events::event_feed_rows;
pub use replay_rows_land::naval_trees;
pub use replay_rows_weather::temperature;
pub mod country_flags;
pub mod format;
pub mod identity;
pub mod intel_estimates;
#[doc(hidden)]
pub mod measurement;
pub mod military_aid;
#[doc(hidden)]
pub mod ops {
    pub use replay_rows_economy::ops::*;
    pub use replay_rows_world::ops::*;
    pub use replay_rows_events::ops::*;
    pub use replay_rows_air::ops::*;
    pub use replay_rows_naval::ops::*;
    pub use replay_rows_weather::ops::*;
    pub use replay_rows_land::ops::*;
    pub use replay_rows_presentation::ops::*;
    pub use replay_rows_wars::ops::*;
    pub use replay_rows_derived::ops::*;
    pub use replay_rows_projects::ops::*;
    pub use replay_rows_intelligence::ops::*;
    pub use replay_rows_politics::ops::*;
    pub mod fixtures {
        #[cfg(feature = "test-support")]
        pub use {
            replay_rows_economy::ops::fixtures::*,
            replay_rows_world::ops::fixtures::*,
            replay_rows_events::ops::fixtures::*,
            replay_rows_air::ops::fixtures::*,
            replay_rows_naval::ops::fixtures::*,
            replay_rows_weather::ops::fixtures::*,
            replay_rows_land::ops::fixtures::*,
            replay_rows_presentation::ops::fixtures::*,
            replay_rows_wars::ops::fixtures::*,
            replay_rows_derived::ops::fixtures::*,
            replay_rows_projects::ops::fixtures::*,
            replay_rows_intelligence::ops::fixtures::*,
            replay_rows_politics::ops::fixtures::*,
        };
    }
}
pub mod rows;
pub mod scope;
pub mod sliced;
#[doc(hidden)]
pub use replay_rows::value;
pub mod witness;

pub use replay_rows::{BranchId, FORMAT_VERSION, Hour, SessionId};
pub const MAX_RECORD_BYTES: usize = 1 << 30;

pub mod country_stability;
pub mod war_participation;

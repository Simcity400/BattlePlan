
pub mod kit;
pub mod air;
pub mod derived;
pub mod economy;
pub mod events;
pub mod intelligence;
pub mod land;
pub mod naval;
pub mod politics;
pub mod presentation;
pub mod projects;
pub mod wars;
pub mod weather;
pub mod world;
pub mod cadence;
#[doc(hidden)]
pub mod checkpoint;
pub use crate::kit::{codec, day_night, display, fixed_point};
pub use crate::events::event_feed_rows;
pub use crate::land::naval_trees;
pub use crate::weather::temperature;
pub mod country_flags;
pub mod format;
pub mod identity;
pub mod intel_estimates;
#[doc(hidden)]
pub mod measurement;
pub mod military_aid;
#[doc(hidden)]
pub mod ops {
    pub use crate::economy::ops::*;
    pub use crate::world::ops::*;
    pub use crate::events::ops::*;
    pub use crate::air::ops::*;
    pub use crate::naval::ops::*;
    pub use crate::weather::ops::*;
    pub use crate::land::ops::*;
    pub use crate::presentation::ops::*;
    pub use crate::wars::ops::*;
    pub use crate::derived::ops::*;
    pub use crate::projects::ops::*;
    pub use crate::intelligence::ops::*;
    pub use crate::politics::ops::*;
    pub mod fixtures {
        #[cfg(feature = "test-support")]
        pub use {
            crate::economy::ops::fixtures::*,
            crate::world::ops::fixtures::*,
            crate::events::ops::fixtures::*,
            crate::air::ops::fixtures::*,
            crate::naval::ops::fixtures::*,
            crate::weather::ops::fixtures::*,
            crate::land::ops::fixtures::*,
            crate::presentation::ops::fixtures::*,
            crate::wars::ops::fixtures::*,
            crate::derived::ops::fixtures::*,
            crate::projects::ops::fixtures::*,
            crate::intelligence::ops::fixtures::*,
            crate::politics::ops::fixtures::*,
        };
    }
}
pub mod rows;
pub mod scope;
pub mod sliced;
#[doc(hidden)]
pub use crate::kit::value;
pub mod witness;

pub use crate::kit::{BranchId, FORMAT_VERSION, Hour, SessionId};
pub const MAX_RECORD_BYTES: usize = 1 << 30;

pub mod country_stability;
pub mod war_participation;

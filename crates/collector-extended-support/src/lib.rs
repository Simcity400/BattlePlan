
use collector_primitives::clock;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod demand;
pub mod distribution;
pub mod hourly;
pub mod outcomes;

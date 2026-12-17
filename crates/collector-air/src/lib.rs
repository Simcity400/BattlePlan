#![recursion_limit = "512"]

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod air_base_changes;
pub mod crew;
pub mod extended;
pub mod sizing;


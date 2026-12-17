#![recursion_limit = "512"]

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod division_census;
pub mod extended;
pub mod orders;
pub mod orders_parts;
pub mod province_unit_changes;



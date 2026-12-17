#![recursion_limit = "512"]

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod acquisition_gather;
pub mod acquisition_states;
pub mod acquisition_wars;
pub mod extended;
pub mod scripted_maps;

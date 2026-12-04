#![cfg(all(windows, target_env = "msvc", target_arch = "x86_64"))]

mod support {
    pub mod unit_world;
}

mod fleet_names;
mod unit_scale;

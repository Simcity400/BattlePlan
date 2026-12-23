#![recursion_limit = "256"]

#[cfg(feature = "link")]
extern crate dev_dylib_app as _;

extern crate self as app_shell;

use dashboard_widgets;

#[path = "../../src/startup.rs"]
mod startup;
pub use startup::install;

pub use app_base::{args, catalogue, console, header, input, map_settings, missing, publish, style, theme_file};
pub use app_content::{art, shield_flag};
pub use app_details::{io, native};
pub use app_runtime::{dashboard, entry, export_nv12, headless, instance, map, script, shell, update_host, window};
pub use app_ui::{
    access, add_widgets, arrange, chrome, components, frame, kept, map_controls, map_gear, map_mods,
    map_rows, menu, overlay, popovers, settings_page, theme_editor, theme_library, welcome,
};

pub mod details {
    pub use app_details::details::*;
    pub mod aircraft {
        pub use app_content::aircraft_state::load_catalogue;
        pub use app_ui::aircraft::*;
    }
}

pub mod export {
    pub use app_runtime::export::*;
    pub use app_ui::export_dialog as dialog;
}

mod common;
mod acceptance;
mod agent_changes;
mod agent_cli;
mod agent_contract;
mod aircraft_picker;
mod battle_surface;
mod battle_windows;
mod camera_mode;
mod commander_dossier;
mod compaction_follower;
mod data_cli;
mod datasets_sweep;
mod detail_host;
mod export_capture;
mod export_dashboard;
mod export_job;
mod export_map;
mod export_sinks;
mod fact_windows;
mod form_rows;
mod game_clock;
mod identity;
mod live_charts;
mod map_sweep;
mod mod_stack;
mod naval_simulator;
#[cfg(windows)]
mod recording_lifecycle;
#[cfg(windows)]
mod shutdown;
mod special_project_window;
mod truncated_hour;
mod unrecognised_build;
mod widgets_sweep;

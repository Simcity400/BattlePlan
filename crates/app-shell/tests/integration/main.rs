#![recursion_limit = "256"]

mod common;
mod acceptance;
mod agent_cli;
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
mod form_rows;
mod identity;
mod map_sweep;
mod mod_stack;
#[cfg(windows)]
mod recording_lifecycle;
#[cfg(windows)]
mod shutdown;
mod special_project_window;
mod truncated_hour;
mod unrecognised_build;
mod widgets_sweep;

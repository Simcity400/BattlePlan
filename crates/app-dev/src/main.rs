#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[cfg(feature = "link")]
extern crate dev_dylib_app as _;

#[path = "../../app-shell/src/card_rows.rs"]
mod card_rows;

#[path = "../../dashboard-widgets/src/lib.rs"]
mod dashboard_widgets;

fn main() -> ExitCode {
    replay_combat::install();
    catalogue::install(&catalogue_native::REGISTRY);
    widget_frame::install();
    dashboard_widgets::install();
    app_details_ui::install(viewer_game_windows::open);
    viewer_chrome::install();
    viewer_tooltip::install();
    app_ui::install(card_rows::card_lines);
    app_runtime::entry::main()
}

#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[cfg(feature = "link")]
extern crate dev_dylib_runtime as _;

#[path = "../../dashboard-host/src/widgets.rs"]
mod widgets;

fn main() -> ExitCode {
    widget_frame::install();
    widgets::install();
    app_details_ui::install();
    viewer_chrome::install();
    viewer_tooltip::install();
    app_ui::install();
    app_runtime::entry::main()
}

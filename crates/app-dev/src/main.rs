#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[cfg(feature = "link")]
extern crate dev_dylib_runtime as _;

fn main() -> ExitCode {
    widget_frame::install();
    dashboard_host::install();
    app_details_ui::install();
    viewer_tooltip::install();
    app_ui::install();
    app_runtime::entry::main()
}

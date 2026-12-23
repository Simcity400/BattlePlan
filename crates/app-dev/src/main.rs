#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[cfg(feature = "link")]
extern crate dev_dylib_app as _;

#[path = "../../dashboard-widgets/src/lib.rs"]
mod dashboard_widgets;

#[path = "../../app-shell/src/startup.rs"]
mod startup;

fn main() -> ExitCode {
    startup::install();
    app_runtime::entry::main()
}

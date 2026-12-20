#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[cfg(feature = "link")]
extern crate dev_dylib_app as _;

mod dev;
mod startup;

#[cfg(not(feature = "link"))]
#[global_allocator]
static ALLOCATOR: engine_heap::SegmentHeap = engine_heap::SegmentHeap;

fn cli_mode() -> bool {
    if std::env::var_os("BATTLEPLAN_CLI_SHIM").is_some() {
        // SAFETY: runs at process entry before any background threads are spawned.
        unsafe { std::env::remove_var("BATTLEPLAN_CLI_SHIM") };
        return true;
    }
    std::env::args_os()
        .next()
        .and_then(|first| std::path::Path::new(&first).file_stem().map(|stem| stem == "battleplan-cli"))
        == Some(true)
}

fn main() -> ExitCode {
    #[cfg(not(feature = "link"))]
    engine_heap::return_freed_memory_promptly();
    let cli = cli_mode();
    #[cfg(target_os = "linux")]
    if !cli && std::env::args_os().skip(1).eq([std::ffi::OsString::from("--recorder")]) {
        let setup = match app_runtime::recorder_launch::panel() {
            Ok(None) => return ExitCode::SUCCESS,
            Ok(Some(panel)) => Ok(panel),
            Err(error) => Err(error.message),
        };
        let settings = app_details::io::settings_of(platform::process()).unwrap_or_default();
        return app_ui::recorder::run(setup, settings).unwrap_or_else(|failure| {
            eprintln!("{failure}");
            app_base::console::alert(&failure);
            ExitCode::FAILURE
        });
    }
    if cli || cfg!(target_os = "linux") && std::env::args_os().nth(1).is_some_and(|arg| arg == "dev") {
        app_base::console::attach();
        let mut args = std::env::args_os().skip(1).peekable();
        if args.peek().is_some_and(|first| first == "dev") {
            return dev::main(args.skip(1).collect());
        }
        startup::install();
        return app_runtime::entry::cli();
    }
    dashboard_base::stamps::start();
    dashboard_base::stamps::span("startup: install", startup::install);
    app_runtime::entry::main()
}

#![windows_subsystem = "windows"]

use dashboard_widgets;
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
    if cli_mode() {
        app_base::console::attach();
        let mut args = std::env::args_os().skip(1).peekable();
        if args.peek().is_some_and(|first| first == "dev") {
            return dev::main(args.skip(1).collect());
        }
        startup::install();
        return app_runtime::entry::cli(args.collect());
    }
    dashboard_base::stamps::start();
    dashboard_base::stamps::span("startup: install", startup::install);
    app_runtime::entry::main()
}

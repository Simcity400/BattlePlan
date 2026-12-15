#![windows_subsystem = "windows"]

use std::process::ExitCode;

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
    engine_heap::return_freed_memory_promptly();
    let cli = cli_mode();
    #[cfg(target_os = "linux")]
    if !cli && std::env::args_os().skip(1).eq([std::ffi::OsString::from("--recorder")]) {
        return app_runtime::proton::panel().unwrap_or_else(|failure| {
            app_shell::console::show(app_shell::console::Stream::Err, &failure.message);
            ExitCode::FAILURE
        });
    }
    if cli || cfg!(target_os = "linux") && std::env::args_os().nth(1).is_some_and(|arg| arg == "dev") {
        app_shell::console::attach();
        let mut args = std::env::args_os().skip(1).peekable();
        if args.peek().is_some_and(|first| first == "dev") {
            return app_shell::dev::main(args.skip(1).collect());
        }
        return app_shell::entry::cli();
    }
    app_shell::entry::main()
}

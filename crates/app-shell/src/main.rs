#![windows_subsystem = "windows"]

use std::process::ExitCode;

// The linked test app exchanges allocations with the dev DLLs, which use Rust's default allocator.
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
        app_shell::console::attach();
        let mut args = std::env::args_os().skip(1).peekable();
        if args.peek().is_some_and(|first| first == "dev") {
            return app_shell::dev::main(args.skip(1).collect());
        }
        return app_shell::entry::cli();
    }
    app_shell::entry::main()
}

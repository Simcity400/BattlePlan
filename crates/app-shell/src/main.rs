#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

fn main() -> ExitCode {
    let named = std::env::args_os().next().and_then(|first| std::path::Path::new(&first).file_stem().map(|stem| stem == "battleplan-cli"));
    if named == Some(true) {
        return app_shell::entry::cli();
    }
    app_shell::entry::main()
}

#![windows_subsystem = "windows"]

use std::process::ExitCode;

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

fn main() -> ExitCode {
    app_shell::entry::main()
}

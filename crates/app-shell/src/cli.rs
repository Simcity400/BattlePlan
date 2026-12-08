use std::process::ExitCode;

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1).peekable();
    if args.peek().is_some_and(|first| first == "dev") {
        return app_shell::dev::main(args.skip(1).collect());
    }
    app_shell::entry::cli()
}

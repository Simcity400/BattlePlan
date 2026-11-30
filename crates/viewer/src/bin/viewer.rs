
#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

fn main() -> std::process::ExitCode {
    shader_pipeline::cache::persist_in_user_cache();
    viewer::cli()
}

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

fn main() -> std::process::ExitCode {
    replay_combat::install();
    viewer_chrome::install();
    viewer_tooltip::install();
    viewer::cli(replay::campaign::recorded::Recorded::open_for_playback)
}

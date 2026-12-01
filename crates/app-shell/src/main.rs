use std::process::ExitCode;
use std::sync::Arc;

use app_shell::args::{self, Args};
use app_shell::shell::{Folders, Gpu, Overrides, Shell};

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

const DEFAULT_SIZE: [u32; 2] = [1500, 950];

fn folders(args: &Args) -> Result<Folders, String> {
    let entered = platform::enter(args::folders(args)).map_err(|error| error.to_string())?;
    shader_pipeline::cache::persist_in(entered);
    let data = entered.cache().map_err(|error| error.to_string())?;
    let config = entered.config().map_err(|error| error.to_string())?;
    let content_cache = dashboard_core::config::Config::content_cache_dir_in(entered).map_err(|error| error.to_string())?;
    let exe = std::env::current_exe().map_err(|error| error.to_string())?;
    let baker = args.baker.clone().unwrap_or_else(|| app_shell::bake::beside(&exe));
    Ok(Folders { data, content_cache, documents: app_shell::io::Documents::under(&config), baker })
}

fn overrides(args: &Args) -> Overrides {
    Overrides { game: args.game.clone(), user: args.user.clone(), library: args.library.clone(), launch: args.recording.clone() }
}

fn run(args: Args) -> Result<(), String> {
    let folders = folders(&args)?;
    let overrides = overrides(&args);
    let size = args.size.unwrap_or(DEFAULT_SIZE);
    viewer_runtime::parallel::name_shared_pool();
    if args.headless {
        let headless = move || {
            let instance = viewer::embed::instance();
            let gpu = Gpu::new(&instance, None, None)?;
            let scale = args.scale.unwrap_or(1.0);
            let shell = Shell::new(gpu, folders, &overrides, size, scale, app_shell::headless::quiet())?;
            let script = args.script.as_deref().ok_or("--headless needs --script")?;
            let run = app_shell::headless::Run { script, shot: args.shot.as_deref(), snapshot: args.snapshot.as_deref(), size, pixels_per_point: scale };
            app_shell::headless::run(shell, &run, &instance)
        };
        let frames = std::thread::Builder::new().name("battleplan frames".into()).stack_size(app_shell::window::FRAME_STACK).spawn(headless).map_err(|error| error.to_string())?;
        return frames.join().map_err(|_| "The headless run stopped unexpectedly.".to_owned())?;
    }
    let build: app_shell::window::Build = Box::new(move |gpu, size, scale, wake: Arc<dyn Fn() + Send + Sync>| Shell::new(gpu, folders, &overrides, size, scale, wake));
    let script = match &args.script {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
            app_shell::script::parse(&text)?.into_iter().map(app_shell::script::action).collect::<Result<Vec<_>, _>>()?
        }
        None => Vec::new(),
    };
    app_shell::window::run(app_shell::chrome::app_name().to_owned(), size, build, script)
}

fn main() -> ExitCode {
    engine_heap::return_freed_memory_promptly();
    let parsed = match args::parse(std::env::args().skip(1)) {
        Ok(parsed) => parsed,
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    match run(parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("battleplan: {why}");
            ExitCode::FAILURE
        }
    }
}

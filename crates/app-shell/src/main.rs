use std::process::ExitCode;
use std::sync::Arc;

use app_shell::args::{self, Args};
use app_shell::shell::{Folders, Gpu, Overrides, Shell};

#[global_allocator]
static ALLOCATOR: engine_heap::Heap = engine_heap::Heap;

const DEFAULT_SIZE: [u32; 2] = [1500, 950];

fn disjoint(args: &Args, chosen: &platform::Folders) -> Result<(Vec<std::path::PathBuf>, app_state::settings::Folders), String> {
    use app_state::settings::Folders;
    let config = chosen.config().map_err(|error| error.to_string())?;
    let roots = vec![chosen.cache().map_err(|error| error.to_string())?, chosen.data().map_err(|error| error.to_string())?, config.clone()];
    let saved = app_shell::io::read::<app_state::settings::Settings>(&app_shell::io::Documents::under(&config).settings).ok().flatten().map(|settings| settings.folders).unwrap_or_default();
    let session = Folders { game: args.game.clone(), user: args.user.clone(), recordings: args.library.clone() };
    let holds = |folders: &Folders| {
        let protection = app_shell::publish::Protection::of(Vec::new(), folders, &Folders::default());
        roots.iter().find_map(|root| app_shell::publish::data_inside(root, &protection).err())
    };
    if let Some(why) = holds(&session) {
        return Err(why);
    }
    let aside = |path: Option<std::path::PathBuf>, alone: fn(std::path::PathBuf) -> Folders| path.filter(|path| holds(&alone(path.clone())).is_some());
    let set_aside = Folders {
        game: aside(saved.game, |game| Folders { game: Some(game), ..Folders::default() }),
        user: aside(saved.user, |user| Folders { user: Some(user), ..Folders::default() }),
        recordings: aside(saved.recordings, |recordings| Folders { recordings: Some(recordings), ..Folders::default() }),
    };
    Ok((roots, set_aside))
}

fn folders(args: &Args) -> Result<(Folders, app_state::settings::Folders), String> {
    let chosen = args::folders(args);
    let (roots, set_aside) = disjoint(args, &chosen)?;
    app_shell::io::hold_instance(&chosen.config().map_err(|error| error.to_string())?)?;
    let entered = platform::enter(chosen).map_err(|error| error.to_string())?;
    shader_pipeline::cache::persist_in(entered);
    let data = entered.cache().map_err(|error| error.to_string())?;
    let config = entered.config().map_err(|error| error.to_string())?;
    let content_cache = dashboard_core::config::Config::content_cache_dir_in(entered).map_err(|error| error.to_string())?;
    let baker = match &args.baker {
        Some(program) => app_shell::bake::Baker::program(program.clone()),
        None => app_shell::bake::Baker::worker(std::env::current_exe().map_err(|error| error.to_string())?),
    };
    let explicit_data = args::isolated_data(args.data.as_deref(), &platform::Folders::from_env());
    #[cfg(target_os = "linux")]
    if explicit_data {
        for variable in ["MESA_SHADER_CACHE_DIR", "__GL_SHADER_DISK_CACHE_PATH"] {
            if std::env::var_os(variable).is_none() {
                // SAFETY: folders() runs on the main thread before the frame thread, the shared pool or the graphics driver exist, so no other thread reads the environment while it is written.
                unsafe { std::env::set_var(variable, data.join("driver-shaders")) };
            }
        }
    }
    Ok((Folders { data, content_cache, documents: app_shell::io::Documents::under(&config), baker, roots, explicit_data }, set_aside))
}

fn overrides(args: &Args, set_aside: app_state::settings::Folders) -> Overrides {
    Overrides { game: args.game.clone(), user: args.user.clone(), library: args.library.clone(), launch: args.recording.clone(), set_aside }
}

fn run(args: Args) -> Result<(), String> {
    #[cfg(windows)]
    if !args.headless && app_update::refused_during_setup(app_update::app_name()) {
        return Ok(());
    }
    let (folders, set_aside) = folders(&args)?;
    let overrides = overrides(&args, set_aside);
    let size = args.size.unwrap_or(DEFAULT_SIZE);
    viewer_runtime::parallel::name_shared_pool();
    if args.headless {
        let headless = move || {
            let instance = viewer::embed::instance();
            let gpu = Gpu::new(&instance, None, None)?;
            dashboard_base::stamps::mark("device ready");
            let scale = args.scale.unwrap_or(1.0);
            let woken = app_shell::headless::Woken::default();
            let shell = Shell::new(gpu, folders, &overrides, size, scale, woken.wake())?;
            dashboard_base::stamps::mark("shell ready");
            let script = args.script.as_deref().ok_or("--headless needs --script")?;
            let run = app_shell::headless::Run { woken: &woken, script, shot: args.shot.as_deref(), snapshot: args.snapshot.as_deref(), size, pixels_per_point: scale };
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
    dashboard_base::stamps::start();
    let mut raw = std::env::args().skip(1).peekable();
    if raw.peek().is_some_and(|arg| arg == app_shell::bake::WORKER) {
        raw.next();
        return ExitCode::from(u8::try_from(bake_app::cli::run(raw)).unwrap_or(1));
    }
    if raw.next_if(|arg| arg == bake_app::data::COMMAND).is_some() {
        return ExitCode::from(u8::try_from(bake_app::data::run(raw)).unwrap_or(1));
    }
    engine_heap::return_freed_memory_promptly();
    let parsed = match args::parse(raw) {
        Ok(parsed) => parsed,
        Err(why) => {
            eprintln!("battleplan: {why}");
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

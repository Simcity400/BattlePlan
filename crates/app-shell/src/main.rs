#![windows_subsystem = "windows"]

use std::ffi::OsString;
use std::process::ExitCode;
use std::sync::Arc;

use app_shell::args::{self, Args, Asked};
use app_shell::console::{self, Stream};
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

fn folders(args: &Args, chosen: platform::Folders) -> Result<(Folders, app_state::settings::Folders), String> {
    let (roots, set_aside) = disjoint(args, &chosen)?;
    if args.headless {
        app_shell::io::hold_instance(&chosen.config().map_err(|error| error.to_string())?)?;
    }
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
    let recorder_settings = replay_settings::recorder_settings::RecorderSettings::path_in(entered).map_err(|error| error.to_string())?;
    Ok((Folders { data, content_cache, documents: app_shell::io::Documents::under(&config), baker, roots, explicit_data, recorder_settings }, set_aside))
}

fn overrides(args: &Args, set_aside: app_state::settings::Folders) -> Overrides {
    let launch = args.recording.clone().map(|recording| app_state::app::Launch {
        recording,
        branch: args.branch,
        hour: args.hour,
        camera: args.camera.map(|[x, z, height]| app_state::map::Place { x, z, height }),
    });
    Overrides { game: args.game.clone(), user: args.user.clone(), library: args.library.clone(), launch, diagnostics: args.diagnostics, set_aside }
}

fn hand_off(running: app_shell::instance::Running, args: &Args) -> Result<(), String> {
    let arrival = match &args.recording {
        Some(path) => app_shell::instance::Arrival::Open(args::resolved(path)?),
        None => app_shell::instance::Arrival::Activate,
    };
    running.hand_off(&arrival, app_shell::instance::ACKNOWLEDGE_WITHIN)
}

#[cfg(windows)]
fn start_recorder(chosen: &platform::Folders) {
    if let Err(refusal) = app_shell::recorder_launch::start_with_replay(chosen) {
        eprintln!("battleplan: {refusal}");
        std::thread::spawn(move || console::alert(&refusal));
    }
}

fn run(args: Args) -> Result<(), String> {
    #[cfg(windows)]
    if !args.headless && app_update::refused_during_setup(app_update::app_name()) {
        return Ok(());
    }
    let chosen = args::folders(&args);
    let owner = if args.headless {
        None
    } else {
        match app_shell::instance::claim(&chosen.config().map_err(|error| error.to_string())?)? {
            app_shell::instance::Claimed::Running(running) => return hand_off(running, &args),
            app_shell::instance::Claimed::Owner(owner) => Some(owner),
        }
    };
    #[cfg(windows)]
    let recorder_folders = chosen.clone();
    let (folders, set_aside) = folders(&args, chosen)?;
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
    let arrivals = owner.map(app_shell::instance::Owner::serve);
    #[cfg(windows)]
    start_recorder(&recorder_folders);
    let build: app_shell::window::Build = Box::new(move |gpu, size, scale, wake: Arc<dyn Fn() + Send + Sync>| Shell::new(gpu, folders, &overrides, size, scale, wake));
    let script = match &args.script {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
            app_shell::script::parse(&text)?.into_iter().map(app_shell::script::action).collect::<Result<Vec<_>, _>>()?
        }
        None => Vec::new(),
    };
    app_shell::window::run(app_shell::chrome::app_name().to_owned(), size, build, script, arrivals)
}

type Command = fn(Vec<OsString>) -> u8;

fn worker(args: Vec<OsString>) -> u8 {
    u8::try_from(bake_app::cli::run(args)).unwrap_or(1)
}

fn data(args: Vec<OsString>) -> u8 {
    match args.into_iter().map(OsString::into_string).collect::<Result<Vec<String>, OsString>>() {
        Ok(args) => u8::try_from(bake_app::data::run(args)).unwrap_or(1),
        Err(unread) => {
            eprintln!("battleplan {}: every argument must be Unicode text, and {} is not", bake_app::data::COMMAND, unread.to_string_lossy());
            2
        }
    }
}

fn exported(name: &'static str, args: Vec<OsString>) -> u8 {
    let parsed = match args::parse_export(name, args) {
        Ok(parsed) => parsed,
        Err(why) => {
            eprintln!("battleplan {name}: {why}");
            return 2;
        }
    };
    let job = move || app_shell::export::command(&parsed, &mut app_shell::export::Machine::new(), &mut app_shell::export::Told);
    let ran = std::thread::Builder::new().name("battleplan export".into()).stack_size(app_shell::window::FRAME_STACK).spawn(job).map_err(|error| error.to_string()).and_then(|thread| thread.join().map_err(|_| "The export stopped unexpectedly.".to_owned())).and_then(|done| done);
    match ran {
        Ok(finished) => {
            for warning in &finished.warnings {
                eprintln!("battleplan {name}: {warning}");
            }
            println!("{}", finished.path.display());
            0
        }
        Err(why) => {
            eprintln!("battleplan {name}: {why}");
            1
        }
    }
}

fn render(args: Vec<OsString>) -> u8 {
    exported(args::RENDER, args)
}

fn export_video(args: Vec<OsString>) -> u8 {
    exported(args::EXPORT_VIDEO, args)
}

fn encoder_worker(_: Vec<OsString>) -> u8 {
    u8::try_from(video_export::mf_worker::run_worker()).unwrap_or(1)
}

const COMMANDS: [(&str, bool, Command); 5] = [
    (app_shell::bake::WORKER, false, worker),
    (video_export::mf_worker::WORKER_ARG, false, encoder_worker),
    (bake_app::data::COMMAND, true, data),
    (args::RENDER, true, render),
    (args::EXPORT_VIDEO, true, export_video),
];

fn main() -> ExitCode {
    dashboard_base::stamps::start();
    platform::meter::anchor();
    let mut raw = std::env::args_os().skip(1).peekable();
    if let Some((_, console_command, command)) = raw.peek().and_then(|first| COMMANDS.into_iter().find(|(name, ..)| first == name)) {
        raw.next();
        if console_command {
            console::attach();
        }
        return ExitCode::from(command(raw.collect()));
    }
    engine_heap::return_freed_memory_promptly();
    let parsed = match args::parse(raw) {
        Ok(Asked::Run(parsed)) => *parsed,
        Ok(Asked::Help) => {
            console::show(Stream::Out, args::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            console::show(Stream::Err, &format!("battleplan: {why}"));
            return ExitCode::from(2);
        }
    };
    if parsed.headless {
        console::attach();
    }
    match run(parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            console::show(Stream::Err, &format!("battleplan: {why}"));
            ExitCode::FAILURE
        }
    }
}

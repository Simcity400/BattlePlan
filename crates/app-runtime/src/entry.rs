use std::ffi::OsString;
use std::process::ExitCode;

use crate::args::{self, Args, Asked};
use crate::console::{self, Stream};
use crate::shell::{Folders, Gpu, Overrides, Shell};

const DEFAULT_SIZE: [u32; 2] = [1500, 950];

fn disjoint(args: &Args, chosen: &platform::Folders, shared: &replay_settings::shared_folders::Store) -> Result<(Vec<std::path::PathBuf>, app_state::settings::Folders), String> {
    use app_state::settings::Folders;
    let config = chosen.config().map_err(|error| error.to_string())?;
    let roots = vec![chosen.cache().map_err(|error| error.to_string())?, chosen.data().map_err(|error| error.to_string())?, config.clone()];
    let game = crate::io::read::<app_state::settings::Settings>(&crate::io::Documents::under(&config).settings).ok().flatten().and_then(|settings| settings.folders.game);
    let shared = shared.peek().unwrap_or_default();
    let saved = Folders { game, user: shared.user, recordings: shared.recordings };
    let session = Folders { game: args.game.clone(), user: args.user.clone(), recordings: args.library.clone() };
    let holds = |folders: &Folders| {
        let protection = crate::publish::Protection::of(Vec::new(), folders, &Folders::default());
        roots.iter().find_map(|root| crate::publish::data_inside(root, &protection).err())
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

pub(crate) fn folders(args: &Args, chosen: platform::Folders) -> Result<(Folders, app_state::settings::Folders), String> {
    let shared = replay_settings::shared_folders::Store::in_folders(&chosen).map_err(|error| error.to_string())?;
    let (roots, set_aside) = disjoint(args, &chosen, &shared)?;
    if args.headless {
        crate::io::hold_instance(&chosen.config().map_err(|error| error.to_string())?)?;
    }
    let entered = platform::enter(chosen).map_err(|error| error.to_string())?;
    let shader_cache = std::env::var_os("BATTLEPLAN_TEST_SHADER_CACHE")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    if let Some(ref dir) = shader_cache {
        let shared = entered.clone().with_cache(dir);
        shader_pipeline::cache::persist_in(&shared);
    } else {
        shader_pipeline::cache::persist_in(entered);
    }
    let data = entered.cache().map_err(|error| error.to_string())?;
    let config = entered.config().map_err(|error| error.to_string())?;
    let content_cache = dashboard_core::config::Config::content_cache_dir_in(entered).map_err(|error| error.to_string())?;
    let explicit_data = args::isolated_data(args.data.as_deref(), &platform::Folders::from_env());
    #[cfg(target_os = "linux")]
    if explicit_data {
        let driver_shaders = shader_cache.as_deref().unwrap_or(&data).join("driver-shaders");
        for variable in ["MESA_SHADER_CACHE_DIR", "__GL_SHADER_DISK_CACHE_PATH"] {
            if std::env::var_os(variable).is_none() {
                // SAFETY: folders() runs on the main thread before the frame thread, the shared pool or the graphics driver exist, so no other thread reads the environment while it is written.
                unsafe { std::env::set_var(variable, &driver_shaders) };
            }
        }
    }
    let recorder_settings = replay_settings::recorder_settings::RecorderSettings::path_in(entered).map_err(|error| error.to_string())?;
    Ok((Folders { data, content_cache, documents: crate::io::Documents::under(&config), roots, explicit_data, recorder_settings, shared }, set_aside))
}

pub(crate) fn overrides(args: &Args, set_aside: app_state::settings::Folders) -> Overrides {
    let launch = args.recording.clone().map(|recording| app_state::app::Launch {
        recording,
        joins: Default::default(),
        branch: args.branch,
        hour: args.hour,
        camera: args.camera.map(|[x, z, height]| app_state::map::Place { x, z, height }),
    });
    Overrides {
        game: args.game.clone(), user: args.user.clone(), library: args.library.clone(), launch, set_aside,
        interactive: !args.headless && args.script.is_none(),
        dev_styles: args.dev_styles.clone(), dev_theme: args.dev_theme.clone(), dev_session: args.dev_session.clone(),
    }
}

pub fn launch_request(args: &Args) -> Result<Option<serde_json::Value>, String> {
    let Some(recording) = args.recording.as_ref().filter(|_| args.branch.is_some() || args.hour.is_some() || args.camera.is_some()) else { return Ok(None) };
    let mut launch = serde_json::Map::new();
    launch.insert("recording".into(), serde_json::json!(args::resolved(recording)?));
    if let Some(branch) = args.branch {
        launch.insert("branch".into(), serde_json::json!(branch));
    }
    if let Some(hour) = args.hour {
        launch.insert("hour".into(), serde_json::json!(hour.to_string()));
    }
    if let Some([x, z, height]) = args.camera {
        launch.insert("camera".into(), serde_json::json!(format!("{x},{z},{height}")));
    }
    Ok(Some(serde_json::json!({ "schemaVersion": app_agent::SCHEMA_VERSION, "command": "app open", "args": launch, "handoff": true })))
}

fn hand_off(running: crate::instance::Running, args: &Args, config: &std::path::Path) -> Result<(), String> {
    if let Some(asked) = launch_request(args)? {
        let name = crate::instance::control_name(config)?;
        let reply = app_agent::channel::ask(&name, &asked, crate::instance::ACKNOWLEDGE_WITHIN).map_err(|error| format!("{}: {error}", crate::instance::NOT_ACKNOWLEDGED))?;
        return match app_agent::Reply::from_envelope(&reply).map(|reply| reply.result) {
            Some(Ok(_)) => Ok(()),
            Some(Err(failure)) => Err(failure.message),
            None => Err(crate::instance::NOT_ACKNOWLEDGED.to_owned()),
        };
    }
    let arrival = match &args.recording {
        Some(path) => crate::instance::Arrival::Open(args::resolved(path)?),
        None => crate::instance::Arrival::Activate,
    };
    running.hand_off(&arrival, crate::instance::ACKNOWLEDGE_WITHIN)
}

#[cfg(windows)]
fn start_recorder(chosen: &platform::Folders) {
    if let Err(refusal) = crate::recorder_launch::start_with_replay(chosen) {
        eprintln!("battleplan: {refusal}");
        std::thread::spawn(move || console::alert(&refusal));
    }
}

fn reached(stage: &str) {
    dashboard_base::stamps::mark(stage);
    eprintln!("battleplan: {stage}");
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
        match crate::instance::claim(&chosen.config().map_err(|error| error.to_string())?)? {
            crate::instance::Claimed::Running(running) => return hand_off(running, &args, &chosen.config().map_err(|error| error.to_string())?),
            crate::instance::Claimed::Owner(owner) => Some(owner),
        }
    };
    #[cfg(windows)]
    let recorder_folders = chosen.clone();
    let (folders, set_aside) = dashboard_base::stamps::span("startup: folders", || folders(&args, chosen))?;
    let prepared_gpu = dashboard_base::stamps::span("gpu: startup prep", || crate::gpu_startup::prepare_single_threaded(&folders.data));
    let mut overrides = overrides(&args, set_aside);
    if !args.headless && let Ok(data) = platform::data_dir() {
        let reopen = crate::update_host::take_replay(&data, app_update::current_version());
        if overrides.launch.is_none() {
            overrides.launch = reopen.map(Into::into);
        }
    }
    let size = args.size.unwrap_or(DEFAULT_SIZE);
    if args.headless {
        if std::env::var_os("BATTLEPLAN_MAP_LOAD_RECORD").is_some_and(|v| !v.is_empty()) {
            viewer_runtime::load_record::begin(dashboard_base::stamps::start());
        }
        let headless = move || {
            let scale = args.scale.unwrap_or(1.0);
            let woken = crate::headless::Woken::default();
            let prep_wake = woken.wake();
            let prep_overrides = overrides.clone();
            let prep = std::thread::Builder::new()
                .name("battleplan prep".into())
                .stack_size(crate::window::FRAME_STACK)
                .spawn(move || Shell::prepare(folders, &prep_overrides, size, scale, prep_wake))
                .map_err(|error| error.to_string())?;
            let gpu = Gpu::open_headless()?;
            dashboard_base::stamps::mark("device ready");
            reached("device ready");
            let prepared = prep.join().map_err(|_| "The shell preparation stopped unexpectedly.".to_owned())??;
            let instance = gpu.instance().clone();
            let shell = Shell::assemble(prepared, gpu, Some(prepared_gpu), size, scale)?;
            dashboard_base::stamps::mark("shell ready");
            reached("shell ready");
            let script = args.script.as_deref().ok_or("--headless needs --script")?;
            let run = crate::headless::Run { woken: &woken, script, shot: args.shot.as_deref(), snapshot: args.snapshot.as_deref(), size, pixels_per_point: scale };
            crate::headless::run(shell, &run, &instance)
        };
        let frames = std::thread::Builder::new()
            .name("battleplan frames".into())
            .stack_size(crate::window::FRAME_STACK)
            .spawn(move || {
                viewer_runtime::worker_priority::frame_priority();
                headless()
            })
            .map_err(|error| error.to_string())?;
        return frames.join().map_err(|_| "The headless run stopped unexpectedly.".to_owned())?;
    }
    let arrivals = owner.map(crate::instance::Owner::serve);
    #[cfg(windows)]
    let _ = std::thread::Builder::new().name("battleplan recorder".into()).spawn(move || start_recorder(&recorder_folders));
    let wake = crate::window::DeferredWake::new();
    let prep_wake = wake.wake();
    let prep = std::thread::Builder::new()
        .name("battleplan prep".into())
        .stack_size(crate::window::FRAME_STACK)
        .spawn(move || Shell::prepare(folders, &overrides, size, 1.0, prep_wake))
        .map_err(|error| error.to_string())?;
    let build: crate::window::Build = Box::new(move |gpu, prepared_gpu, size, scale| {
        let prepared = prep.join().map_err(|_| "The shell preparation stopped unexpectedly.".to_owned())??;
        Shell::assemble(prepared, gpu, Some(prepared_gpu), size, scale)
    });
    let script = match &args.script {
        Some(path) => {
            let text = std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))?;
            crate::script::parse(&text)?.into_iter().map(crate::script::action).collect::<Result<Vec<_>, _>>()?
        }
        None => Vec::new(),
    };
    let ran = crate::window::run(crate::chrome::app_name().to_owned(), size, prepared_gpu, wake, build, script, arrivals);
    let restarted = app_update::restart_into_update();
    ran.and(restarted)
}

type Command = fn(Vec<OsString>) -> u8;

fn encoder_worker(_: Vec<OsString>) -> u8 {
    u8::try_from(video_export::mf_worker::run_worker()).unwrap_or(1)
}

const COMMANDS: [(&str, bool, Command); 1] = [(video_export::mf_worker::WORKER_ARG, false, encoder_worker)];

pub fn is_agent_command(first: &std::ffi::OsStr) -> bool {
    let Some(first) = first.to_str() else { return false };
    matches!(first, "export-video" | "help" | crate::agent::host::COMMAND) || app_agent::registry::COMMANDS.iter().any(|command| command.words()[0] == first)
}

pub fn read_weather() {
    recording_facts::definitions::read_weather_with(|layers| content_reader_weather::weather::temperature::read(layers).map_err(|error| error.to_string()));
}

pub fn cli() -> ExitCode {
    engine_heap::return_freed_memory_promptly();
    read_weather();
    dashboard_base::stamps::start();
    platform::meter::anchor();
    ExitCode::from(crate::agent::cli(std::env::args_os().skip(1).collect()))
}

pub fn main() -> ExitCode {
    read_weather();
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
    if raw.peek().is_some_and(|first| is_agent_command(first)) {
        engine_heap::return_freed_memory_promptly();
        console::attach();
        return ExitCode::from(crate::agent::cli(raw.collect()));
    }
    engine_heap::return_freed_memory_promptly();
    let parsed = match args::parse(raw) {
        Ok(Asked::Run(parsed)) => *parsed,
        Ok(Asked::Help) => {
            console::show(Stream::Out, args::USAGE);
            #[cfg(target_os = "linux")]
            console::show(Stream::Out, "battleplan --recorder opens BattlePlan Recorder for Steam Proton or the native Linux game preview.");
            return ExitCode::SUCCESS;
        }
        Err(why) => {
            console::show(Stream::Err, &format!("battleplan: {why}"));
            return ExitCode::from(2);
        }
    };
    if parsed.headless {
        console::attach();
        reached("headless run started");
    }
    match run(parsed) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            console::show(Stream::Err, &format!("battleplan: {why}"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_second_launch_hands_over_its_history_hour_and_camera() {
        let recording = std::env::temp_dir().join("handed.battleplan");
        let args = crate::args::Args { recording: Some(recording.clone()), branch: Some(3), hour: Some(1200), camera: Some([2100.5, 900.0, 450.0]), ..crate::args::Args::default() };
        let asked = super::launch_request(&args).unwrap().expect("launch options are handed over, not dropped");
        let request = app_agent::Request::from_wire(&asked).unwrap();
        assert_eq!(request.command.name, "app open");
        assert_eq!((request.int("branch"), request.str("hour"), request.str("camera")), (Some(3), Some("1200"), Some("2100.5,900,450")));
        assert_eq!(request.path("recording"), Some(recording.clone()));
        let plain = crate::args::Args { recording: Some(recording), ..crate::args::Args::default() };
        assert!(super::launch_request(&plain).unwrap().is_none(), "a plain open keeps the old hand-off");
    }
}

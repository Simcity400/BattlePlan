use std::ffi::OsString;
use std::process::ExitCode;

use crate::args::{self, Args, Asked};
use crate::console::{self, Stream};
use crate::instance::Handed;
use crate::shell::{Folders, Gpu, Overrides, Shell};

const DEFAULT_SIZE: [u32; 2] = [1500, 950];
pub const WAITING: &str = "waiting for the BattlePlan already running on this data folder";
const CLOSING_POLL: std::time::Duration = std::time::Duration::from_millis(50);
static DRIVER_VARIABLES: std::sync::Mutex<Vec<&str>> = std::sync::Mutex::new(Vec::new());

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum NetworkFolders {
    CheckedNow,
    CheckedLater,
}

fn given_inside(roots: &[std::path::PathBuf], folder: &std::path::Path) -> Result<(), String> {
    use crate::folder_answers::{ANSWERS_WITHIN, Answer, FOLDER_CHECK, holds_own_data, look, unanswered};
    if !platform::network::over_network(folder) {
        return holds_own_data(roots, folder).map_or(Ok(()), Err);
    }
    let (told, answer) = std::sync::mpsc::channel();
    let (own, asked) = (roots.to_vec(), folder.to_owned());
    let check = std::thread::Builder::new().name(FOLDER_CHECK.into()).spawn(move || drop(told.send(look(&own, &asked)))).map_err(|error| error.to_string())?;
    let answer = answer.recv_timeout(ANSWERS_WITHIN).unwrap_or(Answer::Waiting);
    if matches!(answer, Answer::Waiting | Answer::Unreached) {
        return Err(format!("{} Connect its drive, or start BattlePlan without this folder.", unanswered(folder)));
    }
    check.join().map_err(|_| "The folder check stopped unexpectedly.".to_owned())?;
    if let Answer::HoldsOwnData(why) = answer { Err(why) } else { Ok(()) }
}

fn disjoint(args: &Args, chosen: &platform::Folders, shared: &replay_settings::shared_folders::Store, network: NetworkFolders) -> Result<(Vec<std::path::PathBuf>, app_state::settings::Folders), String> {
    use crate::folder_answers::{holds_own_data, named_over_own_data};
    use app_state::settings::Folders;
    let config = chosen.config().map_err(|error| error.to_string())?;
    let roots = vec![chosen.cache().map_err(|error| error.to_string())?, chosen.data().map_err(|error| error.to_string())?, config.clone()];
    for given in [&args.game, &args.user, &args.library].into_iter().flatten() {
        given_inside(&roots, given)?;
    }
    let game = crate::io::read::<app_state::settings::Settings>(&crate::io::Documents::under(&config).settings).ok().flatten().and_then(|settings| settings.folders.game);
    let shared = shared.peek().unwrap_or_default();
    let aside = |folder: Option<std::path::PathBuf>| {
        folder.filter(|folder| {
            let later = network == NetworkFolders::CheckedLater && platform::network::over_network(folder);
            if later { named_over_own_data(&roots, folder) } else { holds_own_data(&roots, folder) }.is_some()
        })
    };
    let set_aside = Folders { game: aside(game), user: aside(shared.user), recordings: aside(shared.recordings) };
    Ok((roots, set_aside))
}

fn test_shader_cache() -> Option<std::path::PathBuf> {
    std::env::var_os("BATTLEPLAN_TEST_SHADER_CACHE").filter(|value| !value.is_empty()).map(std::path::PathBuf::from).filter(|path| path.is_absolute())
}

fn takes_new_files(folder: &std::path::Path) -> bool {
    use std::io::Write;
    let probe = folder.join(format!("probe-{}", std::process::id()));
    let Ok(mut file) = std::fs::create_dir_all(folder).and_then(|()| std::fs::File::create_new(&probe)) else { return false };
    let written = file.write_all(b"1").is_ok();
    drop(file);
    std::fs::remove_file(&probe).is_ok() && written
}

pub(crate) fn keep_driver_shaders_in(cache: &std::path::Path) {
    let driver_shaders = test_shader_cache().as_deref().unwrap_or(cache).join("driver-shaders");
    if !takes_new_files(&driver_shaders) {
        return;
    }
    for variable in ["MESA_SHADER_CACHE_DIR", "__GL_SHADER_DISK_CACHE_PATH"] {
        if std::env::var_os(variable).is_none() {
            // SAFETY: every caller runs once, on the main thread of its process, before that process starts another thread or a graphics driver, so no other thread reads the environment while it is written.
            unsafe { std::env::set_var(variable, &driver_shaders) };
            DRIVER_VARIABLES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(variable);
        }
    }
}

pub(crate) fn leave_driver_shaders_to(child: &mut std::process::Command) {
    for variable in DRIVER_VARIABLES.lock().unwrap_or_else(std::sync::PoisonError::into_inner).iter() {
        child.env_remove(variable);
    }
}

pub(crate) fn enter(chosen: platform::Folders) -> Result<&'static platform::Folders, String> {
    let entered = platform::enter(chosen).map_err(|error| error.to_string())?;
    if let Some(dir) = &test_shader_cache() {
        let shared = entered.clone().with_cache(dir);
        shader_pipeline::cache::persist_in(&shared);
    } else {
        shader_pipeline::cache::persist_in(entered);
    }
    Ok(entered)
}

pub(crate) fn folders(args: &Args, chosen: &platform::Folders, network: NetworkFolders) -> Result<(Folders, app_state::settings::Folders), String> {
    let shared = replay_settings::shared_folders::Store::in_folders(chosen).map_err(|error| error.to_string())?;
    let (roots, set_aside) = disjoint(args, chosen, &shared, network)?;
    let config = chosen.config().map_err(|error| error.to_string())?;
    if args.headless {
        crate::io::hold_instance(&config)?;
    }
    let data = chosen.cache().map_err(|error| error.to_string())?;
    let content_cache = dashboard_core::config::Config::content_cache_dir_in(chosen).map_err(|error| error.to_string())?;
    let explicit_data = args::isolated_data(args.data.as_deref(), &platform::Folders::from_env());
    let recorder_settings = replay_settings::recorder_settings::RecorderSettings::path_in(chosen).map_err(|error| error.to_string())?;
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

fn hand_off(running: crate::instance::Running, args: &Args, config: &std::path::Path, deadline: std::time::Instant) -> Result<Handed, String> {
    if let Some(asked) = launch_request(args)? {
        return Ok(crate::instance::ask_window(crate::instance::control_name(config)?, asked, deadline));
    }
    let arrival = match &args.recording {
        Some(path) => crate::instance::Arrival::Open(args::resolved(path)?),
        None => crate::instance::Arrival::Activate,
    };
    Ok(running.hand_off(&arrival, deadline))
}

fn own_or_hand_off(args: &Args, config: &std::path::Path) -> Result<Option<crate::instance::Owner>, String> {
    use crate::instance::Claimed;
    let deadline = std::time::Instant::now() + crate::instance::ACKNOWLEDGE_WITHIN;
    let mut waiting = false;
    let mut unclear: Option<(u32, String)> = None;
    loop {
        let why = match crate::instance::claim(config) {
            Ok(Claimed::Owner(owner)) => return Ok(Some(owner)),
            Ok(Claimed::Running(running)) => {
                let owner = running.owner(deadline);
                match unclear.as_ref().filter(|(asked, _)| owner == Some(*asked)) {
                    Some((_, why)) => why.clone(),
                    None => match hand_off(running, args, config, deadline)? {
                        Handed::Took => return Ok(None),
                        Handed::Refused(why) => return Err(why),
                        Handed::Ending(why) => why,
                        Handed::Unclear(why) => {
                            unclear = owner.map(|owner| (owner, why.clone()));
                            why
                        }
                    },
                }
            }
            Err(why) if !waiting => return Err(why),
            Err(why) => why,
        };
        if !std::mem::replace(&mut waiting, true) {
            reached(WAITING);
        }
        if std::time::Instant::now() >= deadline {
            return Err(why);
        }
        std::thread::sleep(CLOSING_POLL);
    }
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
        match own_or_hand_off(&args, &chosen.config().map_err(|error| error.to_string())?)? {
            Some(owner) => Some(owner),
            None => return Ok(()),
        }
    };
    #[cfg(windows)]
    let recorder_folders = chosen.clone();
    let (folders, set_aside) = dashboard_base::stamps::span("startup: folders", || folders(&args, enter(chosen)?, NetworkFolders::CheckedLater))?;
    if cfg!(windows) || folders.explicit_data {
        keep_driver_shaders_in(&folders.data);
    }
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
            crate::script::parse(&text)?.into_iter().map(crate::script::input).collect::<Result<Vec<_>, _>>()?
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

fn work_ahead(arguments: Vec<OsString>) -> u8 {
    let [version, recording] = &arguments[..] else { return 2 };
    let Ok(cache) = dashboard_core::config::Config::content_cache_dir_in(&platform::Folders::from_env()) else { return 1 };
    let forms = cache.join("form-cache");
    if version != app_update::current_version() || !forms.is_dir() {
        return 0;
    }
    let (game, user) = crate::agent::resolved_install_dirs(None);
    recording_facts::set_cache_dir(cache.clone());
    content_reader_layers::set_hash_cache_dir(cache);
    content_reader_layers::set_install_dirs(game, user);
    let recording = std::path::PathBuf::from(recording);
    let waiting = replay::campaign::refresh_lock::Waiting::on(&recording);
    std::thread::spawn(move || {
        job_priority::notice_at_once();
        while !waiting.is_somebody() {
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        std::process::exit(0);
    });
    match job_priority::stay_out_of_the_way().and_then(|()| recorder_forms::recorded::work_ahead(&recording, forms)) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("battleplan: {}'s analytics are not worked out ahead: {error}", recording.display());
            1
        }
    }
}

const COMMANDS: [(&str, bool, Command); 2] = [(video_export::mf_worker::WORKER_ARG, false, encoder_worker), ("work-ahead", false, work_ahead)];

pub(crate) fn is_agent_command(first: &std::ffi::OsStr) -> bool {
    let Some(first) = first.to_str() else { return false };
    matches!(first, "export-video" | "help" | crate::agent::host::COMMAND) || app_agent::registry::COMMANDS.iter().any(|command| command.words()[0] == first)
}

pub fn read_weather() {
    recording_facts::definitions::read_weather_with(|layers| content_reader_weather::weather::temperature::read(layers).map_err(|error| error.to_string()));
}

fn begin() {
    crate::graphics_log::listen();
    read_weather();
    content_reader_layers::disk_cache::clear_after_ended_programs(platform::meter::ended);
    dashboard_base::stamps::start();
    platform::meter::anchor();
}

pub fn cli(args: Vec<OsString>) -> ExitCode {
    engine_heap::return_freed_memory_promptly();
    begin();
    ended(crate::agent::cli(args))
}

#[cfg(target_os = "linux")]
fn ended(code: u8) -> ExitCode {
    use std::io::Write;
    let _ = std::io::stdout().flush();
    // SAFETY: _exit takes a plain number, reads no memory of this process and never returns.
    unsafe { libc::_exit(i32::from(code)) }
}

#[cfg(not(target_os = "linux"))]
fn ended(code: u8) -> ExitCode {
    ExitCode::from(code)
}

pub fn main() -> ExitCode {
    ended(started())
}

fn started() -> u8 {
    begin();
    let mut raw = std::env::args_os().skip(1).peekable();
    if let Some((_, console_command, command)) = raw.peek().and_then(|first| COMMANDS.into_iter().find(|(name, ..)| first == name)) {
        raw.next();
        if console_command {
            console::attach();
        }
        return command(raw.collect());
    }
    if raw.peek().is_some_and(|first| is_agent_command(first)) {
        engine_heap::return_freed_memory_promptly();
        console::attach();
        return crate::agent::cli(raw.collect());
    }
    engine_heap::return_freed_memory_promptly();
    let parsed = match args::parse(raw) {
        Ok(Asked::Run(parsed)) => *parsed,
        Ok(Asked::Help) => {
            console::show(Stream::Out, args::USAGE);
            return 0;
        }
        Err(why) => {
            console::show(Stream::Err, &format!("battleplan: {why}"));
            return 2;
        }
    };
    if parsed.headless {
        console::attach();
        reached("headless run started");
    }
    match run(parsed) {
        Ok(()) => 0,
        Err(why) => {
            console::show(Stream::Err, &format!("battleplan: {why}"));
            1
        }
    }
}

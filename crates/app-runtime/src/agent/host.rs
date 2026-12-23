use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use app_agent::channel::{self, Call, Listener};
use app_agent::sessions::{self, Record};
use app_agent::{Failure, Reply, SCHEMA_VERSION};
use app_state::app::AppEvent;
use serde_json::{Value, json};

use super::ops::{Frames, Operator};
use crate::headless::{Driver, Woken};
use crate::shell::{Gpu, Shell};

pub const COMMAND: &str = "session-host";
pub(crate) const NO_GPU: u8 = 3;
pub const DEFAULT_SIZE: [u32; 2] = [1500, 950];

struct Options {
    id: String,
    agent: PathBuf,
    run: u64,
    size: [u32; 2],
    scale: f32,
    scheme: Option<String>,
    idle: u64,
    keep: bool,
    profile: Option<PathBuf>,
    profile_user: Option<PathBuf>,
    game: Option<PathBuf>,
    user: Option<PathBuf>,
}

fn options(args: Vec<OsString>) -> Result<Options, String> {
    let mut args = args.into_iter().map(|arg| arg.into_string().map_err(|arg| format!("{} is not Unicode", arg.to_string_lossy())));
    let mut out = Options { id: sessions::DEFAULT.into(), agent: PathBuf::new(), run: 0, size: DEFAULT_SIZE, scale: 1.0, scheme: None, idle: 15, keep: false, profile: None, profile_user: None, game: None, user: None };
    while let Some(flag) = args.next() {
        let flag = flag?;
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--id" => out.id = value()?,
            "--agent-dir" => out.agent = PathBuf::from(value()?),
            "--run" => out.run = value()?.parse().map_err(|_| "--run takes a run number")?,
            "--size" => {
                let text = value()?;
                let (w, h) = text.split_once('x').ok_or("--size takes WxH")?;
                out.size = [w.parse().map_err(|_| "--size takes WxH")?, h.parse().map_err(|_| "--size takes WxH")?];
            }
            "--scale" => out.scale = value()?.parse().map_err(|_| "--scale takes a number")?,
            "--scheme" => out.scheme = Some(value()?),
            "--idle" => out.idle = value()?.parse().map_err(|_| "--idle takes minutes")?,
            "--keep" => out.keep = true,
            "--from-profile" => out.profile = Some(PathBuf::from(value()?)),
            "--profile-user" => out.profile_user = Some(PathBuf::from(value()?)),
            "--game" => out.game = Some(PathBuf::from(value()?)),
            "--user" => out.user = Some(PathBuf::from(value()?)),
            other => return Err(format!("session-host has no option {other}")),
        }
    }
    if !sessions::valid_id(&out.id) || !out.agent.is_absolute() {
        return Err("session-host needs a valid --id and an absolute --agent-dir".into());
    }
    Ok(out)
}

#[cfg(windows)]
fn log_crashes() {
    use std::io::Write;
    use windows_sys::Win32::Foundation::{EXCEPTION_ACCESS_VIOLATION, HMODULE};
    use windows_sys::Win32::Storage::FileSystem::WriteFile;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE};
    use windows_sys::Win32::System::Diagnostics::Debug::{EXCEPTION_CONTINUE_SEARCH, EXCEPTION_POINTERS, SetUnhandledExceptionFilter};
    use windows_sys::Win32::System::LibraryLoader::{GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, GetModuleFileNameW, GetModuleHandleExW};
    use windows_sys::Win32::System::Threading::GetCurrentThreadId;

    unsafe extern "system" fn crashed(info: *const EXCEPTION_POINTERS) -> i32 {
        let mut text = [0_u8; 1024];
        let mut out = std::io::Cursor::new(&mut text[..]);
        // SAFETY: Windows calls the filter with a valid record; the module lookups only write the locals given, and the text stays on this stack because the heap may be what broke.
        unsafe {
            let record = &*(*info).ExceptionRecord;
            let address = record.ExceptionAddress;
            let (mut module, mut name): (HMODULE, _) = (std::ptr::null_mut(), [0_u16; 260]);
            GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, address.cast(), &raw mut module);
            let length = if module.is_null() { 0 } else { GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32) as usize };
            let _ = write!(out, "battleplan-cli session-host: crashed with exception {:#x} at ", record.ExceptionCode as u32);
            for c in char::decode_utf16(name[..length.min(name.len())].iter().copied()) {
                let _ = write!(out, "{}", c.unwrap_or('?'));
            }
            let _ = write!(out, "+{:#x}", (address as usize).wrapping_sub(module as usize));
            if record.ExceptionCode == EXCEPTION_ACCESS_VIOLATION && record.NumberParameters >= 2 {
                let doing = match record.ExceptionInformation[0] {
                    0 => "reading",
                    8 => "running",
                    _ => "writing",
                };
                let _ = write!(out, ", {doing} {:#x}", record.ExceptionInformation[1]);
            }
            let _ = writeln!(out, " (thread {})", GetCurrentThreadId());
            let length = out.position() as u32;
            let mut written = 0;
            WriteFile(GetStdHandle(STD_ERROR_HANDLE), text.as_ptr(), length, &raw mut written, std::ptr::null_mut());
        }
        EXCEPTION_CONTINUE_SEARCH
    }
    // SAFETY: the filter is a plain function that lives as long as the process.
    unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
}

pub fn main(args: Vec<OsString>) -> u8 {
    #[cfg(windows)]
    log_crashes();
    let options = match options(args) {
        Ok(options) => options,
        Err(why) => {
            eprintln!("battleplan-cli session-host: {why}");
            return 2;
        }
    };
    crate::entry::keep_driver_shaders_in(&sessions::shared_cache(&options.agent));
    let folder = sessions::folder(&options.agent, &options.id);
    let mut held = sessions::hold(&folder);
    for _ in 0..20 {
        if !matches!(held, Ok(None)) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        held = sessions::hold(&folder);
    }
    let held = match held {
        Ok(Some(held)) => held,
        Ok(None) => {
            eprintln!("battleplan-cli session-host: session {} is already running", options.id);
            return 2;
        }
        Err(error) => {
            eprintln!("battleplan-cli session-host: {}: {error}", folder.display());
            return 1;
        }
    };
    let run = options.run;
    let keep = Arc::new(AtomicBool::new(options.keep));
    let kept = Arc::clone(&keep);
    let hosted = std::thread::Builder::new()
        .name("battleplan session".into())
        .stack_size(crate::window::FRAME_STACK)
        .spawn(move || host(&options, &kept))
        .map_err(|error| Unhosted::from(error.to_string()))
        .and_then(|thread| thread.join().map_err(|_| Unhosted::from("the session stopped unexpectedly".to_owned())))
        .and_then(|done| done);
    let code = match hosted {
        Ok(()) => 0,
        Err(Unhosted { why, exit }) => {
            eprintln!("battleplan-cli session-host: {why}");
            exit
        }
    };
    if code == 0 && !keep.load(Ordering::Acquire) {
        let _ = held.discard_run(run);
    }
    code
}

fn copy_profile(from: &Path, to: &Path) -> Result<(), String> {
    let (source, target) = (crate::io::Documents::under(from), crate::io::Documents::under(to));
    std::fs::create_dir_all(to).map_err(|error| format!("{}: {error}", to.display()))?;
    for (from, to) in [(&source.settings, &target.settings), (&source.layouts, &target.layouts), (&source.notes, &target.notes)] {
        if from.is_file() {
            std::fs::copy(from, to).map_err(|error| format!("copying {}: {error}", from.display()))?;
        }
    }
    Ok(())
}

pub struct Headless {
    pub(super) shell: Shell,
    pub(super) driver: Driver,
    pub(super) scale: f32,
    pub(super) out: PathBuf,
    pub(super) id: String,
}

impl Headless {
    pub(super) fn drawing(&self) -> bool {
        self.driver.drawing
    }
}

impl Frames for Headless {
    fn shell(&mut self) -> &mut Shell {
        &mut self.shell
    }

    fn view(&self) -> &Shell {
        &self.shell
    }

    fn turn(&mut self, dt: f64, mut app: Vec<AppEvent>, mut events: Vec<egui::Event>) -> Result<(), String> {
        self.driver.turn(&mut self.shell, dt, &mut app, &mut events)
    }

    fn shot(&mut self) -> Result<app_capture::Shot, String> {
        self.driver.shot(&self.shell)
    }

    fn shot_region(&mut self, clip: [u32; 4]) -> Result<app_capture::Shot, String> {
        self.driver.shot_region(&self.shell, clip)
    }

    fn popout_shot(&mut self) -> Result<Option<(app_capture::Shot, f32)>, String> {
        if self.driver.popout.is_none() {
            return Ok(None);
        }
        self.driver.popout_shot(&self.shell).map(|shot| Some((shot, self.shell.pixels_per_point)))
    }

    fn drawing(&self) -> bool {
        self.driver.drawing
    }

    fn set_drawing(&mut self, on: bool) {
        self.driver.drawing = on;
    }

    fn hold_clock(&mut self, on: bool) {
        self.driver.clock_held = on;
    }

    fn draw_once(&mut self) -> Result<(), String> {
        let (mut app, mut events) = (Vec::new(), Vec::new());
        self.driver.draw_once(&mut self.shell, &mut app, &mut events)
    }

    fn wait_wake(&self, within: Duration) {
        self.driver.woken.wait(within);
    }

    fn as_headless_mut(&mut self) -> Option<&mut Headless> {
        Some(self)
    }

    fn resize(&mut self, size: [u32; 2], scale: Option<f32>) -> Result<(), String> {
        self.driver.resize(&self.shell, size);
        if let Some(scale) = scale {
            self.scale = scale;
            self.driver.pixels_per_point = scale;
        }
        Ok(())
    }

    fn size(&self) -> [u32; 2] {
        self.driver.window.size
    }

    fn scale(&self) -> f32 {
        self.scale
    }

    fn window(&self) -> bool {
        false
    }

    fn out(&self) -> PathBuf {
        self.out.clone()
    }

    fn session(&self) -> String {
        self.id.clone()
    }
}

#[derive(Default)]
struct Serving {
    stopping: bool,
    relays: usize,
    active: Option<Arc<AtomicBool>>,
}

impl Serving {
    fn busy(&self) -> bool {
        self.relays != 0 || self.active.is_some()
    }

    fn stop_if_idle(&mut self) -> bool {
        if self.stopping || self.busy() {
            return false;
        }
        self.stopping = true;
        true
    }

    fn admit(&mut self) -> bool {
        if self.stopping {
            return false;
        }
        self.relays += 1;
        true
    }

    fn cancel(&self) {
        if let Some(active) = &self.active {
            active.store(true, Ordering::Release);
        }
    }
}

fn serve(mut listener: Listener, asks: Sender<Option<Call>>, serving: Arc<Mutex<Serving>>, keep: Arc<AtomicBool>) {
    loop {
        let stream = match listener.accept() {
            Ok(stream) => stream,
            Err(error) => {
                eprintln!("battleplan-cli session-host: the control pipe stopped accepting requests: {error}");
                return;
            }
        };
        let (asks, serving, keep) = (asks.clone(), Arc::clone(&serving), Arc::clone(&keep));
        let _ = std::thread::Builder::new().name("battleplan session reply".into()).spawn(move || {
            let mut stream = stream;
            while let Ok(Some(frame)) = channel::read_frame(&mut stream) {
                match frame["control"].as_str() {
                    Some("ping") => {
                        let busy = serving.lock().unwrap_or_else(PoisonError::into_inner).busy();
                        drop(channel::write_frame(&mut stream, &json!({ "pong": true, "busy": busy })));
                    }
                    Some("stop" | "stopIfIdle") => {
                        let stopping = {
                            let mut serving = serving.lock().unwrap_or_else(PoisonError::into_inner);
                            if frame["control"] == "stopIfIdle" {
                                frame["pid"] == std::process::id() && serving.stop_if_idle()
                            } else {
                                if frame["keep"] == true {
                                    keep.store(true, Ordering::Release);
                                }
                                serving.stopping = true;
                                serving.cancel();
                                true
                            }
                        };
                        let _ = channel::write_frame(&mut stream, &json!({ "stopping": stopping }));
                        if stopping {
                            let _ = asks.send(None);
                        }
                        return;
                    }
                    Some("cancel") => {
                        serving.lock().unwrap_or_else(PoisonError::into_inner).cancel();
                        let _ = channel::write_frame(&mut stream, &json!({ "cancelled": true }));
                    }
                    _ => {
                        let closing = || Reply::failed(Failure::unavailable("session.unknown", "The session is closing.")).into_envelope("session");
                        if !serving.lock().unwrap_or_else(PoisonError::into_inner).admit() {
                            let _ = channel::write_frame(&mut stream, &closing());
                            return;
                        }
                        let relayed = channel::relay(&mut stream, frame, |call| drop(asks.send(Some(call))), closing);
                        serving.lock().unwrap_or_else(PoisonError::into_inner).relays -= 1;
                        if relayed.is_err() {
                            return;
                        }
                    }
                }
            }
        });
    }
}

struct Unhosted {
    why: String,
    exit: u8,
}

impl From<String> for Unhosted {
    fn from(why: String) -> Self {
        Unhosted { why, exit: 1 }
    }
}

fn host(options: &Options, keep: &Arc<AtomicBool>) -> Result<(), Unhosted> {
    let folder = sessions::run_folder(&sessions::folder(&options.agent, &options.id), options.run);
    let data = folder.join("data");
    let out = folder.join("out");
    std::fs::create_dir(&out).map_err(|error| format!("{}: {error}", out.display()))?;
    let cache = sessions::shared_cache(&options.agent);
    std::fs::create_dir_all(&cache).map_err(|error| format!("{}: {error}", cache.display()))?;
    let chosen = platform::Folders::under(&data, &data).with_cache(&cache);
    if let Some(profile) = &options.profile {
        copy_profile(profile, &chosen.config().map_err(|error| error.to_string())?)?;
    }
    let saved = super::settings_of(&chosen)?.folders;
    let user = options.user.clone().or_else(|| options.profile_user.clone());
    let game = options.game.clone().or_else(|| saved.game.clone());
    let detected = if game.is_none() || user.is_none() { crate::detect::detect_folders(None) } else { crate::detect::Detected::default() };
    let args = crate::args::Args { data: Some(data), headless: true, game: options.game.clone().or_else(|| saved.game.is_none().then_some(detected.game).flatten()), user: user.or(detected.user), ..crate::args::Args::default() };
    let (folders, set_aside) = crate::entry::folders(&args, crate::entry::enter(chosen)?, crate::entry::NetworkFolders::CheckedNow)?;
    let overrides = crate::entry::overrides(&args, set_aside);
    let prepared_gpu = crate::gpu_startup::prepare_single_threaded(&folders.data);
    let woken = Woken::default();
    let (size, scale, wake) = (options.size, options.scale, woken.wake());
    let (prepared, gpu) = std::thread::scope(|scope| {
        let preparing = std::thread::Builder::new()
            .name("battleplan prep".into())
            .stack_size(crate::window::FRAME_STACK)
            .spawn_scoped(scope, move || Shell::prepare(folders, &overrides, size, scale, wake))
            .map_err(|error| error.to_string())?;
        let gpu = Gpu::open_headless().map_err(|why| Unhosted { why, exit: NO_GPU })?;
        let prepared = preparing.join().map_err(|_| "The shell preparation stopped unexpectedly.".to_owned())??;
        Ok::<_, Unhosted>((prepared, gpu))
    })?;
    let info = gpu.map.adapter.get_info();
    let gpu_json = json!({ "adapter": info.name, "backend": format!("{:?}", info.backend).to_lowercase(), "software": info.device_type == wgpu::DeviceType::Cpu });
    let instance = gpu.instance().clone();
    let mut shell = Shell::assemble(prepared, gpu, Some(prepared_gpu), options.size, options.scale)?;
    shell.agent_file = Some(crate::shell::AgentFile::default());
    let driver = Driver::new(&shell, options.size, options.scale, woken, instance);
    if let Some(scheme) = &options.scheme {
        let chosen = match scheme.as_str() {
            "light" => app_state::settings::Scheme::Light,
            _ => app_state::settings::Scheme::Dark,
        };
        let event = crate::script::scheme(&shell, chosen);
        let mut events = Vec::new();
        let mut app = vec![event];
        let mut held = driver;
        held.turn(&mut shell, 0.0, &mut app, &mut events)?;
        return Ok(run(options, keep, Headless { shell, driver: held, scale: options.scale, out, id: options.id.clone() }, gpu_json)?);
    }
    Ok(run(options, keep, Headless { shell, driver, scale: options.scale, out, id: options.id.clone() }, gpu_json)?)
}

fn run(options: &Options, keep: &Arc<AtomicBool>, mut frames: Headless, gpu: Value) -> Result<(), String> {
    let pipe = sessions::pipe_name(&options.agent, &options.id).map_err(|failure| failure.message)?;
    let listener = Listener::bind(&pipe).map_err(|error| format!("{pipe}: {error}"))?;
    let (asks, asked) = mpsc::channel();
    let serving = Arc::new(Mutex::new(Serving::default()));
    {
        let (serving, keep) = (Arc::clone(&serving), Arc::clone(keep));
        std::thread::Builder::new().name("battleplan session pipe".into()).spawn(move || serve(listener, asks, serving, keep)).map_err(|error| error.to_string())?;
    }
    let folder = sessions::folder(&options.agent, &options.id);
    let record = Record {
        id: options.id.clone(),
        pid: std::process::id(),
        pipe: pipe,
        build: super::build_id(),
        schema_version: SCHEMA_VERSION,
        started: sessions::now(),
        idle_minutes: options.idle,
        keep: options.keep,
        run: options.run,
        size: options.size,
        scale: options.scale,
        gpu,
        started_by: None,
        stop_if_idle: true,
    };
    sessions::write(&folder, &record).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut operator = Operator::new(&mut frames);
    let idle = (options.idle > 0).then(|| Duration::from_secs(options.idle.saturating_mul(60)));
    let mut last = Instant::now();
    let mut pipe_lost = false;
    loop {
        let wait = idle.map_or(Duration::from_secs(3600), |idle| idle.saturating_sub(last.elapsed()));
        let asked = match asked.recv_timeout(wait) {
            Ok(Some(asked)) => asked,
            Ok(None) => break,
            Err(RecvTimeoutError::Timeout) if idle.is_some_and(|idle| last.elapsed() >= idle) => {
                if serving.lock().unwrap_or_else(PoisonError::into_inner).stop_if_idle() {
                    break;
                }
                last = Instant::now();
                continue;
            }
            Err(RecvTimeoutError::Timeout) => continue,
            Err(RecvTimeoutError::Disconnected) => {
                pipe_lost = true;
                break;
            }
        };
        {
            let mut serving = serving.lock().unwrap_or_else(PoisonError::into_inner);
            if serving.stopping {
                break;
            }
            serving.active = Some(Arc::clone(&asked.cancel));
        }
        let command = asked.request["command"].as_str().unwrap_or("session").to_owned();
        let mut reply = match super::session_request(&asked.request, asked.at.elapsed(), &asked.cancel) {
            Ok(request) => {
                let progress = |value| asked.progress(value);
                let mut ctx = super::Ctx { progress: &progress, cancel: &asked.cancel, local: Some(&mut operator), started: None };
                super::execute(&request, &mut ctx)
            }
            Err(failure) => Reply::failed(failure),
        };
        serving.lock().unwrap_or_else(PoisonError::into_inner).active = None;
        reply.session = Some(options.id.clone());
        asked.finish(reply.into_envelope(&command));
        last = Instant::now();
        if operator.frames.view().exiting() {
            break;
        }
    }
    let Headless { mut shell, .. } = frames;
    let ended = shell.end(Vec::new(), Vec::new());
    shell.leave();
    if pipe_lost {
        return Err("the session ended because no request could reach it".into());
    }
    ended
}

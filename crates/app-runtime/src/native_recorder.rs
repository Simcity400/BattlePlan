mod panel;

use crate::{agent, detect};
use app_agent::{Failure, Reply, request::Request};
use content_reader_layers::{GameExecutable, GatherOptions};
use recorder_replay::{native::{self, LOCK, STATUS}, replay_io};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs::{self, File},
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    thread,
    time::{Duration, Instant},
};

fn failed(error: impl ToString) -> Failure {
    Failure::failed("recorder.refused", error.to_string())
}

fn path(args: &[OsString], key: &str) -> Option<PathBuf> {
    args.windows(2)
        .find(|pair| pair[0] == key)
        .map(|pair| PathBuf::from(&pair[1]))
}

struct Options {
    content: GatherOptions,
    target: PathBuf,
}

fn worker_command() -> Result<Command, Failure> {
    const WORKER: &str = "battleplan-linux-recorder";
    let worker = match std::env::var_os("BATTLEPLAN_RECORDER_DIR").filter(|path| !path.is_empty()) {
        Some(dir) => PathBuf::from(dir).join(WORKER),
        None => std::env::current_exe().map_err(failed)?.with_file_name(WORKER),
    };
    Ok(Command::new(worker))
}

impl Options {
    fn worker(&self, resume: bool) -> Result<Command, Failure> {
        let mut command = worker_command()?;
        command
            .arg("--out")
            .arg(&self.target)
            .arg("--game-dir")
            .arg(&self.content.game_dir)
            .arg("--user-dir")
            .arg(&self.content.user_dir)
            .arg("--cache-dir")
            .arg(&self.content.cache_dir)
            .arg("--confirm");
        if resume {
            command.arg("--continue-last-save");
        }
        Ok(command)
    }

    fn launch(&self, resume: bool) -> Result<Child, Failure> {
        self.worker(resume)?
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(failed)
    }

    fn recover(&self, session: &Path) -> Result<Child, Failure> {
        Command::new(std::env::current_exe().map_err(failed)?)
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .args(["dev", "finalize"])
            .arg(session)
            .arg("--out")
            .arg(&self.target)
            .arg("--game-dir")
            .arg(&self.content.game_dir)
            .arg("--user-dir")
            .arg(&self.content.user_dir)
            .arg("--cache-dir")
            .arg(&self.content.cache_dir)
            .spawn()
            .map_err(failed)
    }
}

fn options(folders: &platform::Folders, args: &[OsString]) -> Result<Option<Options>, Failure> {
    let explicit = path(args, "--game-dir");
    if explicit.is_none()
        && std::env::var_os("STEAM_COMPAT_DATA_PATH")
            .map(PathBuf::from)
            .is_some_and(|prefix| prefix.is_absolute() && prefix.ends_with("394360"))
    {
        return Ok(None);
    }
    let settings = crate::io::settings_of(folders).map_err(failed)?.folders;
    let detected = detect::detect_folders(folders.config().ok().as_deref());
    let Some(game_dir) = explicit.clone().or(settings.game).or(detected.game) else {
        return Ok(None);
    };
    if !matches!(GameExecutable::find(&game_dir), Some(GameExecutable::Native(_))) {
        return if explicit.is_some() {
            Err(failed(format!("No native hoi4 executable in {}", game_dir.display())))
        } else {
            Ok(None)
        };
    }
    let user_dir = path(args, "--user-dir")
        .or(settings.user)
        .or(detected.user)
        .ok_or_else(|| {
            Failure::unavailable(
                "recorder.unconfigured",
                "Choose the native Linux game's user directory in BattlePlan's folder settings.",
            )
        })?;
    let target = path(args, "--out")
        .or(settings.recordings)
        .map_or_else(|| folders.captures(), Ok)
        .map_err(failed)?;
    let cache_dir = path(args, "--cache-dir")
        .or_else(|| {
            std::env::var_os("BATTLEPLAN_CACHE")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
        })
        .map_or_else(|| folders.cache(), Ok)
        .map_err(failed)?;
    Ok(Some(Options {
        target,
        content: GatherOptions {
            game_dir,
            user_dir,
            cache_dir,
            dlc_order: None,
        },
    }))
}

fn active(target: &Path) -> Result<bool, Failure> {
    let file = match File::open(target.join(LOCK)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(failed(error)),
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(failed(error)),
    }
}

fn status(target: &Path) -> Result<Value, Failure> {
    let bytes = fs::read(target.join(STATUS)).map_err(failed)?;
    serde_json::from_slice(&bytes).map_err(failed)
}

fn session_dir(target: &Path, state: &Value) -> Result<PathBuf, Failure> {
    let id = state["id"]
        .as_u64()
        .ok_or_else(|| failed("No current native recording"))?;
    Ok(target.join("sessions").join(id.to_string()))
}

fn refresh(target: &Path) -> Result<Reply, Failure> {
    let session = session_dir(target, &status(target)?)?;
    recorder_replay::refresh::request(&session, || {
        let current = status(target).map_err(|error| error.message)?;
        if !matches!(current["state"].as_str(), Some("waiting" | "recording"))
            || session_dir(target, &current).map_err(|error| error.message)? != session
            || !active(target).map_err(|error| error.message)?
            || session.join("stop").try_exists().map_err(|error| error.to_string())?
            || session.join("discard").try_exists().map_err(|error| error.to_string())?
        {
            return Err("The native recorder is no longer accepting refresh requests.".into());
        }
        Ok(())
    })
    .map_err(failed)?;
    Ok(Reply::ok(json!({"exitCode": 0})))
}

fn stop(target: &Path, state: &Value, discard: bool) -> Result<(), Failure> {
    let session = session_dir(target, state)?;
    let directory = File::open(&session).map_err(failed)?;
    directory.lock().map_err(failed)?;
    let (request, opposite) = if discard {
        ("discard", "stop")
    } else {
        ("stop", "discard")
    };
    if session.join(opposite).try_exists().map_err(failed)? || discard && state["state"] == "saving" {
        return Err(failed("The recorder already received a different stop request."));
    }
    match File::create_new(session.join(request)) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(failed(error)),
    }
}

fn finalize(session: &Path, target: &Path, args: &[OsString]) -> Result<Reply, Failure> {
    let session = session.canonicalize().map_err(failed)?;
    let parent = target.canonicalize().map_err(failed)?.join("sessions");
    if session.parent() != Some(&parent) {
        return Err(failed("Finalize the native session in its original recording library."));
    }
    let _lock = native::lock(target).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            Failure::busy("recorder.busy", "The native recorder is using this library.")
        } else {
            failed(error)
        }
    })?;
    let (game, user) = agent::resolved_install_dirs(None);
    content_reader_layers::set_install_dirs(
        path(args, "--game-dir").unwrap_or(game),
        path(args, "--user-dir").unwrap_or(user),
    );
    if let Some(cache) = path(args, "--cache-dir").or_else(|| platform::process().cache().ok()) {
        content_reader_layers::set_hash_cache_dir(cache);
    }
    let current = status(target).ok().filter(|state| {
        state["id"]
            .as_u64()
            .is_some_and(|id| session == parent.join(id.to_string()))
    });
    let report = |phase: &str, error: Option<&str>| {
        if let Some(mut state) = current.clone() {
            state["state"] = json!(phase);
            state["pid"] = json!(std::process::id());
            state["error"] = json!(error);
            if let Err(why) = replay_io::write_json(&target.join(STATUS), &state) {
                eprintln!("Cannot update native recovery status: {why}");
            }
        }
    };
    report("saving", None);
    let paths = replay_io::finalize_session(&session, target, recorder_derive::writers).map_err(|error| {
        report("failed", Some(&error));
        failed(error)
    })?;
    native::clean_session(&session);
    report("saved", None);
    Ok(Reply::ok(json!({"exitCode": 0, "recordings": paths})))
}

pub(super) fn dev(tool: &str, args: &[OsString]) -> Result<Option<Reply>, Failure> {
    for key in ["--out", "--game-dir", "--user-dir", "--cache-dir"] {
        let mut positions = args.iter().enumerate().filter(|(_, arg)| *arg == key);
        if let Some((index, _)) = positions.next()
            && (positions.next().is_some()
                || args
                    .get(index + 1)
                    .is_none_or(|path| path.is_empty() || path.as_encoded_bytes().starts_with(b"--")))
        {
            return Err(Failure::usage(
                "args.invalid",
                format!("Use {key} once with a directory path."),
            ));
        }
    }
    if tool == "oracle" {
        let mut command = worker_command()?;
        let (game, user) = agent::resolved_install_dirs(None);
        for (key, dir) in [("BATTLEPLAN_GAME_DIR", game), ("BATTLEPLAN_USER_DIR", user)] {
            if !dir.as_os_str().is_empty() && std::env::var_os(key).is_none_or(|path| path.is_empty()) {
                command.env(key, dir);
            }
        }
        if std::env::var_os("BATTLEPLAN_CACHE").is_none_or(|path| path.is_empty()) {
            command.env("BATTLEPLAN_CACHE", platform::process().cache().map_err(failed)?);
        }
        return Err(failed(command.arg(tool).args(args).exec()));
    }
    let Some(target) = path(args, "--out") else {
        return Ok(None);
    };
    if tool == "finalize"
        && let Some(session) = args.first().map(PathBuf::from)
        && session.join("native").is_file()
    {
        return finalize(&session, &target, args).map(Some);
    }
    if tool == "refresh" && active(&target)? {
        return refresh(&target).map(Some);
    }
    if tool == "detach" && active(&target)? {
        let state = status(&target)?;
        stop(&target, &state, false)?;
        return Ok(Some(Reply::ok(json!({"exitCode": 0, "recording": state}))));
    }
    if tool != "record" {
        return Ok(None);
    }
    let Some(options) = options(platform::process(), args)? else {
        return Ok(None);
    };
    let mut resume = false;
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--out" | "--game-dir" | "--user-dir" | "--cache-dir") => {
                let _ = args.next();
            }
            Some("--continue-last-save") => resume = true,
            Some("--once") => {}
            _ => {
                return Err(Failure::usage(
                    "args.invalid",
                    format!("Unsupported native recording argument {}", arg.to_string_lossy()),
                ));
            }
        }
    }
    let error = options.worker(resume)?.exec();
    Err(failed(format!("Cannot start the native Linux recorder: {error}")))
}

fn control(options: Options, command: &str, timeout: Option<f64>, discard: bool) -> Result<Reply, Failure> {
    let target = &options.target;
    let running = active(target)?;
    if command == "record status" {
        if !running {
            return Ok(Reply::ok(json!({"recorder": "notRunning"})));
        }
        let state = status(target)?;
        if matches!(
            state["state"].as_str(),
            Some("failed" | "saved" | "discarded" | "stopped")
        ) {
            return Ok(Reply::ok(json!({"recorder": "notRunning"})));
        }
        return Ok(Reply::ok(summary(target, &state)));
    }
    let starting = command == "record start";
    let default = if starting { 120.0 } else { 60.0 };
    let deadline = Instant::now() + Duration::from_secs_f64(timeout.unwrap_or(default).clamp(1.0, 3600.0));
    let mut child = None;
    let mut expected = None;
    if starting {
        if !running {
            child = Some(options.launch(false)?);
        }
    } else {
        if !running {
            return Err(Failure::unavailable(
                "recorder.notRunning",
                "The native recorder is idle.",
            ));
        }
        let state = status(target)?;
        expected = state["id"].as_u64();
        stop(target, &state, discard)?;
    }
    loop {
        let exited = child
            .as_mut()
            .map(|instance| instance.try_wait())
            .transpose()
            .map_err(failed)?
            .flatten();
        if let Ok(state) = status(target)
            && child.as_ref().is_none_or(|instance| state["pid"] == instance.id())
            && expected.is_none_or(|id| state["id"] == id)
        {
            match state["state"].as_str() {
                Some("failed") => {
                    if let Some(instance) = child.as_mut() {
                        instance.wait().map_err(failed)?;
                    }
                    return Err(failed(state["error"].as_str().unwrap_or("Native capture failed")));
                }
                Some("recording") if starting => return Ok(Reply::ok(summary(target, &state))),
                Some("discarded" | "saved" | "stopped") if !starting => {
                    let discarded = state["state"] == "discarded";
                    if discarded != discard {
                        return Err(failed("The recorder had already started saving."));
                    }
                    return Ok(Reply::ok(json!({
                        "recorder": "notRunning", "phase": state["state"], "discarded": discarded,
                        "missedHours": state["missedHours"], "coverage": coverage(&state),
                    })));
                }
                _ => {}
            }
        }
        if exited.is_some() || (child.is_none() && !active(target)?) {
            return Err(failed("The native recorder closed before the request completed."));
        }
        if Instant::now() >= deadline {
            return Err(Failure::timeout(if starting {
                "The native recorder is still starting. Load a campaign and use record status to check progress."
            } else {
                "The native recorder is still stopping. Check record status for progress."
            }));
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn summary(target: &Path, state: &Value) -> Value {
    let last = state["hour"].as_i64().and_then(|hour| {
        game_model::calendar::game_date(hour as i32).map(|date| {
            json!({
                "hour": hour, "date": format!("{}.{}.{}.{}", date.year, date.month, date.day, date.hour)
            })
        })
    });
    json!({
        "recorder": "running", "phase": state["state"], "coverage": coverage(state),
        "recording": {"session": state["session"], "state": state["state"], "last": last, "missedHours": state["missedHours"]},
        "settings": {"saveFolder": target},
    })
}

fn coverage(state: &Value) -> &str {
    state["coverage"].as_str().unwrap_or(native::COVERAGE)
}

pub(super) fn record(folders: &platform::Folders, request: &Request) -> Result<Option<Reply>, Failure> {
    let Some(options) = options(folders, &[])? else {
        return Ok(None);
    };
    control(
        options,
        request.command.name,
        request.number("timeout"),
        request.flag("discard"),
    )
    .map(Some)
}

pub fn show_panel() -> Result<ExitCode, Failure> {
    let setup = match options(platform::process(), &[]) {
        Ok(Some(options)) => Ok(options),
        Ok(None) => match crate::recorder_launch::windows_panel() {
            Ok(()) => return Ok(ExitCode::SUCCESS),
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    };
    panel::run(setup)
}

use crate::{agent, detect};
use app_agent::{Failure, Reply, request::Request};
use content_reader_layers::{GameExecutable, GatherOptions};
use recorder_replay::{native, replay_io};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    fs::{self, File},
    io,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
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

fn options(folders: &platform::Folders, args: &[OsString]) -> Result<Option<Options>, Failure> {
    let explicit = path(args, "--game-dir");
    if explicit.is_none()
        && std::env::var_os("STEAM_COMPAT_DATA_PATH")
            .map(PathBuf::from)
            .is_some_and(|prefix| prefix.is_absolute() && prefix.ends_with("394360"))
    {
        return Ok(None);
    }
    let settings = agent::settings_of(folders).map_err(failed)?.folders;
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

const LOCK: &str = ".native-recorder.lock";
const STATUS: &str = ".native-recorder.json";

fn lock(target: &Path) -> Result<File, Failure> {
    fs::create_dir_all(target).map_err(failed)?;
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .read(true)
        .open(target.join(LOCK))
        .map_err(failed)?;
    file.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => Failure::busy("recorder.busy", "The native recorder is using this library."),
        fs::TryLockError::Error(error) => failed(error),
    })?;
    Ok(file)
}

fn active(target: &Path) -> Result<bool, Failure> {
    let file = match File::open(target.join(LOCK)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(failed(error)),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(fs::TryLockError::WouldBlock) => Ok(true),
        Err(fs::TryLockError::Error(error)) => Err(failed(error)),
    }
}

fn status(target: &Path) -> Result<Value, Failure> {
    let bytes = fs::read(target.join(STATUS)).map_err(failed)?;
    serde_json::from_slice(&bytes).map_err(failed)
}

fn stop(target: &Path, state: &Value, discard: bool) -> Result<(), Failure> {
    let id = state["id"]
        .as_u64()
        .ok_or_else(|| failed("No current native recording"))?;
    let request = if discard { "discard" } else { "stop" };
    File::create_new(target.join("sessions").join(id.to_string()).join(request))
        .map(drop)
        .or_else(|error| {
            if error.kind() == io::ErrorKind::AlreadyExists {
                Ok(())
            } else {
                Err(error)
            }
        })
        .map_err(failed)?;
    Ok(())
}

fn sampled(
    result: io::Result<native::Sample>,
    failure_started: &mut Option<Instant>,
    now: Instant,
) -> io::Result<Option<i32>> {
    match result {
        Ok(native::Sample::Written(hour)) => {
            *failure_started = None;
            Ok(Some(hour))
        }
        Ok(native::Sample::Unchanged) => {
            *failure_started = None;
            Ok(None)
        }
        Ok(native::Sample::Pending) => Ok(None),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
            let since = failure_started.get_or_insert(now);
            if now.duration_since(*since) > Duration::from_secs(3) {
                Err(error)
            } else {
                Ok(None)
            }
        }
        Err(error) => Err(error),
    }
}

fn save(
    last: Option<i32>,
    problem: Option<io::Error>,
    report: impl Fn(&str) -> Result<(), Failure>,
    publish: impl FnOnce() -> Result<Vec<PathBuf>, String>,
) -> Result<Vec<PathBuf>, Failure> {
    if last.is_none()
        && let Some(error) = problem
    {
        return Err(failed(error));
    }
    if let Err(error) = report("saving") {
        eprintln!("Cannot report native recording progress: {}", error.message);
    }
    let paths = publish().map_err(|error| match &problem {
        Some(cause) => failed(format!("Native capture stopped early: {cause}. Saving failed: {error}")),
        None => failed(error),
    })?;
    if let (Some(error), Some(hour)) = (problem, last) {
        return Err(failed(format!(
            "Native capture stopped early: {error}. Saved through game hour {hour}."
        )));
    }
    report("saved").map_err(|error| {
        failed(format!(
            "Recording saved. Could not update the recorder status: {}",
            error.message
        ))
    })?;
    Ok(paths)
}

fn run(options: Options, resume: bool) -> Result<Reply, Failure> {
    let target = options.target;
    let _lock = lock(&target)?;
    let id = native::session_id().map_err(failed)?;
    let sessions = target.join("sessions");
    fs::create_dir_all(&sessions).map_err(failed)?;
    let session = sessions.join(id.to_string());
    fs::create_dir(&session).map_err(failed)?;
    File::create(session.join("native")).map_err(failed)?;
    let report = |state: &str, hour: Option<i32>, missed: u64, error: Option<&str>| {
        let status = json!({
            "id": id, "pid": std::process::id(), "state": state, "session": session, "hour": hour,
            "coverage": native::COVERAGE, "missedHours": missed, "error": error,
        });
        let path = target.join(STATUS);
        if state == "recording" {
            // The lock is the liveness check. Publish progress atomically without a disk barrier per hour.
            let temporary = session.join("progress.json");
            fs::write(&temporary, serde_json::to_vec(&status).map_err(failed)?).map_err(failed)?;
            fs::rename(temporary, path).map_err(failed)
        } else {
            replay_io::write_json(&path, &status).map_err(failed)
        }
    };
    let mut missed = 0;
    report("starting", None, missed, None)?;
    let result: Result<Reply, Failure> = (|| {
        let game = native::Installation::verify(options.content)
            .map_err(|error| Failure::unavailable("recorder.nativeLayout", error.to_string()))?;
        let stop_file = session.join("stop");
        let discard = session.join("discard");
        let stopping = || stop_file.exists() || discard.exists();
        let mut recorder = game.launch(&session, resume, stopping).map_err(failed)?;
        report("waiting", None, missed, None)?;
        let mut last = None;
        let mut problem = None;
        let mut failure_started = None;
        while !stopping() {
            match recorder.exited() {
                Ok(false) => {}
                Ok(true) => break,
                Err(error) => {
                    problem = Some(error);
                    break;
                }
            }
            match sampled(recorder.sample(), &mut failure_started, Instant::now()) {
                Ok(Some(hour)) => {
                    last = Some(hour);
                    missed = recorder.missed_hours;
                    if let Err(error) = report("recording", last, missed, None) {
                        problem = Some(io::Error::other(error.message));
                        break;
                    }
                }
                Ok(None) => {}
                Err(error) => {
                    problem = Some(error);
                    break;
                }
            }
            thread::sleep(Duration::from_millis(4));
        }
        if discard.is_file() {
            drop(recorder);
            fs::remove_dir_all(&session).map_err(failed)?;
            report("discarded", last, missed, None)?;
            return Ok(Reply::ok(json!({"exitCode": 0, "discarded": true})));
        }
        let paths = save(
            last,
            problem,
            |state| report(state, last, missed, None),
            || recorder.finish(&target),
        )?;
        Ok(Reply::ok(
            json!({"exitCode": 0, "recordings": paths, "missedHours": missed}),
        ))
    })();
    if let Err(error) = &result
        && let Err(status_error) = report("failed", None, missed, Some(&error.message))
    {
        eprintln!("Cannot report native recording failure: {}", status_error.message);
    }
    result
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
    let Some(target) = path(args, "--out") else {
        return Ok(None);
    };
    if tool == "finalize"
        && let Some(session) = args.first().map(PathBuf::from)
        && session.join("native").is_file()
    {
        let _lock = lock(&target)?;
        if let Some(source) = session.parent().and_then(Path::parent)
            && source.canonicalize().map_err(failed)? != target.canonicalize().map_err(failed)?
        {
            return Err(failed("Finalize the native session in its original recording library."));
        }
        let paths = replay_io::finalize_session(&session, &target).map_err(failed)?;
        return Ok(Some(Reply::ok(json!({"exitCode": 0, "recordings": paths}))));
    }
    if tool == "refresh" && active(&target)? {
        return Err(Failure::unavailable(
            "recorder.restartRequired",
            "Native HOI4 loads its content at launch. Restart the game through the recorder to change the mod stack.",
        ));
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
    run(options, resume).map(Some)
}

fn control(options: Options, command: &str, timeout: Option<f64>, discard: bool) -> Result<Reply, Failure> {
    let target = &options.target;
    let running = active(target)?;
    if command == "record status" {
        if !running {
            return Ok(Reply::ok(json!({"recorder": "notRunning"})));
        }
        let state = status(target)?;
        if matches!(state["state"].as_str(), Some("failed" | "saved" | "discarded")) {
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
            let game = &options.content;
            let instance = Command::new(std::env::current_exe().map_err(failed)?)
                .process_group(0)
                .args(["dev", "record", "--out"])
                .arg(target)
                .arg("--game-dir")
                .arg(&game.game_dir)
                .arg("--user-dir")
                .arg(&game.user_dir)
                .arg("--cache-dir")
                .arg(&game.cache_dir)
                .args(["--once", "--confirm"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(failed)?;
            child = Some(instance);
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
                Some("discarded" | "saved") if !starting => {
                    let discarded = state["state"] == "discarded";
                    if discarded != discard {
                        return Err(failed("The recorder had already started saving."));
                    }
                    return Ok(Reply::ok(json!({
                        "recorder": "notRunning", "phase": state["state"], "discarded": discarded,
                        "missedHours": state["missedHours"],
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
        "recorder": "running", "phase": state["state"], "coverage": native::COVERAGE,
        "recording": {"session": state["session"], "state": state["state"], "last": last, "missedHours": state["missedHours"]},
        "settings": {"saveFolder": target},
    })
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

pub(super) fn panel() -> Result<Option<ExitCode>, Failure> {
    use rfd::{MessageButtons, MessageDialog, MessageDialogResult};
    let Some(options) = options(platform::process(), &[])? else {
        return Ok(None);
    };
    let running = active(&options.target)?;
    let instruction = if running {
        "Stop the native recording and save the captured hours?"
    } else {
        "Launch Hearts of Iron IV and start recording when you load a campaign? Open BattlePlan Recorder again to stop and save."
    };
    let dialog = || MessageDialog::new().set_title("BattlePlan Recorder");
    let choice = dialog()
        .set_description(format!(
            "{instruction}\n\n{}\n\nSave folder: {}",
            native::COVERAGE,
            options.target.display()
        ))
        .set_buttons(MessageButtons::YesNo)
        .show();
    if choice == MessageDialogResult::Yes {
        let result = if running {
            control(options, "record stop", None, false)
        } else {
            run(options, false)
        };
        match result {
            Err(failure) => {
                dialog().set_description(failure.message).show();
                return Ok(Some(ExitCode::FAILURE));
            }
            Ok(reply) if !running => {
                if let Ok(saved) = reply.result
                    && let Some(count) = saved["missedHours"].as_u64().filter(|&n| n != 0)
                {
                    dialog().set_description(format!(
                        "BattlePlan saved the recording with gaps. Missed game hours: {count}. You can see the gaps in the campaign history."
                    )).show();
                }
            }
            Ok(_) => {}
        }
    }
    Ok(Some(ExitCode::SUCCESS))
}

#[test]
fn recorder_oracle_native_retries_only_continuous_read_failures() {
    let now = Instant::now();
    let mut since = None;
    let busy = || Err(io::Error::from(io::ErrorKind::WouldBlock));
    let later = now + Duration::from_secs(4);
    assert!(sampled(busy(), &mut since, now).is_ok());
    sampled(Ok(native::Sample::Unchanged), &mut since, now).unwrap();
    assert!(sampled(busy(), &mut since, later).is_ok());
    sampled(Ok(native::Sample::Pending), &mut since, later).unwrap();
    assert!(sampled(busy(), &mut since, later + Duration::from_secs(4)).is_err());
    let fatal = Err(io::Error::from(io::ErrorKind::StorageFull));
    assert_eq!(
        sampled(fatal, &mut None, now).unwrap_err().kind(),
        io::ErrorKind::StorageFull
    );
}

#[test]
fn recorder_oracle_native_status_failure_still_publishes_completed_hours() {
    let mut published = false;
    let error = save(
        Some(37),
        Some(io::Error::other("progress write failed")),
        |_| Err(failed("status write failed")),
        || {
            published = true;
            Ok(vec![PathBuf::from("campaign.battleplan")])
        },
    )
    .unwrap_err();
    assert!(published);
    assert!(error.message.contains("progress write failed"));
    assert!(error.message.contains("37"));
    let error = save(
        Some(37),
        Some(io::Error::other("capture interrupted")),
        |_| Err(failed("status write failed")),
        || Err("cannot publish journal".into()),
    )
    .unwrap_err();
    assert!(error.message.contains("capture interrupted"));
    assert!(error.message.contains("cannot publish journal"));
}

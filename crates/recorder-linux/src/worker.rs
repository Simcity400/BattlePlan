use crate::native::{self, Progress};
use app_agent::{Failure, Reply};
use content_reader_layers::GatherOptions;
use recorder_replay::{
    native::{COVERAGE, STATUS},
    replay_io,
};
use serde_json::json;
use std::{
    ffi::OsString,
    fs::{self, File},
    io,
    path::PathBuf,
    process::ExitCode,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

impl Progress {
    fn coverage(&self) -> String {
        if let Some(reason) = &self.command_failure {
            let reason = reason.trim_end_matches('.');
            format!("Native Linux recording. {reason}. Orders, eAPM, peace settlements, production and combat data may be missing. Event history, power changes and equipment losses can be partial.")
        } else {
            COVERAGE.to_owned()
        }
    }
}

pub fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1).peekable();
    let (name, result) = if args.peek().is_some_and(|arg| arg == "oracle") {
        let result = recorder_oracle::oracle::command(args.skip(1).collect())
            .map(|()| Reply::ok(json!({ "exitCode": 0 })))
            .map_err(|error| {
                Failure::failed("dev.failed", error.to_string()).details(json!({ "exitCode": 1 }))
            });
        ("dev oracle", result)
    } else {
        ("dev record", record(args.collect()))
    };
    let reply = result.unwrap_or_else(Reply::failed);
    println!("{}", reply.envelope(name));
    ExitCode::from(reply.exit())
}

fn record(mut args: Vec<OsString>) -> Result<Reply, Failure> {
    let resume = args.last().is_some_and(|arg| arg == "--continue-last-save");
    if resume {
        args.pop();
    }
    let usage = || {
        Failure::usage(
            "args.invalid",
            "Use battleplan-cli dev record --out DIR --confirm.",
        )
    };
    let [
        out,
        target,
        game,
        game_dir,
        user,
        user_dir,
        cache,
        cache_dir,
        confirm,
    ] = args.as_slice()
    else {
        return Err(usage());
    };
    if out != "--out"
        || game != "--game-dir"
        || user != "--user-dir"
        || cache != "--cache-dir"
        || confirm != "--confirm"
        || [target, game_dir, user_dir, cache_dir]
            .iter()
            .any(|dir| dir.is_empty())
    {
        return Err(usage());
    }
    let content = GatherOptions {
        game_dir: game_dir.into(),
        user_dir: user_dir.into(),
        cache_dir: cache_dir.into(),
        dlc_order: None,
    };
    run(content, target.into(), resume)
}

fn failed(error: impl ToString) -> Failure {
    Failure::failed("recorder.refused", error.to_string())
}

fn sampled(
    result: io::Result<native::Sample>,
    failures: &mut Option<(Instant, Instant)>,
    now: Instant,
) -> io::Result<bool> {
    const TOLERANCE: Duration = Duration::from_secs(3);
    match result {
        Ok(native::Sample::Pending) => Ok(false),
        Ok(sample) => {
            *failures = None;
            Ok(matches!(sample, native::Sample::Written))
        }
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
            let (first, last) = failures.get_or_insert((now, now));
            if now.duration_since(*last) > TOLERANCE + native::BOUNDARY_WAIT {
                *first = now;
            }
            *last = now;
            if now.duration_since(*first) > TOLERANCE {
                Err(error)
            } else {
                Ok(false)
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
        Some(cause) => failed(format!(
            "Native capture stopped early: {cause}. Saving failed: {error}"
        )),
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

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

fn stop_on_interrupt() -> Result<(), Failure> {
    extern "C" fn request_stop(_: libc::c_int) {
        INTERRUPTED.store(true, Ordering::Relaxed);
    }
    for signal in [libc::SIGINT, libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the recorder process owns these signals. The handler lives until exit and only sets a lock-free atomic.
        if unsafe { libc::signal(signal, request_stop as *const () as libc::sighandler_t) }
            == libc::SIG_ERR
        {
            return Err(failed(io::Error::last_os_error()));
        }
    }
    Ok(())
}

fn run(content: GatherOptions, target: PathBuf, resume: bool) -> Result<Reply, Failure> {
    let _lock = recorder_replay::native::lock(&target).map_err(|error| {
        if error.kind() == io::ErrorKind::WouldBlock {
            Failure::busy(
                "recorder.busy",
                "The native recorder is using this library.",
            )
        } else {
            failed(error)
        }
    })?;
    stop_on_interrupt()?;
    let id = native::session_id().map_err(failed)?;
    let sessions = target.join("sessions");
    fs::create_dir_all(&sessions).map_err(failed)?;
    let session = sessions.join(id.to_string());
    fs::create_dir(&session).map_err(failed)?;
    File::create(session.join("native")).map_err(failed)?;
    let report = |state: &str, progress: &Progress, error: Option<&str>| {
        let status = json!({
            "id": id, "pid": std::process::id(), "state": state, "session": session, "hour": progress.last,
            "coverage": progress.coverage(), "missedHours": progress.missed_hours, "error": error,
        });
        let path = target.join(STATUS);
        if state == "recording" {
            let temporary = session.join("progress.json");
            fs::write(&temporary, serde_json::to_vec(&status).map_err(failed)?).map_err(failed)?;
            fs::rename(temporary, path).map_err(failed)
        } else {
            replay_io::write_json(&path, &status).map_err(failed)
        }
    };
    let mut progress = Progress::default();
    let result: Result<Reply, Failure> = (|| {
        report("starting", &progress, None)?;
        let game = native::Installation::verify(content)
            .map_err(|error| Failure::unavailable("recorder.nativeLayout", error.to_string()))?;
        let stop_file = session.join("stop");
        let discard = session.join("discard");
        let stopping =
            || INTERRUPTED.load(Ordering::Relaxed) || stop_file.exists() || discard.exists();
        let cancelled = || {
            let discarded = discard.is_file();
            fs::remove_dir_all(&session).map_err(failed)?;
            report(
                if discarded { "discarded" } else { "stopped" },
                &Progress::default(),
                None,
            )?;
            Ok(Reply::ok(
                json!({"exitCode": 0, "discarded": discarded, "recordings": []}),
            ))
        };
        let mut recorder = match game.launch(&session, resume, stopping) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted && stopping() => {
                return cancelled();
            }
            result => result.map_err(failed)?,
        };
        report("waiting", &progress, None)?;
        let mut problem = None;
        let mut failures = None;
        let mut requests = replay_capture_spool::refresh::Requests::default();
        let mut refresh = false;
        while !stopping() {
            match recorder.exited() {
                Ok(false) => {}
                Ok(true) => break,
                Err(error) => {
                    problem = Some(error);
                    break;
                }
            }
            if let Err(error) = requests.poll(&session, || refresh = true) {
                eprintln!("Native refresh request failed: {error}");
            }
            match sampled(recorder.sample(refresh), &mut failures, Instant::now()) {
                Ok(true) => refresh = false,
                Ok(false) => {}
                Err(error) => {
                    problem = Some(error);
                    break;
                }
            }
            if progress != recorder.progress {
                progress.clone_from(&recorder.progress);
                if let Err(error) = report("recording", &progress, None) {
                    problem = Some(io::Error::other(error.message));
                    break;
                }
            }
            thread::sleep(Duration::from_millis(4));
        }
        if discard.is_file() || (progress.last.is_none() && stopping() && problem.is_none()) {
            drop(recorder);
            return cancelled();
        }
        recorder.stop().map_err(failed)?;
        progress.clone_from(&recorder.progress);
        let paths = save(
            progress.last,
            problem,
            |state| report(state, &progress, None),
            || recorder.finish(&target, recorder_derive::writers),
        )?;
        Ok(Reply::ok(
            json!({"exitCode": 0, "recordings": paths, "missedHours": progress.missed_hours, "coverage": progress.coverage()}),
        ))
    })();
    recorder_replay::native::clean_session(&session);
    if let Err(error) = &result
        && let Err(status_error) = report("failed", &progress, Some(&error.message))
    {
        eprintln!(
            "Cannot report native recording failure: {}",
            status_error.message
        );
    }
    result
}

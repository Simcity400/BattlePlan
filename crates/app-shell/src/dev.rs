use std::ffi::OsString;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use app_agent::request::{self, Asked};
use app_agent::{Failure, Reply};

fn print(reply: &Reply, command: &str) -> ExitCode {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", reply.envelope(command));
    let _ = out.flush();
    ExitCode::from(reply.exit())
}

fn overview() -> String {
    let mut out = String::from("battleplan-cli dev: developer tools (unstable: no JSON stability promise; replies carry \"unstable\": true).\n\n");
    for command in app_agent::registry::shown().filter(|command| command.unstable()) {
        out.push_str(&format!("  {:<24} {}\n", command.name, command.summary));
    }
    out.push_str("\n`battleplan-cli dev TOOL --help` explains one; the tool's own output streams unchanged, then one envelope line.\n");
    out
}

pub fn main(args: Vec<OsString>) -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_default();
    if args.is_empty() || args.first().is_some_and(|first| first == "--help" || first == "-h") {
        print!("{}", overview());
        return ExitCode::SUCCESS;
    }
    let argv = std::iter::once(OsString::from("dev")).chain(args).collect::<Vec<_>>();
    let request = match request::parse(argv.clone(), &cwd) {
        Ok(Asked::Run(request)) if !request.command.args.iter().any(|arg| arg.kind == app_agent::registry::Kind::Rest) => {
            crate::startup::install();
            return ExitCode::from(app_runtime::agent::cli(argv));
        }
        Ok(Asked::Run(request)) => request,
        Ok(Asked::Help { command: Some(command), .. }) => {
            print!("{}", request::help(command));
            return ExitCode::SUCCESS;
        }
        Ok(Asked::Help { command: None, .. }) => {
            print!("{}", overview());
            return ExitCode::SUCCESS;
        }
        Err((command, failure)) => return print(&Reply::failed(failure), command.map_or("dev", |command| command.name)),
    };
    let name = request.command.name;
    let tool = name.trim_start_matches("dev ").to_owned();
    let mut passed = request.list("args");
    if tool == "record" {
        if !request.flag("confirm") {
            return print(&Reply::failed(app_runtime::agent::confirm_refusal(request.command, &request)), name);
        }
        let Some(out) = passed.iter().position(|arg| arg == "--out").and_then(|at| passed.get(at + 1))
            .filter(|path| !path.is_empty() && !path.starts_with("--")).map(PathBuf::from) else {
            return print(&Reply::failed(Failure::usage("dev.outRequired", "Standalone recording writes only into --out, so --out is required.").hint("battleplan-cli dev record --out DIR --confirm")), name);
        };
        if let Some(campaign) = app_runtime::agent::tray_recording() {
            return print(&Reply::failed(Failure::busy("recorder.trayRecording", format!("BattlePlan Recorder is recording {campaign}, so a standalone recorder would fight the user's live session.")).hint("Stop the tray app's recording first, or wait until it saves.")), name);
        }
        if !passed.iter().any(|arg| arg == "--cache-dir") && std::env::var_os("BATTLEPLAN_CACHE").is_none_or(|cache| cache.is_empty()) {
            passed.push("--cache-dir".into());
            passed.push(out.join("cache").display().to_string());
        }
    }
    run(&tool, passed, name)
}

#[cfg(windows)]
mod child;

#[cfg(windows)]
fn run(tool: &str, passed: Vec<String>, name: &str) -> ExitCode {
    use app_runtime::recorder_launch::{RECORDER, beside_replay};
    let recorder = match std::env::var_os("BATTLEPLAN_RECORDER_DIR").filter(|dir| !dir.is_empty()) {
        Some(dir) => PathBuf::from(dir).join(RECORDER),
        None => match beside_replay() {
            Ok(recorder) => recorder,
            Err(why) => return failed(why, name),
        },
    };
    if !recorder.is_file() {
        let folder = recorder.parent().unwrap_or(recorder.as_path());
        return failed(format!("{RECORDER} was not found in {}.", folder.display()), name);
    }
    let mut command = std::process::Command::new(&recorder);
    command.arg("dev").arg(tool).args(passed);
    leave_interrupts_to_the_recorder();
    let (_job, mut child) = match child::spawn(&mut command) {
        Ok(spawned) => spawned,
        Err(error) => return failed(format!("{} could not start: {error}", recorder.display()), name),
    };
    match child.wait() {
        Ok(status) => std::process::exit(status.code().unwrap_or(1)),
        Err(error) => failed(format!("{} could not be waited for: {error}", recorder.display()), name),
    }
}

fn failed(why: String, name: &str) -> ExitCode {
    print(&Reply::failed(Failure::failed("dev.failed", why).details(serde_json::json!({ "exitCode": 1 }))), name)
}

#[cfg(windows)]
fn leave_interrupts_to_the_recorder() {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
    unsafe extern "system" fn wait_for_recorder(kind: u32) -> i32 {
        i32::from(matches!(kind, CTRL_C_EVENT | CTRL_BREAK_EVENT))
    }
    // SAFETY: the handler is a plain function that lives as long as the process and only declines interrupts, which the recorder on the same console receives and answers by saving.
    unsafe { SetConsoleCtrlHandler(Some(wait_for_recorder), 1) };
}

#[cfg(target_os = "linux")]
fn run(tool: &str, passed: Vec<String>, name: &str) -> ExitCode {
    let args: Vec<OsString> = passed.into_iter().map(OsString::from).collect();
    let result = match tool {
        "features" => {
            println!("features: {}", replay_journal::FEATURES.join(", "));
            Ok(())
        }
        "inspect" => recorder_replay::commands::inspect(&args, || {
            "battleplan-cli dev inspect <campaign.battleplan> [--coverage | --characters <substring> --hour <n> --branch <id>]".into()
        }),
        "commands" => recorder_replay::commands::player_commands(args),
        "metrics" => recorder_metrics::metrics::command(args),
        "sizes" => recorder_sizes::sizes::command(args),
        "record" | "detach" | "refresh" | "finalize" | "oracle" => {
            return print(&app_runtime::recorder_launch::dev(tool, &args).unwrap_or_else(Reply::failed), name);
        }
        _ => return print(&Reply::failed(Failure::unavailable("dev.windowsOnly", format!("{name} needs the Windows developer build."))), name),
    };
    match result {
        Ok(()) => print(&Reply::ok(serde_json::json!({ "exitCode": 0 })), name),
        Err(why) => failed(why, name),
    }
}

use std::ffi::OsString;
use std::io::Write;

use app_agent::{Failure, Reply};

pub fn run(args: Vec<OsString>) -> u8 {
    recorder::recording::register_oracle(recorder::recording::Oracle { usage: recorder_oracle::oracle::USAGE, command: recorder_oracle::oracle::command });
    attach_console();
    let tool = args.first().map(|first| first.to_string_lossy().into_owned()).filter(|first| !first.starts_with('-')).unwrap_or_else(|| "record".to_owned());
    let name = format!("dev {tool}");
    let options = if args.first().is_some_and(|first| first == "record") { &args[1..] } else { &args[..] };
    let reply = if tool == "record" && recorder::recording::record_output(options).is_ok_and(|output| output.is_none()) {
        Reply::failed(Failure::usage("dev.outRequired", "Standalone recording writes only into --out, so --out is required.").hint("battleplan-cli dev record --out DIR --confirm"))
    } else {
        match recorder::recording::command(args) {
            Ok(()) => Reply::ok(serde_json::json!({ "exitCode": 0 })),
            Err(why) => Reply::failed(Failure::failed("dev.failed", why).details(serde_json::json!({ "exitCode": 1 }))),
        }
    };
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", reply.envelope(&name));
    let _ = out.flush();
    reply.exit()
}

fn attach_console() {
    use windows_sys::Win32::System::Console::{ATTACH_PARENT_PROCESS, AttachConsole};
    // SAFETY: attaching to the parent's console changes only this process's console; a process that already has one keeps it.
    unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
}

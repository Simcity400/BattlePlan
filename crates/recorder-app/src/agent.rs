use std::path::Path;
use std::time::Duration;

use app_agent::{Failure, Reply};
use recorder::controller;
use replay_settings::recorder_settings::RecorderSettings;
use serde_json::{Value, json};

use crate::host::Host;
use crate::snapshot::{Phase, Snapshot};
use crate::worker::shared_folders;

fn time(hour: Option<i32>) -> Value {
    hour.map_or(Value::Null, |hour| json!({ "hour": hour, "date": game_model::calendar::game_date(hour).map(|d| format!("{}.{}.{}.{}", d.year, d.month, d.day, d.hour)) }))
}

fn phase(phase: Phase) -> &'static str {
    match phase {
        Phase::NoGame => "noGame",
        Phase::NotRecording => "notRecording",
        Phase::Connecting => "connecting",
        Phase::WaitingForCampaign => "waitingForCampaign",
        Phase::Recording => "recording",
        Phase::Saving => "saving",
        Phase::Saved => "saved",
        Phase::Discarded => "discarded",
        Phase::Unsaved => "unsaved",
    }
}

fn waiting_row(campaign: &str, state: &str, (first, last): (Option<i32>, Option<i32>), session: &Path, folder: &Path) -> Value {
    json!({ "campaign": campaign, "state": state, "first": time(first), "last": time(last), "spoolBytes": controller::unsaved_bytes(session, folder, campaign), "session": session, "folder": folder })
}

fn waiting(host: &Host) -> Vec<Value> {
    let (live, held, _) = host.recorder().set_aside();
    let mut rows = Vec::new();
    if let Some((session, folder)) = &live {
        rows.extend(held.iter().map(|kept| waiting_row(&kept.campaign, if kept.saving { "saving" } else { "waiting" }, (kept.unsaved.first_hour, kept.unsaved.last_hour), session, folder)));
    }
    let (folders, default, _) = shared_folders();
    for root in folders.session_roots(&default) {
        let mut sessions = controller::session_folders(&root.canonicalize().unwrap_or(root));
        sessions.sort();
        for session in sessions.iter().rev().filter(|session| live.as_ref().is_none_or(|(live, _)| live != *session)) {
            rows.extend(controller::waiting_campaigns(session).iter().map(|kept| waiting_row(&kept.campaign, if kept.recovered { "recovered" } else { "waiting" }, (kept.first_hour, kept.last_hour), session, &kept.target)));
        }
    }
    rows
}

fn settings() -> Value {
    let settings = RecorderSettings::load();
    let (folders, default, unread) = shared_folders();
    let mut shown = json!({
        "recordEveryCampaign": settings.as_ref().ok().map(|settings| settings.record_every_campaign),
        "autoSave": settings.as_ref().ok().map(|settings| settings.auto_save),
        "saveFolder": unread.is_none().then(|| folders.recordings.unwrap_or(default)),
    });
    let unread: Vec<String> = settings.err().map(|why| format!("The recorder's settings could not be read: {why}")).into_iter().chain(unread).collect();
    if !unread.is_empty() {
        shown["unread"] = json!(unread);
    }
    shown
}

fn status(host: &Host, snapshot: &Snapshot) -> Value {
    let recording = matches!(snapshot.phase, Phase::Recording | Phase::Saving).then(|| {
        json!({
            "state": phase(snapshot.phase),
            "campaign": snapshot.campaign,
            "name": snapshot.name,
            "first": time(snapshot.first_hour),
            "last": time(snapshot.hour),
            "spoolBytes": snapshot.spool_bytes,
            "session": snapshot.session,
            "stopping": snapshot.stopping,
        })
    });
    let mut out = json!({
        "recorder": "running",
        "phase": phase(snapshot.phase),
        "recording": recording,
        "waiting": waiting(host),
        "settings": settings(),
    });
    if let Some(problem) = &snapshot.problem {
        out["problem"] = json!({ "title": problem.title, "reason": problem.reason, "details": problem.details });
    }
    if let Some(warning) = &snapshot.build_warning {
        out["buildWarning"] = json!(warning);
    }
    out
}

fn confirmed(request: &Value) -> Result<(), Failure> {
    if request["args"]["confirm"].as_bool() == Some(true) {
        return Ok(());
    }
    Err(Failure::refused("confirm.required", "Recording needs --confirm. Ask the user, then add --confirm.").details(json!({ "effect": "records" })))
}

fn refused(host: &Host, action: &str, snapshot: &Snapshot) -> Reply {
    let mut message = format!("BattlePlan Recorder didn't {action}.");
    if let Some(problem) = &snapshot.problem {
        message.push(' ');
        message.push_str(&problem.title);
        if let Some(reason) = &problem.reason {
            message.push_str(": ");
            message.push_str(reason);
        }
    }
    Reply::failed(Failure::failed("recorder.refused", message).details(status(host, snapshot)))
}

pub fn answer(host: &Host, request: &Value) -> Reply {
    let current_status = || status(host, &host.recorder().snapshot());
    let seconds = |default: f64| Duration::from_secs_f64(request["args"]["timeout"].as_f64().unwrap_or(default).clamp(1.0, 3600.0));
    match request["command"].as_str().unwrap_or_default() {
        "record status" => Reply::ok(current_status()),
        "record start" => {
            if let Err(failure) = confirmed(request) {
                return Reply::failed(failure);
            }
            match host.recorder().record_and_wait(seconds(120.0)) {
                Some(snapshot) if snapshot.live() => {
                    let mut reply = Reply::ok(status(host, &snapshot));
                    if let Some(warning) = snapshot.build_warning {
                        reply = reply.warn(app_agent::Warning::new("game.unrecognisedBuild", warning));
                    }
                    reply
                }
                Some(snapshot) => refused(host, "start recording", &snapshot),
                None => Reply::failed(Failure::timeout("Recording didn't begin in time; the game may not have a campaign loaded.").details(current_status())),
            }
        }
        "record stop" => {
            if let Err(failure) = confirmed(request) {
                return Reply::failed(failure);
            }
            let discard = request["args"]["discard"].as_bool() == Some(true);
            let snapshot = host.recorder().snapshot();
            let (Phase::Recording, Some(key)) = (snapshot.phase, snapshot.session_key) else {
                return Reply::failed(Failure::unavailable("recorder.notRecording", "Nothing is being recorded."));
            };
            match host.recorder().stop_and_wait(host, discard, key, seconds(60.0)) {
                Err(why) => Reply::failed(Failure::failed("recorder.refused", why)),
                Ok(None) => Reply::failed(Failure::timeout("The recording didn't stop in time.").details(current_status())),
                Ok(Some(ended)) => {
                    let discarded = ended.phase == Phase::Discarded;
                    if discard != discarded
                        || ended.phase == Phase::Unsaved
                        || ended.problem.as_ref().is_some_and(|problem| problem.failure())
                    {
                        return refused(host, if discard { "discard the recording" } else { "save the recording" }, &ended);
                    }
                    Reply::ok(json!({ "recorder": "running", "discarded": discarded, "phase": phase(ended.phase), "recording": null, "waiting": waiting(host) }))
                }
            }
        }
        other => Reply::failed(Failure::usage("command.unknown", format!("BattlePlan Recorder answers record status, start and stop, not {other}."))),
    }
}

pub fn serve(host: Host) {
    let name = match app_agent::channel::endpoint("recorder", &[]) {
        Ok(name) => name,
        Err(why) => {
            eprintln!("BattlePlan Recorder can't take agent requests: {why}");
            return;
        }
    };
    let mut listener = match app_agent::channel::Listener::bind(&name) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("BattlePlan Recorder can't take agent requests at {name}: {error}");
            return;
        }
    };
    let _ = std::thread::Builder::new().name("recorder control".into()).spawn(move || {
        while let Ok(mut stream) = listener.accept() {
            let host = host.clone();
            let _ = std::thread::Builder::new().name("recorder control reply".into()).spawn(move || {
                while let Ok(Some(request)) = app_agent::channel::read_frame(&mut stream) {
                    let command = request["command"].as_str().unwrap_or("record").to_owned();
                    let reply = answer(&host, &request);
                    if app_agent::channel::write_frame(&mut stream, &reply.envelope(&command)).is_err() {
                        return;
                    }
                }
            });
        }
    });
}

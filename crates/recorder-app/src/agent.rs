use std::time::Duration;

use app_agent::{Failure, Reply};
use replay_settings::recorder_settings::RecorderSettings;
use serde_json::{Value, json};

use crate::host::Host;
use crate::snapshot::{Phase, Snapshot};

fn time(hour: Option<i32>) -> Value {
    hour.map_or(Value::Null, |hour| json!({ "hour": hour, "date": game_model::calendar::game_date(hour).map(|d| format!("{}.{}.{}.{}", d.year, d.month, d.day, d.hour)) }))
}

fn phase(phase: Phase) -> &'static str {
    match phase {
        Phase::Waiting => "waiting",
        Phase::NotRecording => "notRecording",
        Phase::Recording => "recording",
        Phase::Saving => "saving",
        Phase::Saved => "saved",
        Phase::Discarded => "discarded",
        Phase::Unsaved => "unsaved",
    }
}

fn status(snapshot: &Snapshot) -> Value {
    let settings = RecorderSettings::load().unwrap_or_default();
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
        "settings": {
            "recordEveryCampaign": settings.record_every_campaign,
            "autoSave": settings.auto_save,
            "saveFolder": save_folder(),
        },
    });
    if let Some(problem) = &snapshot.problem {
        out["problem"] = json!({ "title": problem.title, "reason": problem.reason, "details": problem.details });
    }
    if let Some(warning) = &snapshot.build_warning {
        out["buildWarning"] = json!(warning);
    }
    out
}

fn save_folder() -> std::path::PathBuf {
    let (folders, default, _) = crate::worker::shared_folders();
    folders.recordings.unwrap_or(default)
}

fn confirmed(request: &Value) -> Result<(), Failure> {
    if request["args"]["confirm"].as_bool() == Some(true) {
        return Ok(());
    }
    Err(Failure::refused("confirm.required", "Recording needs --confirm. Ask the user, then add --confirm.").details(json!({ "effect": "records" })))
}

fn refused(action: &str, snapshot: &Snapshot) -> Reply {
    let mut message = format!("BattlePlan Recorder didn't {action}.");
    if let Some(problem) = &snapshot.problem {
        message.push(' ');
        message.push_str(&problem.title);
        if let Some(reason) = &problem.reason {
            message.push_str(": ");
            message.push_str(reason);
        }
    }
    Reply::failed(Failure::failed("recorder.refused", message).details(status(snapshot)))
}

pub fn answer(host: &Host, request: &Value) -> Reply {
    let current_status = || status(&host.recorder().snapshot());
    let seconds = |default: f64| Duration::from_secs_f64(request["args"]["timeout"].as_f64().unwrap_or(default).clamp(1.0, 3600.0));
    match request["command"].as_str().unwrap_or_default() {
        "record status" => Reply::ok(current_status()),
        "record start" => {
            if let Err(failure) = confirmed(request) {
                return Reply::failed(failure);
            }
            match host.recorder().record_and_wait(seconds(120.0)) {
                Some(snapshot) if snapshot.live() => {
                    let mut reply = Reply::ok(status(&snapshot));
                    if let Some(warning) = snapshot.build_warning {
                        reply = reply.warn(app_agent::Warning::new("game.unrecognisedBuild", warning));
                    }
                    reply
                }
                Some(snapshot) => refused("start recording", &snapshot),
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
                        return refused(if discard { "discard the recording" } else { "save the recording" }, &ended);
                    }
                    Reply::ok(json!({ "recorder": "running", "discarded": discarded, "phase": phase(ended.phase), "recording": null }))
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn host() -> Host {
        Host::new(Box::new(|_| {}), Arc::new(crate::worker::Recorder::default()))
    }

    #[test]
    fn recording_needs_confirm_and_a_stop_needs_something_recording() {
        let host = host();
        let start = answer(&host, &json!({ "command": "record start", "args": {} }));
        assert_eq!(start.result.as_ref().unwrap_err().code, "confirm.required", "nothing records before --confirm");
        let stop = answer(&host, &json!({ "command": "record stop", "args": {} }));
        assert_eq!(stop.result.as_ref().unwrap_err().code, "confirm.required");
        let idle = answer(&host, &json!({ "command": "record stop", "args": { "confirm": true, "discard": true } }));
        assert_eq!(idle.result.as_ref().unwrap_err().code, "recorder.notRecording", "--discard throws nothing away when nothing records");
        let status = answer(&host, &json!({ "command": "record status", "args": {} })).result.unwrap();
        assert_eq!((status["recorder"].as_str(), status["recording"].is_null()), (Some("running"), true));
        assert!(status["settings"]["saveFolder"].is_string(), "{status}");
    }
}

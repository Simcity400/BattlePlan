use std::time::{Duration, Instant};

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

pub fn status(host: &Host) -> Value {
    let snapshot = host.recorder().snapshot();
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
            "captureMode": snapshot.capture_mode,
        })
    });
    let mut out = json!({
        "recorder": "running",
        "phase": phase(snapshot.phase),
        "recording": recording,
        "settings": {
            "recordEveryCampaign": settings.record_every_campaign,
            "autoSave": settings.auto_save,
            "captureMode": format!("{:?}", settings.capture_mode).to_lowercase(),
            "saveFolder": crate::worker::save_folder(&settings),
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

fn wait(host: &Host, within: Duration, done: impl Fn(&Snapshot) -> bool) -> Option<Snapshot> {
    let deadline = Instant::now() + within;
    loop {
        let snapshot = host.recorder().snapshot();
        if done(&snapshot) {
            return Some(snapshot);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn confirmed(request: &Value) -> Result<(), Failure> {
    if request["args"]["confirm"].as_bool() == Some(true) {
        return Ok(());
    }
    Err(Failure::refused("confirm.required", "Recording needs --confirm. Ask the user, then add --confirm.").details(json!({ "effect": "records" })))
}

pub fn answer(host: &Host, request: &Value) -> Reply {
    let seconds = |default: f64| Duration::from_secs_f64(request["args"]["timeout"].as_f64().unwrap_or(default).clamp(1.0, 3600.0));
    match request["command"].as_str().unwrap_or_default() {
        "record status" => Reply::ok(status(host)),
        "record start" => {
            if let Err(failure) = confirmed(request) {
                return Reply::failed(failure);
            }
            if host.recorder().snapshot().phase != Phase::Recording {
                host.recorder().record();
            }
            match wait(host, seconds(120.0), |snapshot| snapshot.phase == Phase::Recording || snapshot.problem.is_some()) {
                Some(snapshot) if snapshot.phase == Phase::Recording => {
                    let mut reply = Reply::ok(status(host));
                    if let Some(warning) = snapshot.build_warning {
                        reply = reply.warn(app_agent::Warning::new("game.unrecognisedBuild", warning));
                    }
                    reply
                }
                Some(snapshot) => {
                    let problem = snapshot.problem.as_ref().map(|problem| format!("{}{}", problem.title, problem.reason.as_ref().map(|why| format!(": {why}")).unwrap_or_default())).unwrap_or_default();
                    Reply::failed(Failure::failed("recorder.refused", format!("BattlePlan Recorder didn't start recording: {problem}")).details(status(host)))
                }
                None => Reply::failed(Failure::timeout("Recording didn't begin in time; the game may not have a campaign loaded.").details(status(host))),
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
            if let Err(why) = host.recorder().stop(host, discard, key) {
                return Reply::failed(Failure::failed("recorder.refused", why));
            }
            match wait(host, seconds(60.0), |snapshot| snapshot.phase != Phase::Recording) {
                Some(snapshot) => Reply::ok(json!({ "recorder": "running", "discarded": snapshot.phase == Phase::Discarded, "phase": phase(snapshot.phase), "recording": status(host)["recording"] })),
                None => Reply::failed(Failure::timeout("The recording didn't stop in time.").details(status(host))),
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

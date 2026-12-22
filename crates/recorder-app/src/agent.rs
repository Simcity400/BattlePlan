use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use app_agent::{Failure, Reply};
use recorder::controller;
use replay_settings::recorder_settings::RecorderSettings;
use serde_json::{Value, json};

use crate::fault::{Fault, Notice};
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
        "showAfterSave": settings.as_ref().ok().map(|settings| settings.show_after_save),
        "startWithBattlePlan": settings.as_ref().ok().map(|settings| settings.start_with_replay),
        "startWithWindows": crate::startup::starts_with_windows().ok(),
        "gameUserFolder": folders.user,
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
        "campaign": snapshot.campaign,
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

fn faulted(what: &str, fault: &Fault) -> Failure {
    let why = [fault.reason(), fault.details.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
    Failure::failed("recorder.refused", format!("BattlePlan Recorder didn't {what}. {why}"))
}

fn finish_waiting(host: &Host, wanted: &str, discard: bool, within: Duration) -> Result<Value, Failure> {
    let rows = waiting(host);
    let named: Vec<&Value> = rows.iter().filter(|row| row["campaign"] == wanted || row["session"] == wanted).collect();
    let row = match named.as_slice() {
        [row] => (*row).clone(),
        [] => return Err(Failure::usage("recorder.notWaiting", format!("Nothing set aside is {wanted:?}.")).details(json!({ "waiting": rows }))),
        many => return Err(Failure::usage("recorder.notWaiting", format!("{} recordings set aside are {wanted:?}; give one's session folder.", many.len())).details(json!({ "waiting": many }))),
    };
    let (session, campaign) = (row["session"].as_str().unwrap_or_default(), row["campaign"].as_str().unwrap_or_default());
    let what = if discard { "discard the recording" } else { "save the recording" };
    let before = host.recorder().snapshot().problem;
    if row["state"] != "saving" {
        crate::commands::act_on_waiting(host, session, campaign, discard).map_err(|fault| faulted(what, &fault))?;
    } else if discard {
        return Err(Failure::failed("recorder.refused", "It is already being saved, so it can't be discarded."));
    }
    let deadline = Instant::now() + within;
    loop {
        let held = waiting(host).iter().any(|held| held["session"] == row["session"] && held["campaign"] == row["campaign"]);
        let snapshot = host.recorder().snapshot();
        if snapshot.problem != before && let Some(problem) = snapshot.problem.filter(Notice::failure) {
            return Err(Failure::failed("recorder.refused", format!("BattlePlan Recorder didn't {what}. {}{}", problem.title, problem.reason.map(|why| format!(": {why}")).unwrap_or_default())));
        }
        if !held {
            break;
        }
        if Instant::now() >= deadline {
            return Err(Failure::timeout(format!("BattlePlan Recorder is still working on it after {} seconds.", within.as_secs())).hint("`record status` says when it has gone."));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(json!({ "recorder": "running", "discarded": discard, "waiting": waiting(host) }))
}

const SETTINGS: [&str; 7] = ["recordEveryCampaign", "autoSave", "showAfterSave", "startWithBattlePlan", "startWithWindows", "saveFolder", "gameUserFolder"];

fn switch(name: &str, value: &str) -> Result<bool, Failure> {
    match value {
        "on" | "true" => Ok(true),
        "off" | "false" => Ok(false),
        other => Err(Failure::usage("setting.value", format!("{name} is on or off, not {other:?}."))),
    }
}

fn change_settings(host: &Host, args: &Value) -> Result<Reply, Failure> {
    use crate::commands::{self, CampaignPatch, SettingsPatch};
    use replay_settings::recorder_settings::NextLoad;
    let pairs = |key: &str| args[key].as_object().into_iter().flatten().map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_owned())).collect::<Vec<_>>();
    let (mut patch, mut folders) = (SettingsPatch::default(), Vec::new());
    let SettingsPatch { record_every_campaign, auto_save, show_after_save, start_with_windows, start_with_replay, campaigns } = &mut patch;
    let refused = |fault: Fault| faulted("change its settings", &fault);
    for (name, value) in pairs("set") {
        let field = match name.as_str() {
            "recordEveryCampaign" => &mut *record_every_campaign,
            "autoSave" => &mut *auto_save,
            "showAfterSave" => &mut *show_after_save,
            "startWithBattlePlan" => &mut *start_with_replay,
            "startWithWindows" => &mut *start_with_windows,
            "saveFolder" | "gameUserFolder" if !Path::new(&value).is_absolute() => return Err(Failure::usage("setting.value", format!("{name} is a full folder path, not {value:?}."))),
            "gameUserFolder" if !Path::new(&value).is_dir() => return Err(Failure::usage("setting.value", format!("{value:?} isn't a folder that exists."))),
            "saveFolder" | "gameUserFolder" => {
                folders.push((name == "gameUserFolder", PathBuf::from(value)));
                continue;
            }
            other => return Err(Failure::usage("setting.unknown", format!("BattlePlan Recorder has no setting {other:?}.")).details(json!({ "settings": SETTINGS }))),
        };
        *field = Some(switch(&name, &value)?);
    }
    for (campaign, value) in pairs("campaign") {
        commands::campaign_id(&campaign).map_err(|_| Failure::usage("setting.value", format!("{campaign:?} isn't a campaign id; `record status` and `record settings` list them.")))?;
        let mut choice = CampaignPatch { campaign, record: None, next: None };
        for word in value.split(',') {
            match word.trim() {
                "on" => choice.record = Some(true),
                "off" => choice.record = Some(false),
                "continue" => choice.next = Some(NextLoad::Continue),
                "new-file" => choice.next = Some(NextLoad::NewFile),
                other => return Err(Failure::usage("setting.value", format!("A campaign takes on or off, and continue or new-file, not {other:?}."))),
            }
        }
        campaigns.push(choice);
    }
    let before = shared_folders().0;
    let mut warnings = Vec::new();
    let mut change = || -> Result<(), Fault> {
        for (user, folder) in &folders {
            let choose = if *user { commands::choose_user_folder } else { commands::choose_recordings_folder };
            warnings.extend(choose(host, &|_, _| Some(folder.clone()))?.and_then(|view| view.warning));
        }
        if patch != SettingsPatch::default() {
            warnings.extend(commands::update_recorder_settings(host, patch.clone())?.warning);
        }
        Ok(())
    };
    if let Err(fault) = change() {
        if !folders.is_empty() && let Ok(store) = replay_settings::shared_folders::Store::process() {
            let _ = store.change(|shared| {
                *shared = before;
                Ok(())
            });
            host.recorder().settings_changed();
        }
        return Err(refused(fault));
    }
    crate::worker::settings_used(host);
    let chosen = RecorderSettings::load().map(|settings| settings.campaigns).unwrap_or_default();
    let campaigns: Vec<Value> = chosen.iter().map(|(campaign, choice)| json!({ "campaign": campaign, "record": choice.record, "nextLoad": choice.next })).collect();
    let reply = Reply::ok(json!({ "recorder": "running", "campaign": host.recorder().snapshot().campaign, "settings": settings(), "campaigns": campaigns }));
    Ok(warnings.into_iter().fold(reply, |reply, warning| reply.warn(app_agent::Warning::new("setting.unconfirmed", warning))))
}

pub fn answer(host: &Host, request: &Value) -> Reply {
    let current_status = || status(host, &host.recorder().snapshot());
    let seconds = |default: f64| Duration::from_secs_f64(request["args"]["timeout"].as_f64().unwrap_or(default).clamp(1.0, 3600.0));
    match request["command"].as_str().unwrap_or_default() {
        "record status" => Reply::ok(current_status()),
        "record start" => {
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
        "record finish" => finish_waiting(host, request["args"]["waiting"].as_str().unwrap_or_default(), request["args"]["discard"].as_bool() == Some(true), seconds(60.0)).map_or_else(Reply::failed, Reply::ok),
        "record settings" => change_settings(host, &request["args"]).unwrap_or_else(Reply::failed),
        "record stop" => {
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
        other => Reply::failed(Failure::usage("command.unknown", format!("BattlePlan Recorder answers record status, start, stop and settings, not {other}."))),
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

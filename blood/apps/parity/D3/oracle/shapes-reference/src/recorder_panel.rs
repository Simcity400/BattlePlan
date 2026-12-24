use crate::record::Record;
use crate::surfaces::{Host, Play, moved, play};
use egui::{pos2, vec2};
use recorder_app::commands::SettingsView;
use recorder_app::fault::{Cause, Fault, Fix, Notice};
use recorder_app::flags::FlagImage;
use recorder_app::kit::Kit;
use recorder_app::model::{Model, View};
use recorder_app::panel::Prompt;
use recorder_app::recordings::{Recordings, Saved, Status, Unreadable, Unsaved};
use recorder_app::snapshot::{Phase, Snapshot};
use recorder_app::view::{Pictures, panel};
use replay_settings::recorder_settings::RecorderSettings;

fn flag() -> FlagImage {
    FlagImage { width: 82, height: 52, pixels: (0..82u32 * 52).flat_map(|at| [(at % 251) as u8, (at / 82) as u8, 90, 255]).collect::<Vec<u8>>().into() }
}

fn snapshot(phase: Phase) -> Snapshot {
    Snapshot { phase, game_running: true, campaign: Some("a65471ca-a1de-4239-976c-b1ea62fd4460".into()), recording: Some("C:/games/recordings/SPR 1936.battleplan".into()), name: Some("SPR 1936".into()), hour: Some(43_817_880), first_hour: Some(43_800_000), saved_bytes: Some(1_044_380_912), spool_bytes: Some(83_112_004), size_bytes: Some(1_044_380_912), started_at: Some(1_766_500_000), automatic: true, session: Some("s".into()), session_key: Some(4), flag: Some(flag()), ..Snapshot::default() }
}

fn models() -> Vec<(String, Model)> {
    let mut all = Vec::new();
    for phase in [Phase::NoGame, Phase::NotRecording, Phase::WaitingForCampaign, Phase::Connecting, Phase::Recording, Phase::Saving, Phase::Saved, Phase::Discarded, Phase::Unsaved] {
        for compact in [false, true] {
            all.push((format!("{phase:?} {compact}"), Model::new("panel-1".into(), snapshot(phase), compact, None)));
        }
    }
    let mut bare = snapshot(Phase::Recording);
    (bare.flag, bare.name, bare.continued) = (None, Some("A campaign with a name that goes on and on until nothing of it fits any more".into()), true);
    all.push(("bare".into(), Model::new("panel-1".into(), bare, false, None)));
    let mut asked = snapshot(Phase::Recording);
    asked.prompt = Some(Prompt { id: 3, quitting: true, discarding: false, session_key: 4 });
    all.push(("asked".into(), Model::new("panel-1".into(), asked, false, None)));
    let mut wrong = snapshot(Phase::Recording);
    wrong.problem = Some(Notice::of("Recording Stopped Early", &Fault::new(Cause::InUse, "sharing violation (32)\nat spool.rs:41")).fix(Fix::ShowFiles));
    wrong.waiting = 2;
    wrong.waiting_name = Some("GER 1939".into());
    wrong.build_warning = Some("This version of the game isn’t known yet.".into());
    wrong.behind = Some(17);
    wrong.folders_unread = Some("denied".into());
    all.push(("wrong".into(), Model::new("panel-1".into(), wrong.clone(), false, Some(Err("The feed can’t be reached.".into())))));
    wrong.problem = Some(Notice::warning("Hours Not Recorded"));
    all.push(("warned".into(), Model::new("panel-1".into(), wrong, false, None)));
    for warning in [false, true] {
        let mut settings = Model::new("panel-1".into(), snapshot(Phase::Recording), false, None);
        settings.view = View::Settings;
        settings.settings = Some(SettingsView { settings: serde_json::from_str::<RecorderSettings>("{}").expect("settings"), recordings_folder: "C:/games/recordings/a folder with a long name/and another one".into(), folders_unread: warning.then(|| "denied".into()), start_with_windows: true, warning: warning.then(|| "The old settings were kept.".into()) });
        all.push((format!("settings {warning}"), settings));
    }
    let mut listed = Model::new("panel-1".into(), snapshot(Phase::Recording), false, None);
    listed.view = View::Recordings;
    all.push(("recordings read".into(), listed));
    for count in [0, 2, 40] {
        let mut listed = Model::new("panel-1".into(), snapshot(Phase::Recording), false, None);
        listed.view = View::Recordings;
        let unsaved = |status| Unsaved { session: "s".into(), campaign: "c".into(), recording: None, name: Some("ITA 1937".into()), first_hour: Some(43_800_000), last_hour: Some(43_817_880), spool_bytes: Some(83_112_004), status, flag: None };
        listed.recordings = Some(Recordings {
            unsaved: if count == 0 { vec![] } else { [Status::Recording, Status::Waiting, Status::Recovered, Status::Saving].map(unsaved).to_vec() },
            saved: (0..count).map(|at| Saved { path: format!("C:/games/recordings/Campaign {at} {}.battleplan", "long ".repeat(at % 9)), first_hour: Some(43_800_000), last_hour: Some(43_817_880 + at as i32 * 24), bytes: 1_044_380_912 / (at as u64 + 1), flag: (at % 2 == 0).then(flag) }).collect(),
            unreadable: (count == 2).then(|| Unreadable { whole: false, detail: "3 files".into() }),
        });
        all.push((format!("recordings {count}"), listed));
    }
    all
}

pub fn all(to: &mut Record) {
    let definitions = recorder_app::kit::fonts();
    let (dark, light) = (scene_style::Theme::dark(), scene_style::Theme::light());
    let (night, day) = (egui::Theme::Dark, egui::Theme::Light);
    for (said, theme, system, usual) in [("dark", dark, night, true), ("light", light, day, true), ("dark by day", dark, day, false), ("light by night", light, night, false)] {
        for factor in [1.0, 1.2] {
            let kit = Kit::new(theme, false, factor);
            for (name, model) in models() {
                for hover in [false, true] {
                    if (hover || !usual) && factor != 1.0 || hover && !usual {
                        continue;
                    }
                    let mut pictures = Pictures::default();
                    let at = pos2(330.0, 70.0);
                    let frames = if hover { vec![vec![], vec![moved(at)], vec![moved(at)], vec![]] } else { vec![vec![]; 3] };
                    let size = vec2(recorder_app::panel::width(factor) as f32, 640.0);
                    play(to, &format!("recorder {said} {factor} {name} {hover}"), Play { fonts: "recorder", definitions: &definitions, host: Host::Recorder { style: kit.style(), system }, size, frames }, |ui| {
                        panel(ui, &kit, &model, 1_766_530_011, &mut pictures);
                    });
                }
            }
        }
    }
}

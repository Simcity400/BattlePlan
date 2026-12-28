//! `battleplan-recorder dev panel CASES.json --out FOLDER`, as tray.picture has it: the panel drawn into files by `view::panel` itself, without a window.
use crate::commands::SettingsView;
use crate::fault::{Cause, Fault, Fix, Notice, Problem, Tone};
use crate::flags::FlagImage;
use crate::kit::{self, Kit};
use crate::model::{Act, Model, Plain, Reply, Retry, Save, UpdateWork, View};
use crate::recordings::{Recordings, Saved, Status, Unreadable, Unsaved};
use crate::snapshot::{OmissionReason, OmittedLoads, Phase, Snapshot};
use crate::view::{self, Out, Pictures};
use app_state::settings::{Motion, Scheme, Settings};
use app_update::{Action, Build, UpdateState};
use egui::{Pos2, Rect, Vec2, pos2};
use egui_wgpu::{RendererOptions, ScreenDescriptor, wgpu};
use replay_settings::recorder_settings::RecorderSettings;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::path::Path;

fn text(value: &Value, key: &str) -> Option<String> {
    value[key].as_str().map(str::to_owned)
}

fn hour(value: &Value, key: &str) -> Option<i32> {
    value[key].as_i64().map(|hour| hour as i32)
}

fn yes(value: &Value, key: &str) -> bool {
    value[key].as_bool() == Some(true)
}

fn list(value: &Value) -> impl Iterator<Item = &Value> {
    value.as_array().into_iter().flatten()
}

type Flags = HashMap<u64, FlagImage>;

fn fix(name: &str) -> Fix {
    match name {
        "again" => Fix::Again,
        "chooseFolder" => Fix::ChooseFolder,
        "showFolder" => Fix::ShowFolder,
        "browseUser" => Fix::BrowseUser,
        "refresh" => Fix::Refresh,
        "showFiles" => Fix::ShowFiles,
        "dismiss" => Fix::Dismiss,
        "openSettings" => Fix::OpenSettings,
        "checkForUpdates" => Fix::CheckForUpdates,
        "download" => Fix::Download,
        "restart" => Fix::Restart,
        "switch" => Fix::Switch,
        other => panic!("no fix {other}"),
    }
}

fn notice(value: &Value) -> Notice {
    Notice {
        tone: match value["tone"].as_str().expect("a tone") {
            "quiet" => Tone::Quiet,
            "busy" => Tone::Busy,
            "warning" => Tone::Warning,
            _ => Tone::Error,
        },
        title: text(value, "title").unwrap_or_default(),
        problem: value["problem"].as_str().map(|name| match name {
            "stoppedEarly" => Problem::StoppedEarly,
            "hoursNotRecorded" => Problem::HoursNotRecorded,
            "notConnected" => Problem::NotConnected,
            _ => Problem::NewFile,
        }),
        quantity: text(value, "quantity"),
        fix: value["fix"].as_str().map(fix),
        reason: text(value, "reason"),
        details: text(value, "details"),
    }
}

fn snapshot(value: &Value, flags: &Flags) -> Snapshot {
    Snapshot {
        phase: match value["phase"].as_str().unwrap_or("noGame") {
            "noGame" => Phase::NoGame,
            "notRecording" => Phase::NotRecording,
            "waitingForCampaign" => Phase::WaitingForCampaign,
            "connecting" => Phase::Connecting,
            "recording" => Phase::Recording,
            "saving" => Phase::Saving,
            "saved" => Phase::Saved,
            "discarded" => Phase::Discarded,
            "unsaved" => Phase::Unsaved,
            other => panic!("no phase {other}"),
        },
        game_running: yes(value, "isGameRunning"),
        campaign: text(value, "campaign"),
        recording: text(value, "recording"),
        name: text(value, "name"),
        continued: yes(value, "isContinued"),
        hour: hour(value, "hour"),
        first_hour: hour(value, "firstHour"),
        saved_bytes: value["savedBytes"].as_u64(),
        spool_bytes: value["spoolBytes"].as_u64(),
        size_bytes: value["sizeBytes"].as_u64(),
        started_at: value["startedAt"].as_u64(),
        stopping: yes(value, "isStopping"),
        problem: value.get("problem").map(notice),
        trying: yes(value, "isTrying"),
        automatic: yes(value, "isAutomatic"),
        session: text(value, "session"),
        flag: value["flag"].as_u64().map(|number| flags[&number].clone()),
        omitted: value.get("omitted").map(|own| OmittedLoads {
            loads: own["loads"].as_u64().unwrap_or(0) as usize,
            hours: own["hours"].as_u64().unwrap_or(0),
            reason: own["reason"].as_str().map(|name| match name {
                "off" => OmissionReason::Off,
                "elsewhere" => OmissionReason::Elsewhere,
                "settings" => OmissionReason::Settings,
                _ => OmissionReason::NotAdmitted,
            }),
        }),
        build_warning: text(value, "buildWarning"),
        behind: value["behind"].as_u64(),
        session_key: value["sessionKey"].as_u64(),
        prompt: value.get("prompt").map(|own| crate::panel::Prompt { id: own["id"].as_u64().unwrap_or(0), quitting: yes(own, "isQuitting"), discarding: yes(own, "isDiscarding"), session_key: own["sessionKey"].as_u64().unwrap_or(0) }),
        waiting: value["waiting"].as_u64().unwrap_or(0) as usize,
        waiting_name: text(value, "waitingName"),
        folders_unread: text(value, "foldersUnread"),
        revision: value["revision"].as_u64().unwrap_or(0),
    }
}

fn settings(value: &Value) -> SettingsView {
    let mut own = value.clone();
    let object = own.as_object_mut().expect("settings");
    for name in ["recordingsFolder", "foldersUnread", "startsWithWindows", "warning"] {
        object.remove(name);
    }
    SettingsView {
        settings: serde_json::from_value::<RecorderSettings>(own).expect("the recorder's settings"),
        recordings_folder: text(value, "recordingsFolder").unwrap_or_default(),
        folders_unread: text(value, "foldersUnread"),
        start_with_windows: yes(value, "startsWithWindows"),
        warning: text(value, "warning"),
    }
}

fn recordings(value: &Value, flags: &Flags) -> Recordings {
    let flag = |own: &Value| own["flag"].as_u64().map(|number| flags[&number].clone());
    Recordings {
        unsaved: list(&value["unsaved"])
            .map(|own| Unsaved {
                session: text(own, "session").unwrap_or_default(),
                campaign: text(own, "campaign").unwrap_or_default(),
                recording: text(own, "recording"),
                name: text(own, "name"),
                first_hour: hour(own, "firstHour"),
                last_hour: hour(own, "lastHour"),
                spool_bytes: own["spoolBytes"].as_u64(),
                status: match own["status"].as_str().expect("a status") {
                    "recording" => Status::Recording,
                    "waiting" => Status::Waiting,
                    "recovered" => Status::Recovered,
                    _ => Status::Saving,
                },
                flag: flag(own),
            })
            .collect(),
        saved: list(&value["saved"]).map(|own| Saved { path: text(own, "path").unwrap_or_default(), first_hour: hour(own, "firstHour"), last_hour: hour(own, "lastHour"), bytes: own["bytes"].as_u64().unwrap_or(0), flag: flag(own) }).collect(),
        unreadable: value.get("unreadable").filter(|own| !own.is_null()).map(|own| Unreadable { whole: yes(own, "isWhole"), detail: text(own, "detail").unwrap_or_default() }),
    }
}

fn updates(value: &Value) -> UpdateState {
    let known = |name: &str| text(value, name);
    UpdateState {
        enabled: yes(value, "enabled"),
        status: match value["status"].as_str().expect("a status") {
            "disabled" => app_update::Status::Disabled,
            "idle" => app_update::Status::Idle,
            "checking" => app_update::Status::Checking,
            "no-stable-release" => app_update::Status::NoStableRelease,
            "up-to-date" => app_update::Status::UpToDate,
            "available" => app_update::Status::Available,
            "downloading" => app_update::Status::Downloading,
            "downloaded" => app_update::Status::Downloaded,
            _ => app_update::Status::Error,
        },
        channel: if value["channel"] == "nightly" { app_update::Channel::Nightly } else { app_update::Channel::Stable },
        build: match value["build"].as_str() {
            Some("nightly") => Build::Nightly,
            Some("stable") => Build::Stable,
            _ => Build::Development,
        },
        current_version: Box::leak(known("currentVersion").unwrap_or_default().into_boxed_str()),
        available_version: known("availableVersion"),
        downloaded_version: known("downloadedVersion"),
        releases: Vec::new(),
        unlisted: yes(value, "unlisted"),
        download_percent: value["downloadPercent"].as_f64(),
        checked_at: value["checkedAt"].as_u64(),
        message: known("message"),
        error_context: value["errorContext"].as_str().map(|name| match name {
            "check" => Action::Check,
            "download" => Action::Download,
            _ => Action::Install,
        }),
        install_blocked: known("installBlocked"),
        manual: known("manual"),
        channel_warning: known("channelWarning"),
        downgrade: yes(value, "downgrade"),
        revision: value["revision"].as_u64().unwrap_or(0),
    }
}

fn view_of(value: &Value) -> View {
    match value.as_str() {
        Some("settings") => View::Settings,
        Some("recordings") => View::Recordings,
        _ => View::Main,
    }
}

fn plain(value: &Value) -> Plain {
    match value.as_str() {
        Some("sessionFiles") => return Plain::ShowFiles,
        Some("recordingsFolder") => return Plain::Folder,
        Some(_) => return Plain::Open(None),
        None => {}
    }
    match text(value, "inFolder") {
        Some(path) => Plain::Reveal(path),
        None => Plain::Open(text(value, "recording")),
    }
}

fn act(value: &Value) -> Act {
    if let Some(name) = value.as_str() {
        return match name {
            "toggleAsk" => Act::ToggleAsk,
            "askDiscard" => Act::AskDiscard,
            "cancelDiscard" => Act::CancelDiscard,
            "record" => Act::Record,
            "stopTrying" => Act::StopTrying,
            "relist" => Act::Relist,
            "dismiss" => Act::Dismiss,
            "readSettings" => Act::ReadSettings,
            "updatePress" => Act::UpdatePress,
            "updateRestart" => Act::UpdateRestart,
            "updateDismiss" => Act::UpdateDismiss,
            "updateRetry" => Act::UpdateRetry,
            "escape" => Act::Escape,
            other => panic!("no act {other}"),
        };
    }
    let (name, own) = value.as_object().and_then(|object| object.iter().next()).expect("an act");
    match name.as_str() {
        "view" => Act::View(view_of(own)),
        "stop" => Act::Stop(own.as_bool() == Some(true)),
        "open" => match plain(own) {
            Plain::Open(path) => Act::Open(path),
            Plain::ShowFiles => Act::ShowFiles,
            Plain::Folder => Act::Folder,
            Plain::Reveal(path) => Act::Reveal(path),
        },
        "waiting" => Act::Waiting { session: text(own, "session").unwrap_or_default(), campaign: text(own, "campaign").unwrap_or_default(), discard: yes(own, "discard") },
        "askDiscardWaiting" => Act::AskDiscardWaiting(own.as_str().map(str::to_owned)),
        "rowMenu" => Act::RowMenu(own.as_str().map(str::to_owned)),
        other => panic!("no act {other}"),
    }
}

fn fault(value: &Value) -> Fault {
    let own = &value["fault"];
    let cause = match own["cause"].as_str().unwrap_or("unknown") {
        "missing" => Cause::Missing,
        "denied" => Cause::Denied,
        "inUse" => Cause::InUse,
        "notRecording" => Cause::NotRecording,
        "gone" => Cause::Gone,
        "said" => Cause::Said(text(own, "words").unwrap_or_default()),
        _ => Cause::Unknown,
    };
    Fault { cause, details: text(own, "details") }
}

fn reply(value: &Value, flags: &Flags) -> Reply {
    let (name, own) = value.as_object().and_then(|object| object.iter().next()).expect("a reply");
    let failed = own.get("fault").is_some();
    let done = || if failed { Err(fault(own)) } else { Ok(()) };
    match name.as_str() {
        "prompt" => Reply::Prompt {
            result: done(),
            retry: match own["cancel"].as_u64() {
                Some(prompt) => Retry::Cancel { prompt },
                None => Retry::Stop { discard: yes(own, "discard"), session_key: own["sessionKey"].as_u64().unwrap_or(1) },
            },
        },
        "recorded" => Reply::Recorded(done()),
        "settings" => Reply::Settings { asked: own["asked"].as_u64().unwrap_or(0), result: if failed { Err(fault(own)) } else { Ok(settings(own)) } },
        "saved" => Reply::Saved { result: if failed { Err(fault(own)) } else { Ok(own.get("settings").map(settings)) }, save: Save::Patch(crate::commands::SettingsPatch::default()) },
        "listed" => Reply::Listed(if failed { Err(fault(own)) } else { Ok(recordings(own, flags)) }),
        "opened" => Reply::Plain { result: done(), plain: plain(&own["what"]) },
        "waiting" => Reply::Waiting { result: if failed { Err(fault(own)) } else { Ok(text(own, "why")) }, session: text(own, "session").unwrap_or_default(), campaign: text(own, "campaign").unwrap_or_default(), discard: yes(own, "discard") },
        "updated" => Reply::Update {
            work: match own["action"].as_str() {
                Some("download") => UpdateWork::Download { from: view_of(&own["from"]) },
                Some("install") => UpdateWork::Install,
                _ => UpdateWork::Check,
            },
            result: if failed { Err(fault(own)) } else { Ok(own.get("state").map(updates)) },
        },
        other => panic!("no reply {other}"),
    }
}

fn events(case: &Value) -> Vec<Vec<egui::Event>> {
    let mut turns = Vec::new();
    if let (Some(x), Some(y)) = (case["pointer"][0].as_f64(), case["pointer"][1].as_f64()) {
        turns.push(vec![egui::Event::PointerMoved(pos2(x as f32, y as f32))]);
    }
    for name in list(&case["keys"]).filter_map(Value::as_str) {
        let shift = name.starts_with("Shift+");
        let key = match name.trim_start_matches("Shift+") {
            "Tab" => egui::Key::Tab,
            "Enter" => egui::Key::Enter,
            "Space" => egui::Key::Space,
            "Escape" => egui::Key::Escape,
            "Up" => egui::Key::ArrowUp,
            "Down" => egui::Key::ArrowDown,
            "Left" => egui::Key::ArrowLeft,
            "Right" => egui::Key::ArrowRight,
            other => panic!("no key {other}"),
        };
        let modifiers = egui::Modifiers { shift, ..Default::default() };
        turns.push([true, false].map(|pressed| egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }).to_vec());
    }
    turns
}

struct Card {
    device: wgpu::Device,
    queue: wgpu::Queue,
}

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

impl Card {
    fn open() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle() }.with_env());
        let ask = |force_fallback_adapter| pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::LowPower, force_fallback_adapter, ..Default::default() }));
        let adapter = ask(true).or_else(|_| ask(false)).expect("a card");
        eprintln!("{:?}", adapter.get_info().name);
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()), ..Default::default() })).expect("a device");
        Self { device, queue }
    }

    fn draw(&self, ctx: &egui::Context, outputs: Vec<egui::FullOutput>, size: [u32; 2], background: egui::Color32) -> Vec<u8> {
        let mut renderer = egui_wgpu::Renderer::new(&self.device, FORMAT, RendererOptions::default());
        let mut last = None;
        for mut output in outputs {
            for (id, deltas) in output.textures_delta.set.drain() {
                for delta in deltas {
                    renderer.update_texture(&self.device, &self.queue, id, &delta);
                }
            }
            last = Some(output);
        }
        let output = last.expect("a frame");
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = ScreenDescriptor { size_in_pixels: size, pixels_per_point: output.pixels_per_point };
        let extent = wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 };
        let picture = self.device.create_texture(&wgpu::TextureDescriptor { label: None, size: extent, mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format: FORMAT, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC, view_formats: &[] });
        let row = (size[0] * 4).next_multiple_of(256);
        let staging = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(row * size[1]), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let extra = renderer.update_buffers(&self.device, &self.queue, &mut encoder, &primitives, &screen);
        let [r, g, b, a] = background.to_normalized_gamma_f32().map(f64::from);
        {
            let view = picture.create_view(&wgpu::TextureViewDescriptor::default());
            let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store };
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor { color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops })], ..Default::default() }).forget_lifetime();
            renderer.render(&mut pass, &primitives, &screen);
        }
        encoder.copy_texture_to_buffer(picture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &staging, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: None } }, extent);
        self.queue.submit(extra.into_iter().chain([encoder.finish()]));
        staging.slice(..).map_async(wgpu::MapMode::Read, |result| result.expect("the picture"));
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("the card");
        let held = staging.slice(..).get_mapped_range().expect("the picture");
        held.chunks(row as usize).flat_map(|line| line[..size[0] as usize * 4].to_vec()).collect()
    }
}

fn node(id: egui::accesskit::NodeId, own: &egui::accesskit::Node, focus: egui::accesskit::NodeId) -> Value {
    let mut said = json!({ "role": format!("{:?}", own.role()), "name": own.label().unwrap_or_default() });
    if let Some(value) = own.value() {
        said["value"] = json!(value);
    }
    if let Some(description) = own.description() {
        said["description"] = json!(description);
    }
    if let Some(toggled) = own.toggled() {
        said["toggled"] = json!(toggled == egui::accesskit::Toggled::True);
    }
    if let Some(selected) = own.is_selected() {
        said["selected"] = json!(selected);
    }
    if own.is_disabled() {
        said["disabled"] = json!(true);
    }
    if id == focus {
        said["focused"] = json!(true);
    }
    if let Some(at) = own.bounds() {
        said["box"] = json!([at.x0, at.y0, at.x1, at.y1]);
    }
    said
}

fn draw(case: &Value, card: &Card, folder: &Path) {
    let name = case["name"].as_str().expect("a name");
    let flags: Flags = list(&case["flags"])
        .map(|own| {
            let pixels = own["pixels"].as_str().expect("pixels");
            (own["number"].as_u64().expect("a number"), FlagImage { width: own["width"].as_u64().unwrap_or(0) as u32, height: own["height"].as_u64().unwrap_or(0) as u32, pixels: unbase64(pixels) })
        })
        .collect();
    let asked = case.get("updates").map(|own| Ok(updates(own))).or_else(|| text(case, "updatesUnread").map(Err));
    let shot = case.get("snapshot").map_or_else(Snapshot::default, |own| snapshot(own, &flags));
    let revision = shot.revision;
    let mut model = Model::new("panel-1".into(), shot, yes(case, "isCompact"), asked);
    model.settings = case.get("settings").map(settings);
    model.recordings = case.get("recordings").map(|own| recordings(own, &flags));
    for one in list(&case["acts"]) {
        model.act(act(one), revision);
    }
    for one in list(&case["replies"]) {
        model.reply(reply(one, &flags));
    }
    let mut chosen = Settings::default();
    chosen.appearance.scheme = if case["scheme"] == "light" { Scheme::Light } else { Scheme::Dark };
    if yes(case, "isReduced") {
        chosen.appearance.motion = Motion::Reduced;
    }
    chosen.typography.size = (f64::from(chosen.typography.size) * case["typeSize"].as_f64().unwrap_or(1.0)).round() as _;
    let kit = Kit::new(&kit::theme(&chosen, kit::mode(&chosen, true)), kit::reduced(&chosen), kit::type_factor(&chosen));
    let scale = case["scale"].as_f64().unwrap_or(1.0) as f32;
    let (seconds, clock) = (case["seconds"].as_f64().unwrap_or(0.0), case["clock"].as_u64().unwrap_or(0));
    let ctx = egui::Context::default();
    ctx.set_fonts(kit::fonts());
    ctx.set_global_style(kit.style());
    ctx.enable_accesskit();
    let mut pictures = Pictures::default();
    let width = crate::panel::width(kit.type_factor);
    let mut height = 120.0f32;
    let mut turns = events(case);
    turns.reverse();
    let mut outputs = Vec::new();
    let mut quiet = 0;
    let pixels = |points: f64| (points * f64::from(scale)).round().max(1.0) as u32;
    for _ in 0..80 {
        let size = [pixels(width), pixels(f64::from(height))];
        let room = Vec2::new(size[0] as f32 / scale, size[1] as f32 / scale);
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, room)), time: Some(seconds), focused: true, ..Default::default() };
        raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        if quiet >= 2 {
            match turns.pop() {
                Some(events) => (raw.events, quiet) = (events, 0),
                None => break,
            }
        }
        let mut out = Out::default();
        let mut used = height;
        let output = ctx.run_ui(raw, |ui| (out, used) = view::panel(ui, &kit, &model, clock, &mut pictures));
        outputs.push(output);
        if out.focused {
            model.focus = None;
        }
        let escape = ctx.input(|input| input.key_pressed(egui::Key::Escape));
        let mut changed = escape || !out.acts.is_empty();
        for one in out.acts {
            model.act(one, revision);
        }
        if escape {
            model.act(Act::Escape, revision);
        }
        if (used - height).abs() >= 1.0 {
            height = used;
            changed = true;
        }
        quiet = if changed { 0 } else { quiet + 1 };
    }
    let size = [pixels(width), pixels(f64::from(height))];
    let tree = outputs.iter().rev().find_map(|output| output.platform_output.accesskit_update.clone()).expect("a tree");
    let nodes: Vec<Value> = tree.nodes.iter().map(|(id, own)| node(*id, own, tree.focus)).collect();
    let bytes = card.draw(&ctx, outputs, size, kit.background());
    std::fs::write(folder.join(format!("{name}.rgba")), bytes).expect("a picture");
    std::fs::write(folder.join(format!("{name}.json")), serde_json::to_string_pretty(&json!({ "width": size[0], "height": size[1], "nodes": nodes })).expect("words")).expect("a file");
}

fn unbase64(text: &str) -> Vec<u8> {
    let (mut out, mut held, mut bits) = (Vec::new(), 0u32, 0);
    for byte in text.bytes().filter(|byte| *byte != b'=') {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            _ => 63,
        };
        held = held << 6 | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    out
}

pub fn command(args: &[std::ffi::OsString]) -> Result<(), String> {
    let [cases, _, folder] = args else { return Err("CASES.json --out FOLDER".into()) };
    let folder = Path::new(folder);
    std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    let cases: Vec<Value> = serde_json::from_slice(&std::fs::read(cases).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?;
    let card = Card::open();
    for case in &cases {
        draw(case, &card, folder);
    }
    println!("{} drawn", cases.len());
    Ok(())
}

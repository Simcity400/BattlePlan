use crate::{
    commands::SettingsView,
    fault::{Fault, Notice},
    flags::FlagImage,
    kit::{self, Kit},
    model::{Act, Model, Reply, Retry, View},
    panel::{self, Prompt},
    recordings::{Recordings, Saved, Status as Row, Unreadable, Unsaved},
    snapshot::{Light, OmissionReason, OmittedLoads, Phase, Snapshot},
    tray, words,
    view::{self, Pictures},
};
use chrome_controls::status;
use recorder::controller::Trouble;
use app_update::{Channel, Status, UpdateState};
use egui::{Color32, Rect, Vec2, pos2};
use scene_style::Mode;
use std::path::Path;

const SCALE: f32 = 2.0;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const CAMPAIGN: &str = "00000000-0000-4000-8000-000000000000";
const MB: u64 = 1 << 20;
const NOW: u64 = 1_796_119_200_000;

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: egui_wgpu::Renderer,
}

impl Gpu {
    fn new() -> Self {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends: wgpu::Backends::DX12 | wgpu::Backends::VULKAN, ..wgpu::InstanceDescriptor::new_without_display_handle() }.with_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).expect("a graphics adapter");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("a graphics device");
        let renderer = egui_wgpu::Renderer::new(&device, FORMAT, egui_wgpu::RendererOptions::default());
        Self { device, queue, renderer }
    }

    fn render(&mut self, ctx: &egui::Context, mut output: egui::FullOutput, size: [u32; 2], background: Color32) -> Vec<u8> {
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                self.renderer.update_texture(&self.device, &self.queue, *id, delta);
            }
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("recorder shot"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = (size[0] * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor { label: Some("recorder shot readback"), size: u64::from(stride * size[1]), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        let primitives = ctx.tessellate(std::mem::take(&mut output.shapes), output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: size, pixels_per_point: output.pixels_per_point };
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let extra = self.renderer.update_buffers(&self.device, &self.queue, &mut encoder, &primitives, &screen);
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let [r, g, b, a] = background.to_normalized_gamma_f32();
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("recorder shot"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: f64::from(r), g: f64::from(g), b: f64::from(b), a: f64::from(a) }), store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            self.renderer.render(&mut pass.forget_lifetime(), &primitives, &screen);
        }
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } },
            wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
        );
        self.queue.submit(extra.into_iter().chain([encoder.finish()]));
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        self.device.poll(wgpu::PollType::wait_indefinitely()).expect("the readback finishes");
        let mut rgba = Vec::with_capacity((size[0] * size[1] * 4) as usize);
        {
            let data = slice.get_mapped_range().expect("the mapped readback");
            for row in 0..size[1] {
                let at = (row * stride) as usize;
                rgba.extend_from_slice(&data[at..at + (size[0] * 4) as usize]);
            }
        }
        for id in &output.textures_delta.free {
            self.renderer.free_texture(id);
        }
        output.textures_delta.clear();
        for pixel in rgba.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        rgba
    }
}

fn input(width: f32, height: f32, events: Vec<egui::Event>) -> egui::RawInput {
    let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), Vec2::new(width, height))), time: Some(0.0), events, ..egui::RawInput::default() };
    raw.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(SCALE);
    raw
}

fn write_png(path: &Path, size: [u32; 2], rgba: &[u8]) {
    let file = std::io::BufWriter::new(std::fs::File::create(path).expect("the shot file"));
    let mut encoder = png::Encoder::new(file, size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().expect("a PNG header").write_image_data(rgba).expect("the PNG data");
}

enum Scene {
    Panel(Box<Model>, Option<&'static str>),
    Tooltip(String),
}

fn press_at(output: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    let update = output.platform_output.accesskit_update.as_ref()?;
    let (_, node) = update.nodes.iter().find(|(_, node)| node.label() == Some(label))?;
    let bounds = node.bounds()?;
    Some(pos2(((bounds.x0 + bounds.x1) / 2.0) as f32, ((bounds.y0 + bounds.y1) / 2.0) as f32))
}

fn click(at: egui::Pos2) -> Vec<egui::Event> {
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
    vec![egui::Event::PointerMoved(at), press(true), press(false)]
}

fn shoot(gpu: &mut Gpu, kit: &Kit, scene: &Scene, path: &Path) {
    let ctx = egui::Context::default();
    ctx.set_fonts(kit::fonts());
    ctx.set_global_style(kit.style());
    ctx.enable_accesskit();
    let width = panel::width(kit.type_factor) as f32;
    let mut pictures = Pictures::default();
    let mut height = if matches!(scene, Scene::Panel(..)) { panel::OPENING_HEIGHT as f32 } else { 40.0 };
    let frame = |ctx: &egui::Context, height: f32, pictures: &mut Pictures, events: Vec<egui::Event>| {
        let mut used = height;
        let output = ctx.run_ui(input(width, height, events), |ui| match scene {
            Scene::Panel(model, _) => used = view::panel(ui, kit, model, NOW, pictures).1,
            Scene::Tooltip(text) => {
                let frame = egui::Frame::popup(ui.style());
                let response = egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(kit.text(text, scene_style::TypeRole::Body, kit.c.overlay_ink));
                    ui.min_rect().height()
                });
                used = (response.inner + frame.total_margin().sum().y).ceil();
            }
        });
        (output, used)
    };
    let pressed = match scene {
        Scene::Panel(_, pressed) => *pressed,
        Scene::Tooltip(_) => None,
    };
    let mut output: Option<egui::FullOutput> = None;
    for step in 0..16 {
        let events = match (step, pressed) {
            (8, Some(label)) => output.as_ref().and_then(|output| press_at(output, label)).map(click).unwrap_or_default(),
            _ => Vec::new(),
        };
        if step >= 8 && pressed.is_none() {
            break;
        }
        let (done, used) = frame(&ctx, height, &mut pictures, events);
        if let Some(mut previous) = output.replace(done) {
            for (id, deltas) in &previous.textures_delta.set {
                for delta in deltas {
                    gpu.renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
                }
            }
            for id in &previous.textures_delta.free {
                gpu.renderer.free_texture(id);
            }
            previous.textures_delta.clear();
        }
        height = used.max(24.0);
    }
    let output = output.expect("a frame was drawn");
    let size = [(width * SCALE).round() as u32, (height * SCALE).round() as u32];
    let rgba = gpu.render(&ctx, output, size, kit.background());
    write_png(path, size, &rgba);
}

fn hour(year: i32, month: usize, day: i32) -> i32 {
    use game_base::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};
    let days = year * DAYS_PER_YEAR + MONTH_LENGTHS[..month - 1].iter().sum::<i32>() + day - 1;
    HOUR_EPOCH + days * HOURS_PER_DAY
}

const SPR_BYTES: u64 = 979_406_431;

fn spain_flag() -> FlagImage {
    let (width, height) = (60_u32, 40_u32);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            let band = y * 4 / height;
            let red = [0xc6, 0x0b, 0x1e, 0xff];
            let yellow = [0xff, 0xc4, 0x00, 0xff];
            let mut pixel = if band == 0 || band == 3 { red } else { yellow };
            let (cx, cy) = (x as i32 - 20, y as i32 - 20);
            if band != 0 && band != 3 && cx * cx + cy * cy < 36 {
                pixel = [0x9c, 0x6b, 0x2f, 0xff];
            }
            pixels.extend_from_slice(&pixel);
        }
    }
    FlagImage { width, height, pixels }
}

fn recording() -> Snapshot {
    Snapshot {
        phase: Phase::Recording,
        campaign: Some(CAMPAIGN.into()),
        recording: Some(r"C:\Recordings\SPR 1936–1943 (Multiplayer).battleplan".into()),
        name: Some("SPR 1936–1943 (Multiplayer)".into()),
        continued: true,
        hour: Some(hour(1943, 6, 3)),
        first_hour: Some(hour(1936, 1, 1)),
        spool_bytes: Some(160 * MB),
        saved_bytes: Some(SPR_BYTES),
        size_bytes: Some(SPR_BYTES + 160 * MB),
        started_at: Some(NOW - (60 + 12) * 60_000),
        automatic: true,
        session: Some(r"C:\Recordings\sessions\7".into()),
        flag: Some(spain_flag()),
        session_key: Some(3),
        revision: 1,
        ..Snapshot::default()
    }
}

fn temporary() -> Snapshot {
    Snapshot { name: Some("Nationalist Spain 1943 (Recording)".into()), recording: None, continued: false, saved_bytes: None, spool_bytes: Some(148 * MB), size_bytes: Some(148 * MB), ..recording() }
}

fn settings_view() -> SettingsView {
    SettingsView { settings: replay_settings::recorder_settings::RecorderSettings::default(), recordings_folder: r"D:\BattlePlan Recordings".into(), folders_unread: None, proton: false, start_with_windows: true, warning: None }
}

fn update(status: Status, available: Option<&str>, downloaded: Option<&str>) -> UpdateState {
    UpdateState {
        enabled: true,
        status,
        channel: Channel::Nightly,
        build: app_update::Build::Nightly,
        current_version: "0.1.412",
        available_version: available.map(str::to_owned),
        downloaded_version: downloaded.map(str::to_owned),
        releases: Vec::new(),
        unlisted: false,
        download_percent: Some(42.0),
        checked_at: Some(NOW - 600_000),
        message: None,
        error_context: None,
        install_blocked: None,
        manual: None,
        channel_warning: None,
        downgrade: false,
        revision: 1,
    }
}

fn model(snapshot: Snapshot) -> Model {
    let mut model = Model::new("shot".into(), snapshot, false, Some(Ok(update(Status::UpToDate, None, None))));
    model.settings = Some(settings_view());
    model.recordings = Some(Recordings::default());
    model.held_size = words::card_size(&model.snapshot);
    model
}

fn listing() -> Recordings {
    Recordings {
        unsaved: vec![
            Unsaved { session: "s0".into(), campaign: CAMPAIGN.into(), recording: Some(r"C:\Recordings\Ostmark 1936–1939.battleplan".into()), name: Some("Ostmark 1936–1939".into()), first_hour: Some(hour(1936, 1, 1)), last_hour: Some(hour(1939, 9, 1)), spool_bytes: Some(380 * MB), status: Row::Waiting, flag: None },
        ],
        saved: vec![
            Saved { path: r"C:\Recordings\SPR 1936–1943 (Multiplayer).battleplan".into(), first_hour: Some(hour(1936, 1, 1)), last_hour: Some(hour(1943, 5, 20)), bytes: SPR_BYTES, flag: Some(spain_flag()) },
            Saved { path: r"C:\Recordings\Germany 1936–1941.battleplan".into(), first_hour: Some(hour(1936, 1, 1)), last_hour: Some(hour(1941, 6, 22)), bytes: 2048 * MB, flag: None },
        ],
        unreadable: None,
    }
}

fn panel_of(model: Model) -> Scene {
    Scene::Panel(Box::new(model), None)
}

fn os(code: i32, path: &str) -> Fault {
    let error = std::io::Error::from_raw_os_error(code);
    Fault::io(&error, format!("{path}: {error}"))
}

fn with_problem(snapshot: Snapshot, problem: Notice) -> Scene {
    panel_of(model(Snapshot { problem: Some(problem), ..snapshot }))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let mut scenes = vec![
        ("01-waiting", panel_of(model(Snapshot { automatic: true, ..Snapshot::default() }))),
        ("02-waiting-auto-off", panel_of(model(Snapshot { automatic: false, ..Snapshot::default() }))),
        ("03-not-recording", panel_of(model(Snapshot { phase: Phase::NotRecording, spool_bytes: None, ..recording() }))),
        ("04-recording-final-name", panel_of(model(recording()))),
        ("05-recording-temporary-name", panel_of(model(temporary()))),
    ];
    let mut saving = model(recording());
    saving.status(Snapshot { phase: Phase::Saving, stopping: true, revision: 2, ..recording() });
    scenes.push(("06-saving", panel_of(saving)));
    scenes.push(("07-saved", panel_of(model(Snapshot { phase: Phase::Saved, spool_bytes: None, ..recording() }))));
    scenes.push(("08-discarded", panel_of(model(Snapshot { phase: Phase::Discarded, ..recording() }))));
    let mut stop = model(recording());
    stop.act(Act::ToggleAsk, 1);
    scenes.push(("09-stop-question", panel_of(stop)));
    let mut discard = model(recording());
    discard.act(Act::ToggleAsk, 1);
    discard.act(Act::AskDiscard, 1);
    scenes.push(("10-discard-continued", panel_of(discard)));
    let mut discard_new = model(temporary());
    discard_new.act(Act::ToggleAsk, 1);
    discard_new.act(Act::AskDiscard, 1);
    scenes.push(("11-discard-new-file", panel_of(discard_new)));
    let quit = model(Snapshot { prompt: Some(Prompt { id: 1, quitting: true, discarding: false, session_key: 3 }), ..recording() });
    scenes.push(("12-quit-question", panel_of(quit)));
    let mut failed = model(recording());
    failed.act(Act::ToggleAsk, 1);
    failed.reply(Reply::Prompt { result: Err(os(32, r"spool retained at C:\Recordings\sessions\7")), retry: Retry::Stop { discard: false, session_key: 3 } });
    let mut retrying = model(recording());
    retrying.act(Act::ToggleAsk, 1);
    retrying.reply(Reply::Prompt { result: Err(os(32, r"spool retained at C:\Recordings\sessions\7")), retry: Retry::Stop { discard: false, session_key: 3 } });
    retrying.act(Act::Retry(Retry::Stop { discard: false, session_key: 3 }), 1);
    scenes.push(("13-save-failed", panel_of(failed)));
    scenes.push(("13a-save-retrying", panel_of(retrying)));
    scenes.push(("14-popup-hours-not-recorded", with_problem(recording(), words::dropped_hours(2, 2, "queue full at hour 59001232"))));
    scenes.push(("15-popup-stopped-early", with_problem(Snapshot { phase: Phase::Unsaved, spool_bytes: Some(1069 * MB), ..recording() }, words::stopped_early("collector detached: the game closed its pipe"))));
    let idle = Snapshot { phase: Phase::NotRecording, automatic: true, ..Snapshot::default() };
    scenes.push(("16-popup-folder-unwritable", with_problem(idle.clone(), words::trouble(Trouble::NotStarted, r"Recordings folder D:\BattlePlan Recordings: Access is denied. (os error 5)"))));
    scenes.push(("16a-user-folder", with_problem(idle, words::trouble(Trouble::UserFolder, "Paradox user directory unavailable"))));
    let mut recovered = model(Snapshot { automatic: true, ..Snapshot::default() });
    let mut rows = listing();
    rows.unsaved[0].status = Row::Recovered;
    recovered.recordings = Some(rows);
    scenes.push(("16b-recover", panel_of(recovered)));
    scenes.push(("17-popup-disk-full", with_problem(recording(), words::trouble(Trouble::Stopped, "spool write: There is not enough space on the disk. (os error 112)"))));
    scenes.push(("18-popup-another-recorder", with_problem(Snapshot { automatic: true, ..Snapshot::default() }, words::trouble(Trouble::AnotherRecorder, "the collector is already loaded in process 4120"))));
    scenes.push(("19-popup-nothing-recorded", with_problem(Snapshot { automatic: true, ..Snapshot::default() }, words::trouble(Trouble::UnknownBuild, "withheld: the game build is unrecognised"))));
    scenes.push(("20-popup-loads-not-recorded", panel_of(model(Snapshot { omitted: Some(OmittedLoads { loads: 2, hours: 46, reason: Some(OmissionReason::Settings) }), ..recording() }))));
    scenes.push(("21-falling-behind", panel_of(model(Snapshot { behind: Some(14), ..recording() }))));
    scenes.push(("22-unrecognised-build", panel_of(model(Snapshot { build_warning: Some("game build 1.16.9 isn’t in the verified list".into()), ..recording() }))));
    scenes.push(("23-name-not-applied", with_problem(temporary(), words::name_not_updated(&[r"C:\Recordings\Nationalist Spain 1943 (Recording).battleplan".to_owned()]))));
    scenes.push(("24-loads-not-recorded-quiet", panel_of(model(Snapshot { phase: Phase::NotRecording, omitted: Some(OmittedLoads { loads: 2, hours: 46, reason: Some(OmissionReason::Off) }), spool_bytes: None, ..recording() }))));
    let mut waiting = model(Snapshot { phase: Phase::NotRecording, spool_bytes: None, ..recording() });
    waiting.recordings = Some(listing());
    scenes.push(("25-waiting-to-save", panel_of(waiting)));
    let mut ready = model(recording());
    ready.update = Some(update(Status::Available, Some("0.1.418"), Some("0.1.418")));
    scenes.push(("26-update-ready", panel_of(ready)));
    for (name, state) in [
        ("26a-update-check", update(Status::UpToDate, None, None)),
        ("26b-update-checking", update(Status::Checking, None, None)),
        ("26c-update-available", update(Status::Available, Some("0.1.418"), None)),
        ("26d-update-downloading", update(Status::Downloading, Some("0.1.418"), None)),
        ("26e-update-blocked", UpdateState { install_blocked: Some("BattlePlan Recorder is recording. Stop the recording, then restart.".into()), ..update(Status::Available, Some("0.1.418"), Some("0.1.418")) }),
        ("26f-update-download-failed", UpdateState { status: Status::Error, error_context: Some(app_update::Action::Download), message: Some("Update 0.1.418 couldn’t be downloaded: the connection was reset.".into()), ..update(Status::Available, Some("0.1.418"), None) }),
    ] {
        let mut shown = model(Snapshot { phase: Phase::NotRecording, spool_bytes: None, ..recording() });
        shown.update = Some(state);
        scenes.push((name, panel_of(shown)));
    }
    let mut restart = model(Snapshot { phase: Phase::NotRecording, spool_bytes: None, ..recording() });
    restart.update = Some(update(Status::Available, Some("0.1.418"), Some("0.1.418")));
    restart.act(Act::UpdatePress, 1);
    scenes.push(("27-restart-question", panel_of(restart)));
    let mut list = model(recording());
    list.view = View::Recordings;
    list.recordings = Some(listing());
    scenes.push(("28-recordings", panel_of(list)));
    let mut reading = model(recording());
    reading.view = View::Recordings;
    reading.recordings = None;
    scenes.push(("29-recordings-reading", panel_of(reading)));
    let mut unreadable = model(recording());
    unreadable.view = View::Recordings;
    unreadable.recordings = Some(Recordings { unreadable: Some(Unreadable { whole: false, detail: r"C:\Recordings\old: Access is denied. (os error 5)".into() }), ..listing() });
    scenes.push(("30-recordings-unreadable", panel_of(unreadable)));
    let mut empty = model(recording());
    empty.view = View::Recordings;
    scenes.push(("31-recordings-empty", panel_of(empty)));
    let mut menu = model(recording());
    menu.view = View::Recordings;
    menu.recordings = Some(listing());
    menu.act(Act::RowMenu(Some(r"C:\Recordings\SPR 1936–1943 (Multiplayer).battleplan".into())), 1);
    scenes.push(("32-recordings-row-menu", panel_of(menu)));
    for (name, state) in [("33-settings-up-to-date", update(Status::UpToDate, None, None)), ("34-settings-available", update(Status::Available, Some("0.1.418"), None)), ("35-settings-downloading", update(Status::Downloading, Some("0.1.418"), None)), ("36-settings-ready", update(Status::Available, Some("0.1.418"), Some("0.1.418")))] {
        let mut settings = model(recording());
        settings.view = View::Settings;
        settings.update = Some(state);
        scenes.push((name, panel_of(settings)));
    }
    let long = |state: UpdateState| UpdateState { current_version: "0.1.412-nightly.20261210+7f3c2a1", available_version: state.available_version.as_ref().map(|_| "0.1.418-nightly.20261214+c41d9e0".to_owned()), downloaded_version: state.downloaded_version.as_ref().map(|_| "0.1.418-nightly.20261214+c41d9e0".to_owned()), ..state };
    for (name, state) in [
        ("36a-settings-unread", None),
        ("36b-settings-checking", Some(update(Status::Checking, None, None))),
        ("36c-settings-downloading-0", Some(UpdateState { download_percent: Some(0.0), ..update(Status::Downloading, Some("0.1.418"), None) })),
        ("36d-settings-downloading-100", Some(UpdateState { download_percent: Some(100.0), ..update(Status::Downloading, Some("0.1.418"), None) })),
        ("36e-settings-blocked", Some(UpdateState { install_blocked: Some("BattlePlan Recorder is recording. Stop the recording, then restart.".into()), ..update(Status::Available, Some("0.1.418"), Some("0.1.418")) })),
        ("36f-settings-download-failed", Some(UpdateState { status: Status::Error, error_context: Some(app_update::Action::Download), message: Some("Update 0.1.418 couldn’t be downloaded: the connection was reset.".into()), ..update(Status::Available, Some("0.1.418"), None) })),
        ("36g-settings-updates-off", Some(UpdateState { enabled: false, ..update(Status::UpToDate, None, None) })),
        ("36h-settings-long-up-to-date", Some(long(update(Status::UpToDate, None, None)))),
        ("36i-settings-long-available", Some(long(update(Status::Available, Some("x"), None)))),
        ("36j-settings-long-downloading", Some(long(update(Status::Downloading, Some("x"), None)))),
        ("36k-settings-long-switch", Some(UpdateState { downgrade: true, ..long(update(Status::Available, Some("x"), Some("x"))) })),
        ("36l-settings-long-blocked", Some(UpdateState { install_blocked: Some("BattlePlan Recorder is recording. Stop the recording, then restart.".into()), ..long(update(Status::Available, Some("x"), Some("x"))) })),
    ] {
        let mut settings = model(recording());
        settings.view = View::Settings;
        settings.update = state;
        scenes.push((name, panel_of(settings)));
    }
    let mut check_failed = model(recording());
    check_failed.view = View::Settings;
    check_failed.update = Some(UpdateState { status: Status::Error, error_context: Some(app_update::Action::Check), message: Some("error sending request for url (https://example.invalid/feed.json): connection refused (os error 10061)".into()), ..update(Status::UpToDate, None, None) });
    scenes.push(("37-settings-check-failed", panel_of(check_failed)));
    let mut details = model(recording());
    details.reply(Reply::Plain { result: Err(os(5, r"D:\BattlePlan Recordings")), plain: crate::model::Plain::Folder });
    scenes.push(("38-action-error-details", Scene::Panel(Box::new(details), Some(status::DETAILS))));
    let long = Snapshot { name: Some("Kingdom Of The Two Sicilies Under Regency 1936–1948 (Multiplayer)".into()), ..recording() };
    scenes.push(("39-long-name", panel_of(model(long.clone()))));
    let long_temporary = Snapshot { name: Some("Kingdom Of The Two Sicilies Under Regency 1943 (Recording)".into()), ..temporary() };
    scenes.push(("40-long-temporary-name", panel_of(model(long_temporary.clone()))));
    scenes.push(("41-long-temporary-name-error", with_problem(long_temporary, words::dropped_hours(2, 2, "queue full at hour 59001232"))));
    scenes.push(("42-not-recording-long-name", panel_of(model(Snapshot { phase: Phase::NotRecording, ..long.clone() }))));
    scenes.push(("43-saved-long-name", panel_of(model(Snapshot { phase: Phase::Saved, ..long.clone() }))));
    scenes.push(("44-not-recording-late-date", panel_of(model(Snapshot { phase: Phase::NotRecording, hour: Some(hour(1943, 9, 28) + 23), ..long.clone() }))));
    scenes.push(("tooltip-recording", Scene::Tooltip(tray::tooltip(&long))));
    scenes.push(("tooltip-question", Scene::Tooltip(tray::tooltip(&Snapshot { prompt: Some(Prompt { id: 1, quitting: true, discarding: false, session_key: 3 }), ..recording() }))));
    scenes.push(("tooltip-error", Scene::Tooltip(tray::tooltip(&Snapshot { problem: Some(words::dropped_hours(2, 2, "")), ..recording() }))));
    scenes.push(("tooltip-behind", Scene::Tooltip(tray::tooltip(&Snapshot { behind: Some(14), ..recording() }))));
    scenes
}

fn icons(folder: &Path) {
    for (light, state) in [(Light::Idle, "idle"), (Light::Recording, "recording"), (Light::Saving, "saving"), (Light::Attention, "attention"), (Light::RecordingAttention, "rec-attention"), (Light::Error, "error")] {
        for (light_taskbar, taskbar, ground) in [(true, "light", [0xee_u8, 0xee, 0xee]), (false, "dark", [0x1c_u8, 0x1c, 0x1c])] {
            for size in [16_u32, 32] {
                let pixels = tray::icon_pixels(light, size, light_taskbar);
                let mut over = Vec::with_capacity(pixels.len());
                for pixel in pixels.chunks_exact(4) {
                    let alpha = u32::from(pixel[3]);
                    for channel in 0..3 {
                        over.push(((u32::from(pixel[channel]) * alpha + u32::from(ground[channel]) * (255 - alpha)) / 255) as u8);
                    }
                    over.push(255);
                }
                write_png(&folder.join(format!("{state}-{taskbar}-{size}.png")), [size, size], &over);
            }
        }
    }
}

#[test]
#[ignore = "writes panel pictures into BATTLEPLAN_RECORDER_SHOTS; run by name to look at the panel"]
fn panel_shots() {
    let out = std::env::var_os("BATTLEPLAN_RECORDER_SHOTS").expect("set BATTLEPLAN_RECORDER_SHOTS to a scratch folder");
    let mut gpu = Gpu::new();
    let largest = app_state::settings::Typography { size: app_state::settings::TEXT_SIZE.end().round() as u8, ..app_state::settings::Typography::default() };
    for (mode, name) in [(Mode::Light, "light"), (Mode::Dark, "dark")] {
        for (typography, suffix) in [(app_state::settings::Typography::default(), ""), (largest, "-largest-text")] {
            let kit = Kit::new(&kit::theme(&app_state::settings::Settings::default(), mode), false, typography.factor());
            let folder = Path::new(&out).join(format!("{name}{suffix}"));
            std::fs::create_dir_all(&folder).expect("the shot folder");
            for (scene, built) in scenes() {
                shoot(&mut gpu, &kit, &built, &folder.join(format!("{scene}.png")));
            }
        }
    }
    let folder = Path::new(&out).join("icons");
    std::fs::create_dir_all(&folder).expect("the icon folder");
    icons(&folder);
}

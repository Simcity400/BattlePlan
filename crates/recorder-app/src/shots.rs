use crate::{
    commands::{SettingsPatch, SettingsView},
    fault::{Cause, Fault},
    flags::FlagImage,
    kit::{self, Kit},
    model::{Act, Model, Plain, Reply, Retry, Save, View},
    panel::{self, Prompt},
    recordings::{Recordings, Saved, Status as Row, Unreadable, Unsaved},
    snapshot::{OmissionReason, OmittedLoads, Phase, Snapshot},
    tray, words,
    view::{self, Pictures},
};
use chrome_controls::status;
use recorder::controller::Trouble;
use app_update::{Channel, ReleaseNotes, Status, UpdateState};
use egui::{Color32, Rect, Vec2, pos2};
use replay_settings::recorder_settings::RecorderSettings;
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
    let width = panel::WIDTH as f32;
    let mut pictures = Pictures::default();
    let mut height = if matches!(scene, Scene::Panel(..)) { panel::OPENING_HEIGHT as f32 } else { 40.0 };
    let frame = |ctx: &egui::Context, height: f32, pictures: &mut Pictures, events: Vec<egui::Event>| {
        let mut used = height;
        let output = ctx.run_ui(input(width, height, events), |ui| match scene {
            Scene::Panel(model, _) => {
                let frame = kit.panel();
                let response = egui::CentralPanel::default().frame(frame).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    view::draw(ui, kit, model, NOW, pictures);
                    ui.min_rect().height()
                });
                kit.rim(&ui.ctx().layer_painter(response.response.layer_id), response.response.rect);
                used = (response.inner + frame.total_margin().sum().y).ceil();
            }
            Scene::Tooltip(text) => {
                let frame = egui::Frame::new().fill(kit.ink(kit.c.overlay_plate)).stroke(egui::Stroke::new(1.0, kit.ink(kit.c.overlay_edge))).inner_margin(8_i8);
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
    let rgba = gpu.render(&ctx, output, size, kit.ink(kit.c.overlay_plate));
    write_png(path, size, &rgba);
}

fn hour(year: i32, month: usize, day: i32) -> i32 {
    use game_base::calendar::{DAYS_PER_YEAR, HOUR_EPOCH, HOURS_PER_DAY, MONTH_LENGTHS};
    let days = year * DAYS_PER_YEAR + MONTH_LENGTHS[..month - 1].iter().sum::<i32>() + day - 1;
    HOUR_EPOCH + days * HOURS_PER_DAY
}

fn flag() -> FlagImage {
    let (width, height) = (60_u32, 40_u32);
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for _ in 0..height {
        for x in 0..width {
            pixels.extend_from_slice(match x * 3 / width {
                0 => &[0x1f, 0x4e, 0x8c, 0xff],
                1 => &[0xf2, 0xf2, 0xf2, 0xff],
                _ => &[0xc8, 0x2a, 0x2a, 0xff],
            });
        }
    }
    FlagImage { width, height, pixels }
}

fn recording() -> Snapshot {
    Snapshot {
        phase: Phase::Recording,
        campaign: Some(CAMPAIGN.into()),
        recording: Some(format!(r"C:\Recordings\{CAMPAIGN}.battleplan")),
        name: Some("Kestrel Union 1936–1943".into()),
        continued: true,
        hour: Some(hour(1943, 6, 12)),
        first_hour: Some(hour(1936, 1, 1)),
        spool_bytes: Some(1229 * MB),
        saved_bytes: Some(214 * MB),
        started_at: Some(NOW - (2 * 60 + 14) * 60_000),
        automatic: true,
        session: Some(r"C:\Recordings\sessions\7".into()),
        flag: Some(flag()),
        session_key: Some(3),
        revision: 1,
        ..Snapshot::default()
    }
}

fn settings_view() -> SettingsView {
    SettingsView { settings: RecorderSettings::default(), recordings_folder: r"C:\Users\Player\Documents\BattlePlan\Recordings".into(), folders_unread: None, start_with_windows: true, warning: None }
}

fn update(available: bool) -> UpdateState {
    UpdateState {
        enabled: true,
        status: if available { Status::Available } else { Status::UpToDate },
        channel: Channel::Nightly,
        build: app_update::Build::Nightly,
        current_version: "0.1.412",
        available_version: available.then(|| "0.1.418".into()),
        downloaded_version: None,
        releases: if available {
            vec![
                ReleaseNotes { version: "0.1.418".into(), since: Some("0.1.417".into()), date: Some("2026-12-01T07:00:00Z".into()), changes: 3, highlights: None, more: None, pulls: vec![app_update::Pull { number: 1880, title: "Columnar writer: PATCH keeps list runs behind a changed count".into() }, app_update::Pull { number: 1881, title: "Tray: refresh the recordings list after a save".into() }] },
                ReleaseNotes { version: "0.1.417".into(), since: Some("0.1.416".into()), date: Some("2026-11-30T07:00:00Z".into()), changes: 2, highlights: Some(Vec::new()), more: None, pulls: Vec::new() },
            ]
        } else {
            Vec::new()
        },
        unlisted: false,
        download_percent: None,
        checked_at: Some(NOW - 600_000),
        message: None,
        error_context: None,
        install_blocked: None,
        channel_warning: None,
        downgrade: false,
        revision: 1,
    }
}

fn model(snapshot: Snapshot) -> Model {
    let mut model = Model::new("shot".into(), snapshot, false, Some(Ok(update(false))));
    model.settings = Some(settings_view());
    model.recordings = Some(Recordings::default());
    model
}

fn listing() -> Recordings {
    Recordings {
        unsaved: vec![
            Unsaved { session: "s1".into(), campaign: CAMPAIGN.into(), recording: None, name: Some("Kestrel Union 1936–1943".into()), first_hour: Some(hour(1936, 1, 1)), last_hour: Some(hour(1943, 6, 12)), spool_bytes: Some(1229 * MB), status: Row::Recording, flag: Some(flag()) },
            Unsaved { session: "s0".into(), campaign: CAMPAIGN.into(), recording: Some(r"C:\Recordings\Ostmark.battleplan".into()), name: Some("Ostmark 1936–1939".into()), first_hour: Some(hour(1936, 1, 1)), last_hour: Some(hour(1939, 9, 1)), spool_bytes: Some(380 * MB), status: Row::Waiting, flag: None },
        ],
        saved: vec![
            Saved { path: r"C:\Recordings\Germany 1936–1941.battleplan".into(), first_hour: Some(hour(1936, 1, 1)), last_hour: Some(hour(1941, 6, 22)), bytes: 2048 * MB, flag: Some(flag()) },
            Saved { path: r"C:\Recordings\Spain.battleplan".into(), first_hour: Some(hour(1936, 1, 1)), last_hour: Some(hour(1939, 4, 1)), bytes: 640 * MB, flag: None },
        ],
        unreadable: None,
    }
}

fn panel_of(model: Model) -> Scene {
    Scene::Panel(Box::new(model), None)
}

fn details_of(model: Model) -> Scene {
    Scene::Panel(Box::new(model), Some(status::DETAILS))
}

fn os(code: i32, path: &str) -> Fault {
    let error = std::io::Error::from_raw_os_error(code);
    Fault::io(&error, format!("{path}: {error}"))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let mut scenes = Vec::new();
    scenes.push(("home-recording", panel_of(model(recording()))));
    scenes.push(("home-waiting", panel_of(model(Snapshot { automatic: true, ..Snapshot::default() }))));
    let claimed = words::trouble(Trouble::AnotherRecorder, "the collector is already loaded in process 4120");
    scenes.push(("home-another-recorder", panel_of(model(Snapshot { problem: Some(claimed), automatic: true, ..Snapshot::default() }))));
    let saved = Snapshot { phase: Phase::Saved, omitted: Some(OmittedLoads { loads: 2, hours: 46, reason: Some(OmissionReason::Off) }), spool_bytes: None, ..recording() };
    scenes.push(("home-saved-omitted", panel_of(model(saved))));
    let dropped = words::dropped_hours(2, 2, "queue full");
    scenes.push(("home-dropped-hours", panel_of(model(Snapshot { problem: Some(dropped), ..recording() }))));
    let mut folder = model(recording());
    folder.reply(Reply::Plain { result: Err(os(5, r"C:\Users\Player\Documents\BattlePlan\Recordings")), plain: Plain::Folder });
    let mut opened_folder = model(recording());
    opened_folder.reply(Reply::Plain { result: Err(os(5, r"C:\Users\Player\Documents\BattlePlan\Recordings")), plain: Plain::Folder });
    scenes.push(("home-folder-failed", panel_of(folder)));
    scenes.push(("home-folder-failed-details", details_of(opened_folder)));
    let mut campaign = model(recording());
    campaign.reply(Reply::Saved { result: Err(Fault::new(Cause::Gone, "\"7f3c\" isn’t a campaign identifier")), save: Save::Campaign("7f3c".into(), Some(false), None) });
    scenes.push(("home-campaign-unknown", panel_of(campaign)));
    let mut stop = model(recording());
    stop.act(Act::ToggleAsk, 1);
    stop.reply(Reply::Prompt { result: Err(os(32, r"spool retained at C:\Recordings\sessions\7")), retry: Retry::Stop { discard: false, session_key: 3 } });
    scenes.push(("home-stop-failed", panel_of(stop)));
    let mut stop_details = model(recording());
    stop_details.act(Act::ToggleAsk, 1);
    stop_details.reply(Reply::Prompt { result: Err(os(32, r"spool retained at C:\Recordings\sessions\7")), retry: Retry::Stop { discard: false, session_key: 3 } });
    scenes.push(("home-stop-failed-details", details_of(stop_details)));
    let mut discard = model(Snapshot { prompt: Some(Prompt { id: 1, quitting: false, discarding: true, session_key: 3 }), ..recording() });
    discard.opened = Some(3);
    scenes.push(("home-discard", panel_of(discard)));
    let mut list = model(recording());
    list.view = View::Recordings;
    list.recordings = Some(Recordings { unreadable: Some(Unreadable { whole: false, detail: r"C:\Recordings\old: Access is denied. (os error 5)".into() }), ..listing() });
    scenes.push(("recordings", panel_of(list)));
    let mut opened = model(recording());
    opened.view = View::Recordings;
    opened.recordings = Some(listing());
    opened.reply(Reply::Plain { result: Err(os(2, r"C:\Recordings\Spain.battleplan")), plain: Plain::Open(Some(r"C:\Recordings\Spain.battleplan".into())) });
    scenes.push(("recordings-open-failed", panel_of(opened)));
    let mut settings = model(recording());
    settings.view = View::Settings;
    settings.update = Some(update(true));
    scenes.push(("settings", panel_of(settings)));
    let mut failed = model(recording());
    failed.view = View::Settings;
    failed.update = Some(UpdateState { status: Status::Error, error_context: Some(app_update::Action::Check), message: Some("error sending request for url (https://example.invalid/feed.json): connection refused (os error 10061)".into()), ..update(false) });
    scenes.push(("settings-update-failed", panel_of(failed)));
    let mut unsaved = model(recording());
    unsaved.view = View::Settings;
    unsaved.reply(Reply::Saved { result: Err(os(5, r"C:\Users\Player\AppData\Roaming\BattlePlan\recorder\settings.json")), save: Save::Patch(SettingsPatch { auto_save: Some(false), ..SettingsPatch::default() }) });
    scenes.push(("settings-not-saved", panel_of(unsaved)));
    let mut record = model(recording());
    record.view = View::Record;
    scenes.push(("record", panel_of(record)));
    let asking = Snapshot { name: Some("Kestrel Union Grand Campaign With A Long Name 1936–1948".into()), behind: Some(14), prompt: Some(Prompt { id: 1, quitting: true, discarding: false, session_key: 3 }), ..recording() };
    scenes.push(("tray-asking", Scene::Tooltip(tray::tooltip(&asking))));
    scenes.push(("tray-behind", Scene::Tooltip(tray::tooltip(&Snapshot { behind: Some(14), ..recording() }))));
    let claimed = words::trouble(Trouble::AnotherRecorder, "");
    scenes.push(("tray-problem", Scene::Tooltip(tray::tooltip(&Snapshot { problem: Some(claimed), ..Snapshot::default() }))));
    scenes
}

#[test]
#[ignore = "writes panel pictures into BATTLEPLAN_RECORDER_SHOTS; run by name to look at the panel"]
fn panel_shots() {
    let out = std::env::var_os("BATTLEPLAN_RECORDER_SHOTS").expect("set BATTLEPLAN_RECORDER_SHOTS to a scratch folder");
    let mut gpu = Gpu::new();
    for (mode, name) in [(Mode::Light, "light"), (Mode::Dark, "dark")] {
        let kit = Kit::new(&kit::theme(&app_state::settings::Settings::default(), mode), false);
        let folder = Path::new(&out).join(name);
        std::fs::create_dir_all(&folder).expect("the shot folder");
        for (scene, built) in scenes() {
            shoot(&mut gpu, &kit, &built, &folder.join(format!("{scene}.png")));
        }
    }
}

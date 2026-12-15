mod access;
mod art;
mod icons;
mod layout;
mod look;
mod paint;
mod timeline;

use app_harness::{FORMAT, Gpu, Shot};
use layout::{Ctl, Hover, Kind, Laid, Plane, Zone};
use look::Look;
use paint::{Painter, State};
use scene_marks::{Fades, Point, Rect, Scene};
use scene_render::{BackdropSpec, GlassTier, Layer, Light, Placement, Renderer, RendererOptions, Target, WidgetId};
use scene_style::{Mode, ThemeInputs};
use scene_text::TextSystem;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use timeline::View;

const LOGICAL: (f32, f32) = (1600.0, 1000.0);
const SPEED: &str = "1 day/s";
const CONTRASTS: [(&str, f32); 3] = [("min", 50.0), ("default", 75.0), ("max", 100.0)];

fn main() {
    if let Err(e) = run() {
        eprintln!("FAILED {e}");
        std::process::exit(1);
    }
}

fn gpu() -> Result<Gpu, String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let low = std::env::var("BATTLEPLAN_GLASS_GPU").is_ok_and(|v| v == "low");
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: if low { wgpu::PowerPreference::LowPower } else { wgpu::PowerPreference::HighPerformance },
        ..Default::default()
    }))
    .map_err(|e| format!("no GPU adapter: {e}"))?;
    let info = adapter.get_info();
    let wanted = wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS;
    let features = adapter.features() & wanted;
    let limits = wgpu::Limits { max_texture_dimension_2d: adapter.limits().max_texture_dimension_2d, ..wgpu::Limits::default() };
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_features: features, required_limits: limits, ..Default::default() }))
        .map_err(|e| format!("no GPU device on {}: {e}", info.name))?;
    Ok(Gpu { device, queue, adapter: info })
}

fn run() -> Result<(), String> {
    let mut args = std::env::args().skip(1);
    let what = args.next().ok_or("shell-shot captures|bench --out <folder>")?;
    let mut out: Option<PathBuf> = None;
    let mut runs = 3usize;
    let mut frames = 300usize;
    let mut only: Option<String> = None;
    let mut without: Vec<String> = Vec::new();
    while let Some(a) = args.next() {
        let mut v = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--out" => out = Some(PathBuf::from(v()?)),
            "--runs" => runs = v()?.parse().map_err(|_| "runs")?,
            "--frames" => frames = v()?.parse().map_err(|_| "frames")?,
            "--case" => only = Some(v()?),
            "--without" => without = v()?.split(',').map(str::to_owned).collect(),
            x => return Err(format!("unknown argument {x}")),
        }
    }
    let out = out.ok_or("--out <folder> is required")?;
    let gpu = gpu()?;
    eprintln!("adapter: {} ({:?})", gpu.adapter.name, gpu.adapter.backend);
    let text = Arc::new(TextSystem::bundled_only());
    std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    match what.as_str() {
        "captures" => captures(&gpu, &text, &out),
        "bench" => {
            let skip: Vec<W> = W::ALL.into_iter().filter(|w| without.iter().any(|n| n.eq_ignore_ascii_case(&format!("{w:?}")))).collect();
            bench(&gpu, &text, &out, runs, frames, only.as_deref(), &skip)
        }
        x => Err(format!("unknown mode {x}")),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum W {
    Page,
    Side,
    Veil,
    Bar,
    SideGlass,
    BarGlass,
    Play,
    Stress,
}

impl W {
    const ALL: [W; 8] = [W::Page, W::Side, W::Veil, W::Bar, W::SideGlass, W::BarGlass, W::Play, W::Stress];

    fn layer(self) -> Layer {
        match self {
            W::Page => Layer::Page,
            W::Side | W::Veil | W::Bar | W::SideGlass => Layer::Chrome,
            W::BarGlass | W::Play => Layer::Window,
            W::Stress => Layer::Overlay,
        }
    }
}

struct Shell {
    renderer: Renderer,
    texture: wgpu::Texture,
    readback: wgpu::Buffer,
    size: (u32, u32),
    s: f32,
    look: Look,
    laid: Laid,
    state: State,
    widgets: Vec<(WidgetId, Scene)>,
    text: Arc<TextSystem>,
    skip: Vec<W>,
}

impl Shell {
    fn new(gpu: &Gpu, text: &Arc<TextSystem>, size: (u32, u32), s: f32, mode: Mode, contrast: f32, tier: GlassTier, state: State) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shell target"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = (size.0 * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shell readback"),
            size: u64::from(stride * size.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let biggest = size.0.max(size.1).next_power_of_two();
        let page = gpu.device.limits().max_texture_dimension_2d.min(biggest);
        let options = RendererOptions { art_page: page, art_budget: (page as usize) * (page as usize) * 4, ..RendererOptions::default() };
        let mut renderer = Renderer::new(&gpu.device, FORMAT, options, text.clone()).expect("renderer options the device supports");
        let look = Look::new(mode, contrast, s);
        let (w, h) = (size.0 as f32, size.1 as f32);
        let lights = look
            .ground
            .aurora
            .iter()
            .map(|(color, [cx, cy, rx, ry])| {
                let (rx, ry) = (rx * s / w, ry * s / h);
                Light { rect: [cx - rx, cy - ry, cx + rx, cy + ry], color: *color }
            })
            .collect();
        renderer.set_backdrop(BackdropSpec { canvas: look.ground.canvas, lights, lit: true, light_blur: look.ground.aurora_blur * s, saturation: 1.0, pattern: None, image: None, main: None });
        renderer.set_tier(tier);
        for (id, lens) in look.lenses() {
            renderer.set_lens(id, &lens);
        }
        let logical = (w / s, h / s);
        let laid = layout::lay_out(text, s, logical, SPEED, &timeline::span_label(state.view.span()));
        let pane = laid.pane();
        let (pw, ph) = (((pane.width() + look.ground.pane_radius) * s).ceil() as u32, (pane.height() * s).ceil() as u32);
        renderer.set_art(&gpu.queue, paint::MAP, "stand-in map", pw, ph, &art::map(&look, pw, ph)).expect("the map uploads");
        let medal = (40.0 * s).round() as u32;
        renderer.set_art(&gpu.queue, paint::MEDAL, "medal", medal, medal, &art::medal(art::Flag::Ger, medal)).expect("the medal uploads");
        let (fw, fh) = ((22.0 * s).round() as u32, (15.0 * s).round() as u32);
        for f in art::Flag::ALL {
            renderer.set_art(&gpu.queue, paint::flag_art(f), "flag", fw, fh, &art::flag(f, fw, fh)).expect("a flag uploads");
        }
        let full = Rect::new(0.0, 0.0, w, h);
        let widgets = W::ALL.iter().map(|wd| (renderer.add_widget(Placement { rect: full, layer: wd.layer() }).expect("a widget handle"), Scene::new())).collect();
        let mut shell = Shell { renderer, texture, readback, size, s, look, laid, state, widgets, text: text.clone(), skip: Vec::new() };
        shell.rebuild(&W::ALL);
        shell
    }

    fn relayout(&mut self) {
        let logical = (self.size.0 as f32 / self.s, self.size.1 as f32 / self.s);
        self.laid = layout::lay_out(&self.text, self.s, logical, SPEED, &timeline::span_label(self.state.view.span()));
    }

    fn rebuild(&mut self, which: &[W]) {
        let p = Painter { look: &self.look, laid: &self.laid, state: &self.state, text: &self.text, s: self.s };
        for &wd in which {
            let build = match wd {
                _ if self.skip.contains(&wd) => scene_marks::SceneBuilder::new().finish(),
                W::Page => p.page(),
                W::Side => p.widget(&[Zone::Side], Plane::Chrome),
                W::Veil => p.veil(),
                W::Bar => p.widget(&[Zone::Bar, Zone::Caption], Plane::Chrome),
                W::SideGlass => p.widget(&[Zone::Side], Plane::Glass),
                W::BarGlass => p.widget(&[Zone::Bar], Plane::Glass),
                W::Play => p.widget(&[Zone::Bar], Plane::Top),
                W::Stress => p.stress(),
            };
            let (id, scene) = &mut self.widgets[wd as usize];
            scene.reconcile(build, Fades::NONE);
            let patch = scene.patch();
            if !patch.is_empty() {
                self.renderer.apply(*id, &patch).expect("the patch applies");
            }
        }
    }

    fn encode(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder) {
        let view = self.texture.create_view(&Default::default());
        let target = Target { view: &view, texture: Some(&self.texture), size: self.size, backdrop: true };
        self.renderer.render(&gpu.device, &gpu.queue, encoder, &target);
    }

    fn shot(&mut self, gpu: &Gpu) -> Shot {
        self.renderer.prepare(&gpu.device, &gpu.queue);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        self.encode(gpu, &mut encoder);
        let (w, h) = self.size;
        let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo { buffer: &self.readback, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice.get_mapped_range().expect("mapped readback");
            for row in 0..h {
                let a = (row * stride) as usize;
                rgba.extend_from_slice(&data[a..a + (w * 4) as usize]);
            }
        }
        self.readback.unmap();
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Shot { width: w, height: h, rgba }
    }

    fn centre(&self, ctl: Ctl) -> Point {
        self.laid.rect_of(ctl).centre()
    }
}

fn save(shot: &Shot, path: &Path) -> Result<(), String> {
    shot.write_png(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn zoom(shot: &Shot, k: u32) -> Shot {
    let (w, h) = (shot.width * k, shot.height * k);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let i = (((y / k) * shot.width + x / k) * 4) as usize;
            rgba.extend_from_slice(&shot.rgba[i..i + 4]);
        }
    }
    Shot { width: w, height: h, rgba }
}

fn crop(shot: &Shot, r: Rect, s: f32) -> Result<Shot, String> {
    let (x0, y0) = ((r.x0 * s).floor().max(0.0) as u32, (r.y0 * s).floor().max(0.0) as u32);
    let (x1, y1) = (((r.x1 * s).ceil() as u32).min(shot.width), ((r.y1 * s).ceil() as u32).min(shot.height));
    shot.crop(x0, y0, x1 - x0, y1 - y0)
}

fn captures(gpu: &Gpu, text: &Arc<TextSystem>, out: &Path) -> Result<(), String> {
    let size = (LOGICAL.0 as u32, LOGICAL.1 as u32);
    let mut notes = String::new();
    for mode in [Mode::Light, Mode::Dark] {
        let m = look::mode_name(mode);
        let reference = ThemeInputs::reference(mode).contrast;
        for (name, contrast) in CONTRASTS {
            let mut at = Shell::new(gpu, text, size, 1.0, mode, contrast, GlassTier::Full, State::rest(true));
            save(&at.shot(gpu), &out.join(format!("shell_{m}_contrast_{name}.png")))?;
        }
        let mut shell = Shell::new(gpu, text, size, 1.0, mode, reference, GlassTier::Full, State::rest(true));
        let rest = shell.shot(gpu);
        save(&rest, &out.join(format!("shell_{m}.png")))?;
        let hover_at = shell.centre(Ctl::Page(1));
        let press_at = shell.centre(Ctl::Play);
        shell.state.hovered = paint::hit(&shell.laid, hover_at);
        shell.state.pressed = paint::hit(&shell.laid, press_at);
        notes.push_str(&format!("{m}: hover probe at {:.0},{:.0} hit {:?}; press probe at {:.0},{:.0} hit {:?}\n", hover_at.x, hover_at.y, shell.state.hovered, press_at.x, press_at.y, shell.state.pressed));
        shell.rebuild(&W::ALL);
        save(&shell.shot(gpu), &out.join(format!("states_{m}.png")))?;
        let mut flat = Shell::new(gpu, text, size, 1.0, mode, reference, GlassTier::Full, State::rest(false));
        save(&flat.shot(gpu), &out.join(format!("no_refraction_{m}.png")))?;
        for (tier, name) in [(GlassTier::Lite, "lite"), (GlassTier::Flat, "flat"), (GlassTier::Solid, "solid")] {
            let mut t = Shell::new(gpu, text, size, 1.0, mode, reference, tier, State::rest(true));
            save(&t.shot(gpu), &out.join(format!("tier_{name}_{m}.png")))?;
        }
        let knob = paint::knob_rect(&shell.laid, &shell.state.view);
        let knob = Rect::new(knob.x0 - 24.0, knob.y0 - 14.0, knob.x1 + 60.0, knob.y1 + 22.0);
        let joined = shell.laid.items.iter().find(|p| p.kind == Kind::Joined).map_or(shell.laid.rect_of(Ctl::Play), |p| p.rect);
        let joined = Rect::new(joined.x0 - 16.0, joined.y0 - 10.0, joined.x1 + 16.0, joined.y1 + 22.0);
        let mut big = Shell::new(gpu, text, (size.0 * 3, size.1 * 3), 3.0, mode, reference, GlassTier::Full, State::rest(true));
        let detail = big.shot(gpu);
        for (name, region) in [("knob", knob), ("play", joined)] {
            save(&crop(&detail, region, 3.0)?, &out.join(format!("{name}_3x_{m}.png")))?;
            save(&zoom(&crop(&rest, region, 1.0)?, 3), &out.join(format!("{name}_1x_zoomed3_{m}.png")))?;
        }
        if mode == Mode::Light {
            let mut probes = String::from("control\tcentre\thit\n");
            for (_, ctl, _, r) in shell.laid.controls() {
                let c = r.centre();
                probes.push_str(&format!("{ctl:?}\t{:.1},{:.1}\t{:?}\n", c.x, c.y, paint::hit(&shell.laid, c)));
            }
            std::fs::write(out.join("hit_probes.tsv"), probes).map_err(|e| e.to_string())?;
            let update = access::tree(&shell.laid, &shell.state, shell.s, SPEED, Some(Ctl::Play));
            std::fs::write(out.join("accessibility.txt"), access::report(update)).map_err(|e| e.to_string())?;
            let started = Instant::now();
            let n = 200;
            for _ in 0..n {
                let laid = layout::lay_out(text, 1.0, LOGICAL, SPEED, "52 yr");
                std::hint::black_box(laid.nodes);
            }
            notes.push_str(&format!("layout: {} nodes, {:.3} ms per taffy layout (incl. building the tree and measuring text)\n", shell.laid.nodes, started.elapsed().as_secs_f64() * 1000.0 / f64::from(n)));
            let started = Instant::now();
            for _ in 0..n {
                std::hint::black_box(access::tree(&shell.laid, &shell.state, shell.s, SPEED, Some(Ctl::Play)));
            }
            notes.push_str(&format!("accesskit: {:.3} ms per TreeUpdate\n", started.elapsed().as_secs_f64() * 1000.0 / f64::from(n)));
        }
    }
    std::fs::write(out.join("notes.txt"), notes).map_err(|e| e.to_string())
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Case {
    Static,
    Refracting,
    Moving,
    Hovering,
    StressFlat,
    StressBent,
}

impl Case {
    const ALL: [Case; 6] = [Case::Static, Case::Refracting, Case::Moving, Case::Hovering, Case::StressFlat, Case::StressBent];

    fn name(self) -> &'static str {
        match self {
            Case::Static => "a static, no refraction",
            Case::Refracting => "b static, refraction",
            Case::Moving => "c refraction, knob and zoom move",
            Case::Hovering => "d c plus hover glow moving",
            Case::StressFlat => "e b plus a pane-sized lens, no refraction",
            Case::StressBent => "f b plus a pane-sized lens, refraction",
        }
    }
}

fn step(shell: &mut Shell, case: Case, i: usize) -> Vec<W> {
    if matches!(case, Case::Static | Case::Refracting | Case::StressFlat | Case::StressBent) {
        return Vec::new();
    }
    let total = timeline::total();
    let t = i as f64;
    let span = total * (0.5 + 0.5 * (t * 0.021).cos()).max(0.02);
    let playhead = timeline::start() + (t * 0.013).sin() * span * 0.2;
    shell.state.view = View::zoomed(span, playhead);
    let mut dirty = vec![W::Bar, W::BarGlass];
    if case == Case::Hovering {
        let y = 165.0 + ((t * 4.0) % 1550.0 - 775.0).abs();
        let x = 60.0 + 110.0 * (0.5 + 0.5 * (t * 0.05).sin()) as f32;
        let at = Point::new(x, 940.0 - y as f32);
        shell.state.hovered = paint::hit(&shell.laid, at);
        let glows: Vec<Ctl> = shell.laid.controls().filter(|(_, _, s, _)| s.hover == Hover::Glow).map(|(_, c, _, _)| c).collect();
        let rate = (1.0 / 60.0) / 0.14;
        let mut next = Vec::new();
        for c in glows {
            let was = shell.state.glow.iter().find(|(k, _)| *k == c).map_or(0.0, |(_, a)| *a);
            let goal = if shell.state.hovered == Some(c) { 1.0 } else { 0.0 };
            let a = if goal > was { (was + rate).min(goal) } else { (was - rate).max(goal) };
            if a > 0.0 {
                next.push((c, a));
            }
        }
        shell.state.glow = next;
        dirty.extend([W::Side, W::SideGlass]);
    }
    shell.relayout();
    dirty
}

struct Timer {
    set: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    read: wgpu::Buffer,
}

fn percentile(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(((v.len() as f64 - 1.0) * q).round() as usize).copied().unwrap_or(f64::NAN)
}

fn bench(gpu: &Gpu, text: &Arc<TextSystem>, out: &Path, runs: usize, frames: usize, only: Option<&str>, skip: &[W]) -> Result<(), String> {
    let timed = gpu.device.features().contains(wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);
    let period = f64::from(gpu.queue.get_timestamp_period());
    let mut report = format!(
        "adapter\t{}\t{:?}\ntimestamps\t{timed}\nframes\t{frames}\nsize\tcase\trun\tgpu_median_ms\tgpu_p95_ms\tcpu_median_ms\tcpu_p95_ms\tlayout_median_ms\tbuild_median_ms\tprepare_median_ms\tencode_median_ms\tqueue_bytes_per_frame\tlive_blur_passes_per_frame\n",
        gpu.adapter.name, gpu.adapter.backend
    );
    let n = frames as u32;
    let timer = timed.then(|| Timer {
        set: gpu.device.create_query_set(&wgpu::QuerySetDescriptor { label: Some("shell timer"), ty: wgpu::QueryType::Timestamp, count: n * 2 }),
        resolve: gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(n) * 16, usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false }),
        read: gpu.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: u64::from(n) * 16, usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }),
    });
    for size in [(1920u32, 1080u32), (2560, 1440)] {
        for case in Case::ALL.into_iter().filter(|c| only.is_none_or(|o| c.name().starts_with(o))) {
            for run in 0..runs {
                let mut state = State::rest(case != Case::Static);
                state.stress = match case {
                    Case::StressFlat => Some(false),
                    Case::StressBent => Some(true),
                    _ => None,
                };
                let mut shell = Shell::new(gpu, text, size, 1.0, Mode::Light, ThemeInputs::LIGHT.contrast, GlassTier::Full, state);
                shell.skip = skip.to_vec();
                shell.rebuild(&W::ALL);
                for _ in 0..3 {
                    let _ = shell.shot(gpu);
                }
                let _ = shell.renderer.take_queue_writes();
                let passes_before = shell.renderer.blur_stats().live.passes;
                let (mut cpu, mut lay, mut build, mut prep, mut enc) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
                let mut bytes = 0u64;
                for i in 0..n {
                    let t0 = Instant::now();
                    let dirty = step(&mut shell, case, i as usize);
                    let t1 = Instant::now();
                    shell.rebuild(&dirty);
                    let t2 = Instant::now();
                    shell.renderer.prepare(&gpu.device, &gpu.queue);
                    let t3 = Instant::now();
                    let mut encoder = gpu.device.create_command_encoder(&Default::default());
                    if let Some(tm) = &timer {
                        encoder.write_timestamp(&tm.set, i * 2);
                    }
                    shell.encode(gpu, &mut encoder);
                    if let Some(tm) = &timer {
                        encoder.write_timestamp(&tm.set, i * 2 + 1);
                    }
                    let t4 = Instant::now();
                    gpu.queue.submit([encoder.finish()]);
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
                    let ms = |a: Instant, b: Instant| (b - a).as_secs_f64() * 1000.0;
                    cpu.push(ms(t0, t3));
                    enc.push(ms(t3, t4));
                    lay.push(ms(t0, t1));
                    build.push(ms(t1, t2));
                    prep.push(ms(t2, t3));
                    bytes += shell.renderer.take_queue_writes().bytes;
                }
                let passes = (shell.renderer.blur_stats().live.passes - passes_before) as f64 / f64::from(n);
                let mut gpu_ms: Vec<f64> = Vec::new();
                if let Some(tm) = &timer {
                    let mut encoder = gpu.device.create_command_encoder(&Default::default());
                    encoder.resolve_query_set(&tm.set, 0..n * 2, &tm.resolve, 0);
                    encoder.copy_buffer_to_buffer(&tm.resolve, 0, &tm.read, 0, u64::from(n) * 16);
                    gpu.queue.submit([encoder.finish()]);
                    let slice = tm.read.slice(..);
                    slice.map_async(wgpu::MapMode::Read, |_| {});
                    gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
                    {
                        let data = slice.get_mapped_range().expect("mapped");
                        let stamps: Vec<u64> = data.chunks_exact(8).map(|b| u64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]])).collect();
                        gpu_ms = stamps.chunks_exact(2).map(|p| p[1].saturating_sub(p[0]) as f64 * period / 1.0e6).collect();
                    }
                    tm.read.unmap();
                }
                let (g50, g95) = (percentile(&mut gpu_ms, 0.5), percentile(&mut gpu_ms, 0.95));
                let (c50, c95) = (percentile(&mut cpu, 0.5), percentile(&mut cpu, 0.95));
                report.push_str(&format!(
                    "{}x{}\t{}\t{run}\t{g50:.3}\t{g95:.3}\t{c50:.3}\t{c95:.3}\t{:.3}\t{:.3}\t{:.3}\t{:.3}\t{}\t{passes:.2}\n",
                    size.0,
                    size.1,
                    case.name(),
                    percentile(&mut lay, 0.5),
                    percentile(&mut build, 0.5),
                    percentile(&mut prep, 0.5),
                    percentile(&mut enc, 0.5),
                    bytes / u64::from(n),
                ));
                eprintln!("{}x{} {} run {run}: gpu {g50:.3}/{g95:.3} ms, cpu {c50:.3}/{c95:.3} ms", size.0, size.1, case.name());
            }
        }
    }
    let tag = if std::env::var("BATTLEPLAN_GLASS_GPU").is_ok_and(|v| v == "low") { "low" } else { "default" };
    let without: Vec<String> = skip.iter().map(|w| format!("{w:?}").to_lowercase()).collect();
    let name = if without.is_empty() { format!("bench_{tag}.tsv") } else { format!("bench_{tag}_without_{}.tsv", without.join("_")) };
    std::fs::write(out.join(name), report).map_err(|e| e.to_string())
}

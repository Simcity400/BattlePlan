use app_harness::page::PageConfig;
use app_harness::Page;
use scene_render::{GlassTier, Renderer, RendererOptions, Target, WidgetId};
use scene_style::Mode;
use scene_text::TextSystem;
use std::io::Write;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Window, WindowId};

#[derive(Clone)]
struct Opts {
    page: PageConfig,
    seconds: f64,
    hold: f64,
    fifo: bool,
    tier: GlassTier,
    stats: Option<String>,
}

fn parse() -> Opts {
    let mut o = Opts { page: PageConfig::default(), seconds: 10.0, hold: 2.0, fifo: true, tier: GlassTier::Full, stats: None };
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut v = || args.next().unwrap_or_else(|| panic!("{a} needs a value"));
        match a.as_str() {
            "--theme" => o.page.mode = if v() == "light" { Mode::Light } else { Mode::Dark },
            "--scale" => o.page.scale = v().parse().expect("scale"),
            "--size" => {
                let s = v();
                let (w, h) = s.split_once('x').expect("WxH");
                o.page.size = (w.parse().expect("width"), h.parse().expect("height"));
            }
            "--speed" => o.page.hours_per_second = v().parse().expect("hours per second"),
            "--figures" => o.page.figures_every_frame = v() == "frame",
            "--no-overlay" => o.page.overlay = false,
            "--page" => o.page.family = v() == "family",
            "--seconds" => o.seconds = v().parse().expect("seconds"),
            "--hold" => o.hold = v().parse().expect("hold"),
            "--present" => o.fifo = v() != "immediate",
            "--tier" => o.tier = if v() == "flat" { GlassTier::Flat } else { GlassTier::Full },
            "--stats" => o.stats = Some(v()),
            x => panic!("unknown argument {x}"),
        }
    }
    o
}

fn say(s: String) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{s}");
    let _ = out.flush();
}

fn unix_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

#[derive(Default)]
struct Stats {
    presented: u64,
    skipped: u64,
    late: u64,
    intervals: Vec<f64>,
    work_ms: Vec<f64>,
    step_ms: Vec<f64>,
    widget_patch_bytes: Vec<f64>,
    frame_patch_bytes: Vec<f64>,
    upload_bytes: Vec<f64>,
    upload_writes: Vec<f64>,
    rebuilt: u64,
    family: [(f64, f64); 6],
    phases: [f64; 4],
    phase_frames: f64,
    last: Option<Instant>,
}

fn pct(v: &mut [f64], p: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p).round() as usize]
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
}

enum Phase {
    First,
    Hold(Instant),
    Play(Instant),
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    surface_copy: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    text: Arc<TextSystem>,
    page: Box<dyn Page>,
    ids: Vec<WidgetId>,
    phase: Phase,
    shown: u64,
    stats: Stats,
    size: (u32, u32),
}

struct App {
    opts: Opts,
    state: Option<State>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        let (w, h) = self.opts.page.size;
        let attrs = Window::default_attributes()
            .with_title("scene-demo")
            .with_decorations(false)
            .with_position(winit::dpi::PhysicalPosition::new(0, 0))
            .with_inner_size(winit::dpi::PhysicalSize::new(w, h));
        let window = Arc::new(el.create_window(attrs).expect("window"));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).expect("surface");
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: if std::env::var("BP_ADAPTER").as_deref() == Ok("low") { wgpu::PowerPreference::LowPower } else { wgpu::PowerPreference::HighPerformance },
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .expect("adapter");
        say(format!("ADAPTER {} {:?}", adapter.get_info().name, adapter.get_info().backend));
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("device");
        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).expect("a non-sRGB surface format");
        let surface_copy = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let usage = if surface_copy { wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::RENDER_ATTACHMENT };
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            width: w,
            height: h,
            present_mode: if self.opts.fifo { wgpu::PresentMode::Fifo } else { wgpu::PresentMode::Immediate },
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        let text = Arc::new(TextSystem::new());
        let page = app_harness::open_page(self.opts.page);
        let mut renderer = Renderer::new(&device, format, RendererOptions::default(), text.clone());
        let look = page.look();
        renderer.set_backdrop(look.backdrop);
        renderer.set_tier(self.opts.tier);
        for (id, r) in page.ramps() {
            renderer.set_ramp(id, r);
        }
        for (id, fw, fh, px) in page.flags() {
            if let Err(e) = renderer.set_art(&queue, id, fw, fh, &px) {
                say(format!("FAILED art {} ({fw}x{fh}) was not uploaded: {e}", id.0));
                el.exit();
                return;
            }
        }
        let ids = page.placements().into_iter().map(|p| renderer.add_widget(p).expect("a widget handle")).collect();
        self.state = Some(State {
            window,
            surface,
            config,
            surface_copy,
            device,
            queue,
            renderer,
            text,
            page,
            ids,
            phase: Phase::First,
            shown: 0,
            stats: Stats::default(),
            size: (w, h),
        });
        el.set_control_flow(ControlFlow::Poll);
        if let Some(st) = &self.state {
            st.window.request_redraw();
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        let Some(st) = self.state.as_mut() else { return };
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(size) if size.width > 0 && size.height > 0 => {
                st.config.width = size.width;
                st.config.height = size.height;
                st.surface.configure(&st.device, &st.config);
                st.size = (size.width, size.height);
            }
            WindowEvent::RedrawRequested => {
                if redraw(st, &self.opts) {
                    el.exit();
                    return;
                }
                st.window.request_redraw();
            }
            _ => {}
        }
    }
}

fn advance(st: &mut State, dt: f64) -> (usize, usize) {
    let t = Instant::now();
    let renderer = &mut st.renderer;
    let ids = &st.ids;
    let text = &st.text;
    let mut bytes = Vec::with_capacity(ids.len());
    let s = st.page.step(dt, text, &mut |i, _, p| {
        bytes.push(p.bytes() as f64);
        renderer.apply(ids[i], &p).expect("a widget patch applies");
    });
    st.stats.step_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    st.stats.widget_patch_bytes.extend(bytes);
    st.stats.frame_patch_bytes.push(s.patch_bytes as f64);
    st.stats.rebuilt += s.rebuilt as u64;
    for (acc, v) in st.stats.phases.iter_mut().zip(s.seconds) {
        *acc += v;
    }
    st.stats.phase_frames += 1.0;
    for (acc, (b, n)) in st.stats.family.iter_mut().zip(s.family_bytes) {
        acc.0 += b as f64;
        acc.1 += n as f64;
    }
    (s.marks, s.records)
}

fn render(st: &mut State) -> bool {
    let frame = match st.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
        other => {
            eprintln!("surface: {other:?}");
            return false;
        }
    };
    st.renderer.prepare(&st.device, &st.queue);
    let view = frame.texture.create_view(&Default::default());
    let mut encoder = st.device.create_command_encoder(&Default::default());
    let target = Target { view: &view, texture: st.surface_copy.then_some(&frame.texture), size: st.size, backdrop: true };
    st.renderer.render(&st.device, &st.queue, &mut encoder, &target);
    st.queue.submit([encoder.finish()]);
    st.window.pre_present_notify();
    st.queue.present(frame);
    let u = st.renderer.take_upload_stats();
    st.stats.upload_bytes.push(u.bytes as f64);
    st.stats.upload_writes.push(u.writes as f64);
    true
}

fn redraw(st: &mut State, opts: &Opts) -> bool {
    match st.phase {
        Phase::First => {
            advance(st, 1.0 / 60.0);
            if render(st) {
                let _ = st.device.poll(wgpu::PollType::wait_indefinitely());
                say(format!("FIRST {:.1}", unix_ms()));
                st.phase = Phase::Hold(Instant::now());
            }
            false
        }
        Phase::Hold(t) => {
            if t.elapsed().as_secs_f64() < opts.hold {
                std::thread::sleep(Duration::from_millis(5));
            } else {
                say(format!("PLAY {:.1}", unix_ms()));
                st.phase = Phase::Play(Instant::now());
                st.stats = Stats::default();
                st.shown = 0;
            }
            false
        }
        Phase::Play(t0) => {
            let el = t0.elapsed().as_secs_f64();
            if el >= opts.seconds {
                finish(st, opts, el);
                return true;
            }
            let due = (el * 60.0).floor() as u64 + 1;
            if opts.fifo && due <= st.shown {
                let next = t0 + Duration::from_secs_f64(st.shown as f64 / 60.0);
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                }
                return false;
            }
            let frames = if opts.fifo { due - st.shown } else { 1 };
            if frames > 1 {
                st.stats.skipped += frames - 1;
            }
            let tw = Instant::now();
            let (marks, records) = advance(st, frames as f64 / 60.0);
            let reached_screen = render(st);
            st.shown = if opts.fifo { due } else { st.shown + 1 };
            st.stats.work_ms.push(tw.elapsed().as_secs_f64() * 1000.0);
            if reached_screen {
                let now = Instant::now();
                if let Some(l) = st.stats.last {
                    st.stats.intervals.push((now - l).as_secs_f64() * 1000.0);
                }
                st.stats.last = Some(now);
                st.stats.presented += 1;
            } else {
                st.stats.skipped += 1;
            }
            if opts.fifo && (t0.elapsed().as_secs_f64() - (st.shown - 1) as f64 / 60.0) * 1000.0 > 12.0 {
                st.stats.late += 1;
            }
            let _ = (marks, records);
            false
        }
    }
}

fn finish(st: &mut State, opts: &Opts, el: f64) {
    let s = &mut st.stats;
    let widgets = st.ids.len();
    let mem = st.renderer.memory();
    let atlas = st.renderer.atlas_stats();
    let json = format!(
        concat!(
            "{{\"presenter\":\"scene-demo\",\"size\":\"{}x{}\",\"scale\":{},\"theme\":\"{:?}\",\"speed_h_per_s\":{},",
            "\"figures_every_frame\":{},\"widgets\":{},\"play_seconds\":{:.3},\"presented\":{},\"fps\":{:.2},\"skipped\":{},",
            "\"late_over_12ms\":{},\"interval_ms\":{{\"p50\":{:.2},\"p95\":{:.2},\"p99\":{:.2},\"max\":{:.2}}},",
            "\"work_ms_per_frame\":{{\"mean\":{:.3},\"p99\":{:.3}}},\"step_ms_per_frame\":{{\"mean\":{:.3},\"p99\":{:.3}}},",
            "\"patch_bytes_per_widget_step\":{{\"mean\":{:.0},\"p95\":{:.0},\"max\":{:.0}}},\"patch_bytes_per_frame\":{{\"mean\":{:.0},\"p95\":{:.0}}},",
            "\"upload_bytes_per_frame\":{{\"mean\":{:.0},\"p95\":{:.0}}},\"upload_writes_per_frame\":{:.1},\"rebuilt_widget_steps\":{},\"instances\":{},",
            "\"atlas\":{{\"pages\":{},\"max_pages\":{},\"resident\":{},\"evictions\":{}}},",
            "\"patch_bytes_by_family\":{{\"table\":{:.0},\"chart\":{:.0},\"bars\":{:.0},\"heat\":{:.0},\"ring\":{:.0},\"overlay\":{:.0}}},",
            "\"step_ms_by_phase\":{{\"layout_and_build\":{:.3},\"reconcile\":{:.3},\"pose\":{:.3},\"advance_and_patch\":{:.3}}},",
            "\"gpu_bytes\":{{\"records\":{},\"order\":{},\"slots\":{},\"glyph_atlas\":{},\"art_atlas\":{},\"backdrop\":{},\"live_blur\":{},\"mirrors_cpu\":{},\"total\":{}}}}}"
        ),
        st.size.0,
        st.size.1,
        opts.page.scale,
        opts.page.mode,
        opts.page.hours_per_second,
        opts.page.figures_every_frame,
        widgets,
        el,
        s.presented,
        s.presented as f64 / el,
        s.skipped,
        s.late,
        pct(&mut s.intervals, 0.5),
        pct(&mut s.intervals, 0.95),
        pct(&mut s.intervals, 0.99),
        pct(&mut s.intervals, 1.0),
        mean(&s.work_ms),
        pct(&mut s.work_ms, 0.99),
        mean(&s.step_ms),
        pct(&mut s.step_ms, 0.99),
        mean(&s.widget_patch_bytes),
        pct(&mut s.widget_patch_bytes, 0.95),
        pct(&mut s.widget_patch_bytes, 1.0),
        mean(&s.frame_patch_bytes),
        pct(&mut s.frame_patch_bytes, 0.95),
        mean(&s.upload_bytes),
        pct(&mut s.upload_bytes, 0.95),
        mean(&s.upload_writes),
        s.rebuilt,
        st.renderer.instance_count(),
        atlas.pages,
        atlas.max_pages,
        atlas.resident,
        atlas.evictions,
        s.family[0].0 / s.family[0].1.max(1.0),
        s.family[1].0 / s.family[1].1.max(1.0),
        s.family[2].0 / s.family[2].1.max(1.0),
        s.family[3].0 / s.family[3].1.max(1.0),
        s.family[4].0 / s.family[4].1.max(1.0),
        s.family[5].0 / s.family[5].1.max(1.0),
        s.phases[0] * 1000.0 / s.phase_frames.max(1.0),
        s.phases[1] * 1000.0 / s.phase_frames.max(1.0),
        s.phases[2] * 1000.0 / s.phase_frames.max(1.0),
        s.phases[3] * 1000.0 / s.phase_frames.max(1.0),
        mem.record_buffer,
        mem.order_buffer,
        mem.slot_buffer,
        mem.glyph_atlas,
        mem.art_atlas,
        mem.backdrop,
        mem.live_blur,
        mem.mirrors,
        mem.total(),
    );
    if let Some(p) = &opts.stats {
        let _ = std::fs::write(p, &json);
    }
    say(format!("DONE {json}"));
}

fn main() {
    let opts = parse();
    let el = EventLoop::new().expect("event loop");
    let mut app = App { opts, state: None };
    el.run_app(&mut app).expect("run");
}

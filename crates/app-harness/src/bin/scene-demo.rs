use app_harness::page::PageConfig;
use app_harness::present::{Acquired, Pace, Pacer, SurfaceAction, SurfaceState, interval_summary, present_mode};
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
            "--present" => {
                o.fifo = match v().as_str() {
                    "fifo" => true,
                    "immediate" => false,
                    other => fail(&format!("--present {other} is neither fifo nor immediate")),
                }
            }
            "--tier" => o.tier = if v() == "flat" { GlassTier::Flat } else { GlassTier::Full },
            "--stats" => o.stats = Some(v()),
            x => panic!("unknown argument {x}"),
        }
    }
    o
}

fn say(s: String) {
    let _ = said(&s);
}

fn said(s: &str) -> std::io::Result<()> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{s}")?;
    out.flush()
}

fn unix_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

#[derive(Default)]
struct Stats {
    attempts: u64,
    presented: u64,
    failed_acquisitions: u64,
    reconfigured: u64,
    resize_reconfigured: u64,
    recreated: u64,
    skipped_vsync_frames: u64,
    late_attempts: u64,
    intervals: Vec<f64>,
    work_ms: Vec<f64>,
    step_ms: Vec<f64>,
    panel_ms: Vec<f64>,
    widget_patch_bytes: Vec<f64>,
    frame_patch_bytes: Vec<f64>,
    queue_bytes: Vec<f64>,
    queue_calls: Vec<f64>,
    rebuilt: u64,
    family: [(f64, f64); 6],
    phases: Option<[f64; 4]>,
    steps: f64,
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
    First { stepped: bool },
    Hold(Instant),
    Play(Instant),
}

struct State {
    window: Arc<Window>,
    instance: wgpu::Instance,
    surface: wgpu::Surface<'static>,
    surface_state: SurfaceState,
    pacer: Pacer,
    config: wgpu::SurfaceConfiguration,
    surface_copy: bool,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    text: Arc<TextSystem>,
    page: Box<dyn Page>,
    ids: Vec<WidgetId>,
    phase: Phase,
    stats: Stats,
    size: (u32, u32),
}

struct App {
    opts: Opts,
    state: Option<State>,
    outcome: Option<Result<(), String>>,
    stats_file: Option<std::fs::File>,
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
            .with_resizable(false)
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
        let present = match present_mode(self.opts.fifo, &caps.present_modes) {
            Ok(m) => m,
            Err(e) => {
                self.outcome = Some(Err(e));
                el.exit();
                return;
            }
        };
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).expect("a non-sRGB surface format");
        let surface_copy = caps.usages.contains(wgpu::TextureUsages::COPY_SRC);
        let usage = if surface_copy { wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC } else { wgpu::TextureUsages::RENDER_ATTACHMENT };
        let config = wgpu::SurfaceConfiguration {
            usage,
            format,
            width: w,
            height: h,
            present_mode: present,
            desired_maximum_frame_latency: 2,
            alpha_mode: wgpu::CompositeAlphaMode::Auto,
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&device, &config);
        let text = Arc::new(TextSystem::new());
        let page = app_harness::open_page(self.opts.page);
        let mut renderer = Renderer::new(&device, format, RendererOptions::default(), text.clone()).expect("default renderer options suit the device");
        let look = page.look();
        renderer.set_faces(&look.glass);
        renderer.set_backdrop(look.backdrop);
        renderer.set_tier(self.opts.tier);
        for (id, r) in page.ramps() {
            renderer.set_ramp(id, r);
        }
        for (id, fw, fh, px) in page.flags() {
            if let Err(e) = renderer.set_art(&queue, id, &format!("art {}", id.0), fw, fh, &px) {
                say(format!("WARNING art {} ({fw}x{fh}) shows the placeholder: {e}", id.0));
            }
        }
        let ids = page.placements().into_iter().map(|p| renderer.add_widget(p).expect("a widget handle")).collect();
        self.state = Some(State {
            window,
            instance,
            surface,
            surface_state: SurfaceState::default(),
            pacer: Pacer::new(self.opts.fifo),
            config,
            surface_copy,
            device,
            queue,
            renderer,
            text,
            page,
            ids,
            phase: Phase::First { stepped: false },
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
                st.stats.resize_reconfigured += 1;
                st.size = (size.width, size.height);
            }
            WindowEvent::RedrawRequested => {
                if let Some(outcome) = redraw(st, &self.opts, self.stats_file.as_mut()) {
                    self.outcome = Some(outcome);
                    el.exit();
                    return;
                }
                st.window.request_redraw();
            }
            _ => {}
        }
    }
}

fn advance(st: &mut State, dt: f64) {
    let t = Instant::now();
    st.renderer.set_clock(st.renderer.clock() + dt);
    let renderer = &mut st.renderer;
    let ids = &st.ids;
    let text = &st.text;
    let mut bytes = Vec::with_capacity(ids.len());
    let s = st.page.step(dt, text, &mut |i, _, p| {
        bytes.push(p.bytes() as f64);
        renderer.apply(ids[i], &p).expect("a widget patch applies");
    });
    st.stats.step_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    st.stats.panel_ms.push(s.panel_seconds * 1000.0);
    st.stats.widget_patch_bytes.extend(bytes);
    st.stats.frame_patch_bytes.push(s.patch_bytes as f64);
    st.stats.rebuilt += s.rebuilt as u64;
    if let Some(p) = s.phases {
        let acc = st.stats.phases.get_or_insert([0.0; 4]);
        for (a, v) in acc.iter_mut().zip(p) {
            *a += v;
        }
    }
    st.stats.steps += 1.0;
    for (acc, (b, n)) in st.stats.family.iter_mut().zip(s.family_bytes) {
        acc.0 += b as f64;
        acc.1 += n as f64;
    }
}

fn render(st: &mut State) -> Result<Option<Instant>, &'static str> {
    let got = st.surface.get_current_texture();
    let action = st.surface_state.after(Acquired::of(&got));
    let frame = match got {
        wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => t,
        _ => {
            st.stats.failed_acquisitions += 1;
            match action {
                SurfaceAction::Reconfigure => {
                    st.surface.configure(&st.device, &st.config);
                    st.stats.reconfigured += 1;
                }
                SurfaceAction::Recreate => {
                    st.surface = st.instance.create_surface(st.window.clone()).map_err(|_| "surface could not be recreated")?;
                    st.surface.configure(&st.device, &st.config);
                    st.stats.recreated += 1;
                }
                SurfaceAction::End(name) => return Err(name),
                SurfaceAction::Draw | SurfaceAction::DrawThenReconfigure | SurfaceAction::Skip => {}
            }
            return Ok(None);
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
    let presented = Instant::now();
    if action == SurfaceAction::DrawThenReconfigure {
        st.surface.configure(&st.device, &st.config);
        st.stats.reconfigured += 1;
    }
    Ok(Some(presented))
}

fn redraw(st: &mut State, opts: &Opts, stats_file: Option<&mut std::fs::File>) -> Option<Result<(), String>> {
    match st.phase {
        Phase::First { stepped } => {
            if !stepped {
                advance(st, 1.0 / 60.0);
                st.phase = Phase::First { stepped: true };
            }
            match render(st) {
                Ok(Some(_)) => {
                    let _ = st.device.poll(wgpu::PollType::wait_indefinitely());
                    let _ = st.renderer.take_queue_writes();
                    say(format!("FIRST {:.1}", unix_ms()));
                    st.phase = Phase::Hold(Instant::now());
                    None
                }
                Ok(None) => None,
                Err(name) => Some(Err(format!("{name} before the first picture"))),
            }
        }
        Phase::Hold(t) => {
            if t.elapsed().as_secs_f64() < opts.hold {
                std::thread::sleep(Duration::from_millis(5));
            } else {
                say(format!("PLAY {:.1}", unix_ms()));
                st.phase = Phase::Play(Instant::now());
                st.stats = Stats::default();
                st.pacer = Pacer::new(opts.fifo);
                let _ = st.renderer.take_queue_writes();
            }
            None
        }
        Phase::Play(t0) => {
            let el = t0.elapsed().as_secs_f64();
            if el >= opts.seconds {
                return Some(finish(st, opts, el, stats_file));
            }
            let (dt, skipped) = match st.pacer.pace(el) {
                Pace::Wait(wait) => {
                    std::thread::sleep(Duration::from_secs_f64(wait.max(0.0)));
                    return None;
                }
                Pace::Step { dt, skipped } => (dt, skipped),
            };
            st.stats.skipped_vsync_frames += skipped;
            st.stats.attempts += 1;
            let tw = Instant::now();
            advance(st, dt);
            let shown = match render(st) {
                Ok(shown) => shown,
                Err(name) => return Some(Err(format!("{name} after {} presented pictures", st.stats.presented))),
            };
            st.stats.work_ms.push(tw.elapsed().as_secs_f64() * 1000.0);
            let q = st.renderer.take_queue_writes();
            st.stats.queue_bytes.push(q.bytes as f64);
            st.stats.queue_calls.push(q.calls as f64);
            if let Some(now) = shown {
                if let Some(l) = st.stats.last {
                    st.stats.intervals.push((now - l).as_secs_f64() * 1000.0);
                }
                st.stats.last = Some(now);
                st.stats.presented += 1;
            }
            if opts.fifo && (t0.elapsed().as_secs_f64() - (st.pacer.shown() - 1) as f64 / 60.0) * 1000.0 > 12.0 {
                st.stats.late_attempts += 1;
            }
            None
        }
    }
}

fn finish(st: &mut State, opts: &Opts, el: f64, stats_file: Option<&mut std::fs::File>) -> Result<(), String> {
    if st.stats.presented == 0 {
        return Err(format!("the playback phase presented no picture in {el:.3} s ({} failed acquisitions)", st.stats.failed_acquisitions));
    }
    let s = &mut st.stats;
    let widgets = st.ids.len();
    let mem = st.renderer.memory();
    let atlas = st.renderer.atlas_stats();
    let per_step = |v: f64| v * 1000.0 / s.steps.max(1.0);
    let phases = s.phases.map_or(String::new(), |p| {
        format!(
            "\"step_ms_by_phase_hand_built_widgets\":{{\"layout_and_build\":{:.3},\"reconcile\":{:.3},\"pose\":{:.3},\"advance_and_patch\":{:.3}}},",
            per_step(p[0]),
            per_step(p[1]),
            per_step(p[2]),
            per_step(p[3])
        )
    });
    let intervals = interval_summary(&mut s.intervals).map_or_else(
        || "null".to_owned(),
        |[p50, p95, p99, max]| format!("{{\"p50\":{p50:.2},\"p95\":{p95:.2},\"p99\":{p99:.2},\"max\":{max:.2}}}"),
    );
    let family = |k: usize| s.family[k].0 / s.family[k].1.max(1.0);
    let g = mem.gpu;
    let json = format!(
        concat!(
            "{{\"presenter\":\"scene-demo\",\"page\":\"{}\",\"workload_size\":\"{}x{}\",\"surface_size\":\"{}x{}\",\"resize_reconfigured\":{},\"scale\":{},\"theme\":\"{:?}\",\"present\":\"{}\",",
            "\"figures_every_frame\":{},\"widgets\":{},\"play_seconds\":{:.3},",
            "\"playback\":{{\"requested_h_per_s\":{},\"played_seconds\":{:.3},\"achieved_h_per_s\":{:.1}}},",
            "\"attempts\":{},\"presented\":{},\"presented_per_second\":{:.2},\"failed_acquisitions\":{},\"reconfigured\":{},\"recreated\":{},",
            "\"skipped_vsync_frames\":{},\"late_attempts_over_12ms\":{},",
            "\"present_interval_ms\":{},",
            "\"work_ms_per_attempt\":{{\"mean\":{:.3},\"p99\":{:.3}}},\"page_step_ms_per_attempt\":{{\"mean\":{:.3},\"p99\":{:.3}}},",
            "\"family_panel_step_ms_per_attempt\":{{\"mean\":{:.3},\"p99\":{:.3}}},{}",
            "\"patch_bytes_per_widget_step\":{{\"mean\":{:.0},\"p95\":{:.0},\"max\":{:.0}}},\"patch_bytes_per_attempt\":{{\"mean\":{:.0},\"p95\":{:.0}}},",
            "\"queue_write_bytes_per_attempt\":{{\"mean\":{:.0},\"p95\":{:.0}}},\"queue_write_calls_per_attempt\":{:.1},\"rebuilt_widget_steps\":{},\"instances\":{},",
            "\"atlas\":{{\"pages\":{},\"max_pages\":{},\"resident\":{},\"evictions\":{},\"refused\":{}}},",
            "\"patch_bytes_by_family\":{{\"table\":{:.0},\"chart\":{:.0},\"bars\":{:.0},\"heat\":{:.0},\"ring\":{:.0},\"overlay\":{:.0}}},",
            "\"gpu_bytes_tracked\":{{\"records\":{},\"order\":{},\"slots\":{},\"clips\":{},\"widget_table\":{},\"glyph_table\":{},\"art_table\":{},\"ramps\":{},\"uniforms\":{},",
            "\"glyph_atlas\":{},\"art_atlas\":{},\"backdrop\":{},\"live_blur\":{},\"tracked_total_partial\":{}}},",
            "\"cpu_bytes_tracked\":{{\"mirrors\":{},\"shadows\":{},\"tracked_total_partial\":{}}}}}"
        ),
        if opts.page.family { "family" } else { "demo" },
        opts.page.size.0,
        opts.page.size.1,
        st.size.0,
        st.size.1,
        s.resize_reconfigured,
        opts.page.scale,
        opts.page.mode,
        if opts.fifo { "fifo" } else { "immediate" },
        opts.page.figures_every_frame,
        widgets,
        el,
        opts.page.hours_per_second,
        st.pacer.played(),
        st.pacer.played() * opts.page.hours_per_second / el,
        s.attempts,
        s.presented,
        s.presented as f64 / el,
        s.failed_acquisitions,
        s.reconfigured,
        s.recreated,
        s.skipped_vsync_frames,
        s.late_attempts,
        intervals,
        mean(&s.work_ms),
        pct(&mut s.work_ms, 0.99),
        mean(&s.step_ms),
        pct(&mut s.step_ms, 0.99),
        mean(&s.panel_ms),
        pct(&mut s.panel_ms, 0.99),
        phases,
        mean(&s.widget_patch_bytes),
        pct(&mut s.widget_patch_bytes, 0.95),
        pct(&mut s.widget_patch_bytes, 1.0),
        mean(&s.frame_patch_bytes),
        pct(&mut s.frame_patch_bytes, 0.95),
        mean(&s.queue_bytes),
        pct(&mut s.queue_bytes, 0.95),
        mean(&s.queue_calls),
        s.rebuilt,
        st.renderer.instance_count(),
        atlas.pages,
        atlas.max_pages,
        atlas.resident,
        atlas.evictions,
        atlas.refused,
        family(0),
        family(1),
        family(2),
        family(3),
        family(4),
        family(5),
        g.records,
        g.order,
        g.slots,
        g.clips,
        g.widget_table,
        g.glyph_table,
        g.art_table,
        g.ramps,
        g.uniforms,
        g.glyph_atlas,
        g.art_atlas,
        g.backdrop,
        g.live_blur,
        g.tracked_total(),
        mem.cpu.mirrors,
        mem.cpu.shadows,
        mem.cpu.tracked_total(),
    );
    if let Some(f) = stats_file {
        let path = opts.stats.as_deref().unwrap_or_default();
        f.write_all(json.as_bytes()).and_then(|()| f.flush()).map_err(|e| format!("the stats could not be written to {path}: {e}"))?;
    }
    said(&format!("DONE {json}")).map_err(|e| format!("the final status line could not be written: {e}"))
}

fn fail(e: &str) -> ! {
    say(format!("FAILED {e}"));
    std::process::exit(1)
}

fn main() {
    let opts = parse();
    let stats_file = opts.stats.as_deref().map(|p| std::fs::File::create(p).unwrap_or_else(|e| fail(&format!("the stats file {p} cannot be written: {e}"))));
    let el = EventLoop::new().unwrap_or_else(|e| fail(&format!("no event loop: {e}")));
    let mut app = App { opts, state: None, outcome: None, stats_file };
    if let Err(e) = el.run_app(&mut app) {
        fail(&format!("the event loop stopped: {e}"));
    }
    match app.outcome {
        Some(Ok(())) => {}
        Some(Err(e)) => fail(&e),
        None => fail("the window closed before the run finished"),
    }
}

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use app_harness::Gpu;
use app_harness::dashboard::{Demo, SPEEDS};
use dashboard_engine::Clock;
use scene_render::{Renderer, RendererOptions, Target, WidgetId};
use scene_style::Mode;
use scene_text::TextSystem;
use timeline::Span;
use winit::application::ApplicationHandler;
use winit::event::{ElementState, KeyEvent, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

const USAGE: &str = "dashboard-demo RECORDING --cache DIR [--size WxH] [--scale S] [--theme light|dark] [--country TAG] \
[--at HOUR|--at-share F] [--speed H/S] [--shot OUT.png [--hours H,H,...|--shares F,F,...]] [--seconds N] [--stats FILE] [--read-cost STEPS] [--simulate FRAMES]";

#[derive(Clone, Copy, Debug, PartialEq)]
enum At {
    Hour(f64),
    Share(f64),
}

#[derive(Clone)]
struct Opts {
    recording: PathBuf,
    cache: PathBuf,
    size: (u32, u32),
    scale: f32,
    mode: Mode,
    country: Option<String>,
    at: Option<At>,
    speed: f64,
    shot: Option<PathBuf>,
    hours: Vec<At>,
    seconds: Option<f64>,
    stats: Option<PathBuf>,
    read_cost: Option<u32>,
    simulate: Option<u32>,
}

fn parse() -> Result<Opts, String> {
    let mut args = std::env::args().skip(1);
    let recording = args.next().filter(|a| !a.starts_with("--")).ok_or(USAGE)?;
    let mut o = Opts {
        recording: recording.into(),
        cache: PathBuf::new(),
        size: (1920, 1080),
        scale: 1.0,
        mode: Mode::Dark,
        country: None,
        at: None,
        speed: 24.0,
        shot: None,
        hours: Vec::new(),
        seconds: None,
        stats: None,
        read_cost: None,
        simulate: None,
    };
    while let Some(a) = args.next() {
        let mut v = || args.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--cache" => o.cache = v()?.into(),
            "--size" => {
                let s = v()?;
                let (w, h) = s.split_once('x').ok_or("--size takes WxH")?;
                o.size = (w.parse().map_err(|_| "width")?, h.parse().map_err(|_| "height")?);
            }
            "--scale" => o.scale = v()?.parse().map_err(|_| "--scale takes a number")?,
            "--theme" => o.mode = if v()? == "light" { Mode::Light } else { Mode::Dark },
            "--country" => o.country = Some(v()?),
            "--at" => o.at = Some(At::Hour(v()?.parse().map_err(|_| "--at takes an hour")?)),
            "--at-share" => o.at = Some(At::Share(share(&v()?).ok_or("--at-share takes a fraction from 0 to 1")?)),
            "--speed" => o.speed = speed(&v()?)?,
            "--shot" => o.shot = Some(v()?.into()),
            "--hours" => o.hours = v()?.split(',').map(|h| h.trim().parse::<f64>().map(At::Hour).map_err(|_| "--hours takes hours")).collect::<Result<_, _>>()?,
            "--shares" => o.hours = v()?.split(',').map(|h| share(h.trim()).map(At::Share).ok_or("--shares takes fractions from 0 to 1")).collect::<Result<_, _>>()?,
            "--seconds" => o.seconds = Some(v()?.parse().map_err(|_| "--seconds takes a number")?),
            "--stats" => o.stats = Some(v()?.into()),
            "--simulate" => o.simulate = Some(v()?.parse().map_err(|_| "--simulate takes a frame count")?),
            "--read-cost" => o.read_cost = Some(v()?.parse().map_err(|_| "--read-cost takes a step count")?),
            x => return Err(format!("unknown argument {x}\n{USAGE}")),
        }
    }
    if o.cache.as_os_str().is_empty() {
        return Err(USAGE.into());
    }
    for output in [Some(&o.cache), o.shot.as_ref(), o.stats.as_ref()].into_iter().flatten() {
        platform::refuse_overwriting(&o.recording, output).map_err(|e| e.to_string())?;
    }
    Ok(o)
}

fn speed(text: &str) -> Result<f64, String> {
    let speed = text.parse::<f64>().map_err(|_| "--speed takes hours per second")?;
    if speed < 0.0 {
        return Err(format!("--speed {text} is refused: playback only moves forward"));
    }
    Ok(speed)
}

fn share(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|f| (0.0..=1.0).contains(f))
}

fn hour_of(span: Span, at: At) -> f64 {
    match at {
        At::Hour(hour) => hour,
        At::Share(share) => f64::from(span.first()) + share * (f64::from(span.last()) - f64::from(span.first())),
    }
}

fn headless(opts: &Opts, out: &PathBuf) -> Result<(), String> {
    let gpu = Gpu::new()?;
    let text = std::sync::Arc::new(TextSystem::new());
    let mut demo = Demo::open(&opts.recording, &opts.cache, opts.size, opts.scale, opts.mode, opts.country.clone()).map_err(|e| e.to_string())?;
    let (mut off, ids) = demo.offscreen(&gpu, text.clone());
    let hours = if opts.hours.is_empty() { vec![opts.at.unwrap_or(At::Share(0.5))] } else { opts.hours.clone() };
    let shots: Vec<(i32, PathBuf)> = hours
        .iter()
        .map(|h| {
            let hour = hour_of(demo.span, *h).floor() as i32;
            let path = if hours.len() == 1 { out.clone() } else { out.with_file_name(format!("{}-{hour}.png", out.file_stem().and_then(|s| s.to_str()).unwrap_or("shot"))) };
            (hour, path)
        })
        .collect();
    for (_, path) in &shots {
        platform::refuse_overwriting(&opts.recording, path).map_err(|e| e.to_string())?;
    }
    for (i, (hour, path)) in shots.into_iter().enumerate() {
        let shot = demo.shot(&mut off, &ids, &gpu, &text, hour, i as u64 + 1);
        shot.write_png(&path).map_err(|e| e.to_string())?;
        println!("{} hour {hour} country {:?}", path.display(), demo.country);
    }
    Ok(())
}

fn simulate(opts: &Opts, frames: u32) -> Result<(), String> {
    let text = TextSystem::new();
    let mut demo = Demo::open(&opts.recording, &opts.cache, opts.size, opts.scale, opts.mode, opts.country.clone()).map_err(|e| e.to_string())?;
    let mut position = hour_of(demo.span, opts.at.unwrap_or(At::Share(0.0)));
    let dt = 1.0 / 60.0;
    let (mut cpu, mut worst, mut models, mut asked, mut bytes) = (0u64, 0u64, 0usize, 0usize, 0usize);
    let (mut model_ns, mut build_ns, mut read_ns, mut restamps) = (0u64, 0u64, 0u64, 0usize);
    let mut peak = 0u64;
    let first = demo.store.refreshes();
    for frame in 0..frames {
        position = (position + dt * opts.speed).min(f64::from(demo.span.last()));
        let clock = Clock { position, speed: opts.speed, frame_rate: 60.0, playing: true, generation: 1 };
        if frame % 30 == 0 {
            demo.refresh_progress();
        }
        let start = platform::meter::precise_thread_ns();
        let (a, _) = demo.read(&clock);
        let read = platform::meter::precise_thread_ns();
        let stats = demo.update(&clock, dt as f32, &text, |_, _| {});
        let spent = platform::meter::precise_thread_ns().saturating_sub(start);
        read_ns += read.saturating_sub(start);
        restamps += stats.restamps;
        cpu += spent;
        worst = worst.max(spent);
        models += stats.models;
        model_ns += stats.model_ns;
        build_ns += stats.build_ns;
        asked += a;
        bytes += stats.patch_bytes;
        peak = peak.max(platform::meter::memory().private);
    }
    let n = f64::from(frames.max(1));
    println!(
        "{{\"frames\":{frames},\"speed\":{},\"engineCpuMsPerFrame\":{:.4},\"worstFrameMs\":{:.3},\"readMsPerFrame\":{:.4},\"restampsPerFrame\":{:.3},\"modelMsPerFrame\":{:.4},\"layoutAndMarksMsPerFrame\":{:.4},\"requestsPerFrame\":{:.3},\"modelsPerFrame\":{:.3},\"refreshesPerFrame\":{:.3},\"patchBytesPerFrame\":{:.0},\"peakPrivateMiB\":{:.1}}}",
        opts.speed,
        cpu as f64 / 1e6 / n,
        worst as f64 / 1e6,
        read_ns as f64 / 1e6 / n,
        restamps as f64 / n,
        model_ns as f64 / 1e6 / n,
        build_ns as f64 / 1e6 / n,
        asked as f64 / n,
        models as f64 / n,
        (demo.store.refreshes() - first) as f64 / n,
        bytes as f64 / n,
        peak as f64 / 1_048_576.0
    );
    Ok(())
}

#[derive(Default)]
struct Meter {
    frames: u64,
    engine_cpu_ns: u64,
    requests: u64,
    models: u64,
    rebuilt: u64,
    patch_bytes: u64,
    peak_private: u64,
    started: Option<Instant>,
}

struct State {
    window: Arc<Window>,
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    renderer: Renderer,
    text: std::sync::Arc<TextSystem>,
    demo: Demo,
    ids: Vec<WidgetId>,
    size: (u32, u32),
    position: f64,
    speed: f64,
    playing: bool,
    generation: u64,
    last: Instant,
    meter: Meter,
}

struct App {
    opts: Opts,
    state: Option<State>,
    failed: Option<String>,
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.state.is_some() {
            return;
        }
        match self.start(el) {
            Ok(state) => {
                el.set_control_flow(ControlFlow::Poll);
                state.window.request_redraw();
                self.state = Some(state);
            }
            Err(e) => {
                self.failed = Some(e);
                el.exit();
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        let Some(st) = self.state.as_mut() else { return };
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::KeyboardInput { event: KeyEvent { logical_key, state: ElementState::Pressed, .. }, .. } => key(st, &logical_key, el),
            WindowEvent::RedrawRequested => {
                if frame(st, &self.opts) {
                    finish(st, &self.opts);
                    el.exit();
                    return;
                }
                st.window.request_redraw();
            }
            _ => {}
        }
    }
}

fn key(st: &mut State, key: &Key, el: &ActiveEventLoop) {
    let at = SPEEDS.iter().position(|s| (*s - st.speed).abs() < 1e-9).unwrap_or(2);
    match key {
        Key::Named(NamedKey::Space) => st.playing = !st.playing,
        Key::Named(NamedKey::ArrowUp) => st.speed = SPEEDS[(at + 1).min(SPEEDS.len() - 1)],
        Key::Named(NamedKey::ArrowDown) => st.speed = SPEEDS[at.saturating_sub(1)],
        Key::Named(NamedKey::ArrowRight) => seek(st, st.position + 720.0),
        Key::Named(NamedKey::ArrowLeft) => seek(st, st.position - 720.0),
        Key::Named(NamedKey::Home) => seek(st, f64::from(st.demo.span.first())),
        Key::Named(NamedKey::Escape) => el.exit(),
        _ => {}
    }
    st.window.set_title(&format!("dashboard-demo · {} h/s · {}", st.speed, if st.playing { "playing" } else { "paused" }));
}

fn seek(st: &mut State, to: f64) {
    st.position = to.clamp(f64::from(st.demo.span.first()), f64::from(st.demo.span.last()));
    st.generation += 1;
}

impl App {
    fn start(&self, el: &ActiveEventLoop) -> Result<State, String> {
        let (w, h) = self.opts.size;
        let attrs = Window::default_attributes().with_title("dashboard-demo").with_inner_size(winit::dpi::PhysicalSize::new(w, h));
        let window = Arc::new(el.create_window(attrs).map_err(|e| e.to_string())?);
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let surface = instance.create_surface(window.clone()).map_err(|e| e.to_string())?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
            apply_limit_buckets: false,
        }))
        .map_err(|e| e.to_string())?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).map_err(|e| e.to_string())?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().copied().find(|f| !f.is_srgb()).ok_or("no non-sRGB surface format")?;
        surface.configure(
            &device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: w,
                height: h,
                present_mode: wgpu::PresentMode::Fifo,
                desired_maximum_frame_latency: 2,
                alpha_mode: wgpu::CompositeAlphaMode::Auto,
                view_formats: vec![],
                color_space: Default::default(),
            },
        );
        let demo = Demo::open(&self.opts.recording, &self.opts.cache, self.opts.size, self.opts.scale, self.opts.mode, self.opts.country.clone()).map_err(|e| e.to_string())?;
        let text = std::sync::Arc::new(TextSystem::new());
        let mut renderer = Renderer::new(&device, format, RendererOptions::default(), text.clone()).map_err(|e| e.to_string())?;
        let look = demo.look();
        renderer.set_backdrop(look.backdrop);
        renderer.set_tier(look.tier);
        renderer.set_text_gamma(look.text_gamma.0, look.text_gamma.1);
        let ids = demo.slots.iter().map(|s| renderer.add_widget(*s).expect("a widget handle")).collect();
        let start = hour_of(demo.span, self.opts.at.unwrap_or(At::Share(0.0)));
        Ok(State {
            window,
            surface,
            device,
            queue,
            renderer,
            text,
            demo,
            ids,
            size: (w, h),
            position: start,
            speed: self.opts.speed,
            playing: true,
            generation: 1,
            last: Instant::now(),
            meter: Meter::default(),
        })
    }
}

fn frame(st: &mut State, opts: &Opts) -> bool {
    let now = Instant::now();
    let dt = (now - st.last).as_secs_f64().min(0.1);
    st.last = now;
    if st.playing {
        st.position = (st.position + dt * st.speed).min(f64::from(st.demo.span.last()));
    }
    let clock = Clock { position: st.position, speed: if st.playing { st.speed } else { 0.0 }, frame_rate: 60.0, playing: st.playing, generation: st.generation };
    if st.meter.frames % 30 == 0 {
        st.demo.refresh_progress();
    }
    st.renderer.set_clock(st.renderer.clock() + dt);
    let (renderer, ids, text) = (&mut st.renderer, &st.ids, &st.text);
    let (spent, asked, stats) = st.demo.timed_step(&clock, dt as f32, text, |i, p| renderer.apply(ids[i], &p).expect("a widget patch applies"));
    st.meter.engine_cpu_ns += spent;
    st.meter.frames += 1;
    st.meter.requests += asked as u64;
    st.meter.models += stats.models as u64;
    st.meter.rebuilt += stats.rebuilt as u64;
    st.meter.patch_bytes += stats.patch_bytes as u64;
    st.meter.peak_private = st.meter.peak_private.max(platform::meter::memory().private);
    st.meter.started.get_or_insert(now);
    if let Ok(texture) = match st.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(t) | wgpu::CurrentSurfaceTexture::Suboptimal(t) => Ok(t),
        other => Err(other),
    } {
        st.renderer.prepare(&st.device, &st.queue);
        let view = texture.texture.create_view(&Default::default());
        let mut encoder = st.device.create_command_encoder(&Default::default());
        st.renderer.render(&st.device, &st.queue, &mut encoder, &Target { view: &view, texture: None, size: st.size, backdrop: true });
        st.queue.submit([encoder.finish()]);
        st.window.pre_present_notify();
        st.queue.present(texture);
    }
    opts.seconds.is_some_and(|s| st.meter.started.is_some_and(|t| t.elapsed().as_secs_f64() >= s))
}

fn finish(st: &State, opts: &Opts) {
    let m = &st.meter;
    let frames = m.frames.max(1) as f64;
    let json = format!(
        "{{\"frames\":{},\"speed\":{},\"refreshesPerFrame\":{:.3},\"engineCpuMsPerFrame\":{:.4},\"requestsPerFrame\":{:.3},\"modelsPerFrame\":{:.3},\"rebuiltPerFrame\":{:.3},\"patchBytesPerFrame\":{:.0},\"privateMiB\":{:.1},\"peakPrivateMiB\":{:.1},\"widgets\":{}}}",
        m.frames,
        st.speed,
        st.demo.store.refreshes() as f64 / frames,
        m.engine_cpu_ns as f64 / 1e6 / frames,
        m.requests as f64 / frames,
        m.models as f64 / frames,
        m.rebuilt as f64 / frames,
        m.patch_bytes as f64 / frames,
        platform::meter::memory().private as f64 / 1_048_576.0,
        m.peak_private as f64 / 1_048_576.0,
        st.ids.len(),
    );
    if let Some(path) = &opts.stats {
        let _ = std::fs::write(path, &json);
    }
    println!("{json}");
}

fn main() {
    let opts = match parse() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if let Some(frames) = opts.simulate {
        if let Err(e) = simulate(&opts, frames) {
            eprintln!("dashboard-demo: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Some(steps) = opts.read_cost {
        match Demo::open(&opts.recording, &opts.cache, opts.size, opts.scale, opts.mode, opts.country.clone()) {
            Ok(mut demo) => {
                for c in demo.read_cost(steps) {
                    println!("{{\"dataset\":\"{}\",\"steps\":{},\"hourStepUs\":{:.3},\"hourChanges\":{},\"dayStepUs\":{:.3},\"dayChanges\":{},\"seekUs\":{:.3}}}", c.dataset, c.steps, c.hour_us, c.hour_changes, c.day_us, c.day_changes, c.seek_us);
                }
                println!("{{\"privateMiB\":{:.1}}}", platform::meter::memory().private as f64 / 1_048_576.0);
            }
            Err(e) => {
                eprintln!("dashboard-demo: {e}");
                std::process::exit(1);
            }
        }
        return;
    }
    if let Some(out) = opts.shot.clone() {
        if let Err(e) = headless(&opts, &out) {
            eprintln!("dashboard-demo: {e}");
            std::process::exit(1);
        }
        return;
    }
    let el = EventLoop::new().expect("event loop");
    let mut app = App { opts, state: None, failed: None };
    el.run_app(&mut app).expect("run");
    if let Some(e) = app.failed {
        eprintln!("dashboard-demo: {e}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::{At, hour_of, share, speed};

    #[test]
    fn the_position_arguments_differ_and_a_backward_speed_is_refused() {
        let span = timeline::Span::new(0, 4_319).unwrap();
        assert_eq!(hour_of(span, At::Hour(1.0)), 1.0, "--at 1 is hour 1, not the end of the branch");
        assert_eq!(hour_of(span, At::Hour(0.0)), 0.0);
        assert_eq!(hour_of(span, At::Share(1.0)), 4_319.0);
        assert_eq!(hour_of(span, At::Share(0.5)), 2_159.5);
        assert_eq!(share("1.5"), None, "a share outside 0 to 1 is refused");
        assert_eq!(speed("-60"), Err("--speed -60 is refused: playback only moves forward".to_owned()), "playback is forward-only");
        assert_eq!(speed("0"), Ok(0.0));
    }
}

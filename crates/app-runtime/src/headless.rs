pub mod draw;

use std::path::Path;
use std::sync::Arc;

use crate::script::{self, Step};
use crate::shell::{FrameInput, Gpu, Shell, Turn, Window};

const WAIT_FRAME: std::time::Duration = std::time::Duration::from_millis(16);

pub(crate) const NO_POPOUT_TO_SHOOT: &str = "No pop-out window is open to shoot";

pub struct Offscreen {
    pub texture: wgpu::Texture,
}

impl Offscreen {
    pub fn new(gpu: &Gpu, size: [u32; 2]) -> Self {
        let texture = gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("battleplan offscreen"),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        Self { texture }
    }

    pub fn shot(&self, gpu: &Gpu) -> Result<app_capture::Shot, String> {
        read(gpu, &self.texture)
    }
}

pub fn read(gpu: &Gpu, texture: &wgpu::Texture) -> Result<app_capture::Shot, String> {
    read_region(gpu, texture, [0, 0, texture.width(), texture.height()], None)
}

pub(crate) fn read_region(gpu: &Gpu, texture: &wgpu::Texture, clip: [u32; 4], mut staging: Option<&mut Option<(wgpu::Buffer, u64)>>) -> Result<app_capture::Shot, String> {
    let [x, y, width, height] = clip;
    if width == 0 || height == 0 || x.saturating_add(width) > texture.width() || y.saturating_add(height) > texture.height() {
        return Err(format!("readback {x},{y},{width},{height} is not inside {}x{}", texture.width(), texture.height()));
    }
    let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let needed = u64::from(stride) * u64::from(height);
    let mut temp = None;
    let slot = match staging.as_deref_mut() {
        Some(slot) => slot,
        None => &mut temp,
    };
    let (buffer, cap) = match slot.take() {
        Some((buffer, cap)) if cap >= needed => (buffer, cap),
        _ => (
            gpu.device().create_buffer(&wgpu::BufferDescriptor {
                label: Some("battleplan readback"),
                size: needed,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            needed,
        ),
    };
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("battleplan readback") });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    let _ = gpu.queue().submit([encoder.finish()]);
    let (sent, mapped) = std::sync::mpsc::channel();
    let slice = buffer.slice(..needed);
    slice.map_async(wgpu::MapMode::Read, move |result| drop(sent.send(result)));
    loop {
        match mapped.try_recv() {
            Ok(result) => {
                result.map_err(|error| error.to_string())?;
                break;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                gpu.device().poll(wgpu::PollType::wait_indefinitely()).map_err(|error| error.to_string())?;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return Err("readback map channel closed".to_owned()),
        }
    }
    let bgra = matches!(texture.format(), wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
    let shot = {
        let data = slice.get_mapped_range().map_err(|error| error.to_string())?;
        app_capture::Shot::from_padded_rows(width, height, stride as usize, bgra, &data)
    };
    buffer.unmap();
    *slot = Some((buffer, cap));
    Ok(shot)
}

pub(crate) fn read_premultiplied(gpu: &Gpu, texture: &wgpu::Texture, clip: crate::headless::draw::PixelClip) -> Result<Vec<u8>, String> {
    let (width, height) = (clip.width, clip.height);
    let stride = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = gpu.device().create_buffer(&wgpu::BufferDescriptor { label: Some("full-screen controls readback"), size: u64::from(stride * height), usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
    let mut encoder = gpu.device().create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("full-screen controls readback") });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo { texture, mip_level: 0, origin: wgpu::Origin3d { x: clip.x, y: clip.y, z: 0 }, aspect: wgpu::TextureAspect::All },
        wgpu::TexelCopyBufferInfo { buffer: &buffer, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None } },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    gpu.queue().submit([encoder.finish()]);
    let (sent, mapped) = std::sync::mpsc::channel();
    buffer.slice(..).map_async(wgpu::MapMode::Read, move |result| drop(sent.send(result)));
    gpu.device().poll(wgpu::PollType::wait_indefinitely()).map_err(|error| error.to_string())?;
    mapped.recv().map_err(|error| error.to_string())?.map_err(|error| error.to_string())?;
    let bgra = matches!(texture.format(), wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb);
    let mut out = Vec::with_capacity((width * height * 4) as usize);
    {
        let data = buffer.slice(..).get_mapped_range().map_err(|error| error.to_string())?;
        for row in data.chunks(stride as usize).take(height as usize) {
            for texel in row[..(width * 4) as usize].chunks_exact(4) {
                out.extend_from_slice(&if bgra { [texel[0], texel[1], texel[2], texel[3]] } else { [texel[2], texel[1], texel[0], texel[3]] });
            }
        }
    }
    buffer.unmap();
    Ok(out)
}

pub(crate) const PRESS_FRAMES: u32 = 8;

pub struct Run<'a> {
    pub woken: &'a Woken,
    pub script: &'a Path,
    pub shot: Option<&'a Path>,
    pub snapshot: Option<&'a Path>,
    pub size: [u32; 2],
    pub pixels_per_point: f32,
}

pub(crate) fn write_snapshot(shell: &Shell, path: &Path) -> Result<(), String> {
    shell.confine(path, false)?;
    output_snapshot(shell, path)
}

fn output_snapshot(shell: &Shell, path: &Path) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&crate::snapshot::snapshot(shell)).map_err(|error| error.to_string())?;
    crate::publish::publish(&shell.published, path, None, &crate::publish::never(), |out| out.write_all(text.as_bytes())).map(|warning| unconfirmed(path, warning)).map_err(|why| format!("{}: {why}", path.display()))
}

fn unconfirmed(path: &Path, warning: Option<String>) {
    if let Some(warning) = warning {
        eprintln!("battleplan: {}: {}: {warning}", crate::shell::UNCONFIRMED, path.display());
    }
}

pub(crate) fn write_shot(shell: &Shell, shot: &app_capture::Shot, path: &Path) -> Result<(), String> {
    shell.confine(path, false)?;
    output_shot(shell, shot, path)
}

fn output_shot(shell: &Shell, shot: &app_capture::Shot, path: &Path) -> Result<(), String> {
    crate::publish::publish(&shell.published, path, None, &crate::publish::never(), |out| shot.png_fast_into(out)).map(|warning| unconfirmed(path, warning)).map_err(|why| format!("{}: {why}", path.display()))
}

pub(crate) const POPOUT_SIZE: [u32; 2] = [640, 360];

pub struct Driver {
    pub target: Offscreen,
    pub window: Window,
    pub popout: Option<(app_state::Token, Offscreen)>,
    pub woken: Woken,
    pub instance: wgpu::Instance,
    pub pixels_per_point: f32,
    pub failing: u32,
    pub drawing: bool,
    pub clock_held: bool,
    drawn: bool,
    staging: Option<(wgpu::Buffer, u64)>,
}

impl Driver {
    pub fn new(shell: &Shell, size: [u32; 2], pixels_per_point: f32, woken: Woken, instance: wgpu::Instance) -> Self {
        let drawing = !std::env::var_os("BATTLEPLAN_HEADLESS_NO_DRAW").is_some_and(|v| !v.is_empty());
        Driver { target: Offscreen::new(shell.gpu(), size), window: Window { minimised: false, occluded: false, size }, popout: None, woken, instance, pixels_per_point, failing: 0, drawing, clock_held: false, drawn: false, staging: None }
    }

    pub fn resize(&mut self, shell: &Shell, size: [u32; 2]) {
        self.window.size = size;
        self.target = Offscreen::new(shell.gpu(), size);
        self.drawn = false;
    }

    fn install_gpu(&mut self, shell: &mut Shell, gpu: Gpu, pipeline_cache_bytes: Option<&[u8]>) -> Result<(), String> {
        let (old, prev_shared) = shell.replace_gpu(gpu, pipeline_cache_bytes)?;
        self.staging = None;
        self.target = Offscreen::new(shell.gpu(), self.window.size);
        self.drawn = false;
        if let Some((_, held)) = self.popout.as_mut() {
            *held = Offscreen::new(shell.gpu(), POPOUT_SIZE);
        }
        let old_instance = std::mem::replace(&mut self.instance, shell.gpu().instance().clone());
        shell.retire_gpu_async(old, Some(old_instance), prev_shared);
        Ok(())
    }

    pub fn turn(&mut self, shell: &mut Shell, dt: f64, app: &mut Vec<app_state::app::AppEvent>, events: &mut Vec<egui::Event>) -> Result<(), String> {
        let mut dt = dt;
        loop {
            let end = crate::input::turn_end(events);
            let input = FrameInput { dt, clock_held: self.clock_held, redraw: self.woken.take(), pixels_per_point: self.pixels_per_point, events: events.drain(..end).collect(), app: std::mem::take(app), focused: true };
            let turned = if self.failing > 0 {
                self.failing -= 1;
                shell.turn(input, &self.window, |_| None).0
            } else if !self.drawing {
                shell.turn_without_draw(input, &self.window).0
            } else {
                shell.turn_offscreen(input, &self.window, &self.target.texture).0
            };
            if turned == Turn::Drawn {
                self.drawn = true;
            }
            if turned == Turn::DeviceLost {
                let gpu = Gpu::open_after(shell.gpu())?;
                self.install_gpu(shell, gpu, None)?;
            } else if let Some((gpu, cache)) = shell.take_recycled_gpu() {
                self.install_gpu(shell, gpu, cache.as_deref())?;
            }
            for ask in shell.take_popout() {
                match ask {
                    app_state::map::PopOutEffect::Make { token } => {
                        self.popout = Some((token, Offscreen::new(shell.gpu(), POPOUT_SIZE)));
                        app.push(app_state::app::AppEvent::PopOut(app_state::map::PopOutEvent::Made { token }));
                    }
                    app_state::map::PopOutEffect::NextMonitor { token } => app.push(app_state::app::AppEvent::PopOut(app_state::map::PopOutEvent::NotMoved { token, why: crate::popout::ONE_MONITOR.into() })),
                    app_state::map::PopOutEffect::Drop { .. } => self.popout = None,
                }
            }
            if let Some((_, held)) = self.popout.as_ref() {
                let frame = crate::popout::PopOutFrame { size: POPOUT_SIZE, pixels_per_point: self.pixels_per_point, focused: false, visible: self.drawing, maximised: false, events: Vec::new() };
                if shell.popout_turn(frame, Some(&held.texture)).drawn {
                    shell.popout_drawn += 1;
                }
            }
            let main = shell.take_window_asks().into_iter().map(|ask| (crate::shell::FullScreen::Main, ask));
            let popout = shell.take_popout_window_asks().into_iter().map(|ask| (crate::shell::FullScreen::PopOut, ask));
            for (full, ask) in main.chain(popout) {
                if let crate::chrome::WindowAsk::FullScreen(on) = ask {
                    shell.set_full_screen(on.then_some(full));
                }
            }
            if !app.is_empty() {
                dt = 0.0;
                continue;
            }
            if events.is_empty() {
                return Ok(());
            }
            dt = 0.0;
        }
    }

    fn rest(&mut self, shell: &mut Shell, seconds: f64, app: &mut Vec<app_state::app::AppEvent>, events: &mut Vec<egui::Event>, reached: impl Fn(&Shell) -> bool) -> Result<bool, String> {
        let began = std::time::Instant::now();
        let mut last = began;
        while !reached(shell) {
            if (last - began).as_secs_f64() >= seconds {
                return Ok(false);
            }
            std::thread::sleep(WAIT_FRAME);
            let now = std::time::Instant::now();
            self.turn(shell, (now - last).as_secs_f64(), app, events)?;
            last = now;
        }
        Ok(true)
    }

    pub fn draw_once(&mut self, shell: &mut Shell, app: &mut Vec<app_state::app::AppEvent>, events: &mut Vec<egui::Event>) -> Result<(), String> {
        let was = self.drawing;
        self.drawing = true;
        self.woken.wake_now();
        let mut result = self.turn(shell, 0.0, app, events);
        if result.is_ok() && !self.drawn {
            self.woken.wake_now();
            result = self.turn(shell, 0.0, app, events);
        }
        self.drawing = was;
        result?;
        if !self.drawn {
            return Err("the offscreen target wasn't drawn after device replacement".to_owned());
        }
        Ok(())
    }

    pub fn shot(&mut self, shell: &Shell) -> Result<app_capture::Shot, String> {
        if !self.drawn {
            return Err("the offscreen target holds no drawn frame".to_owned());
        }
        let size = [self.target.texture.width(), self.target.texture.height()];
        read_region(shell.gpu(), &self.target.texture, [0, 0, size[0], size[1]], Some(&mut self.staging))
    }

    pub(crate) fn shot_region(&mut self, shell: &Shell, clip: [u32; 4]) -> Result<app_capture::Shot, String> {
        if !self.drawn {
            return Err("the offscreen target holds no drawn frame".to_owned());
        }
        read_region(shell.gpu(), &self.target.texture, clip, Some(&mut self.staging))
    }

    pub(crate) fn popout_shot(&self, shell: &Shell) -> Result<app_capture::Shot, String> {
        self.popout.as_ref().map(|(_, held)| held.shot(shell.gpu())).ok_or_else(|| NO_POPOUT_TO_SHOOT.to_owned())?
    }
}

pub fn run(mut shell: Shell, run: &Run<'_>, instance: &wgpu::Instance) -> Result<(), String> {
    shell.enable_trace();
    let text = std::fs::read_to_string(run.script).map_err(|error| format!("{}: {error}", run.script.display()))?;
    let steps = script::parse(&text)?;
    let mut driver = Driver::new(&shell, run.size, run.pixels_per_point, run.woken.clone(), instance.clone());
    let (mut app, mut events) = (Vec::new(), Vec::new());
    let mut pointer = egui::Pos2::ZERO;
    let mut measured = crate::measure::Session::default();
    measured.wake_with(driver.woken.clone());
    let peak = measured.peak();
    let play = || -> Result<(), String> {
    for step in steps {
        match script::shared(script::input(step)?, &mut shell, &mut app, &mut events, &mut pointer)? {
            Some(Step::Press(label)) => {
                let mut at = shell.find(&label);
                for _ in 0..PRESS_FRAMES {
                    driver.turn(&mut shell, 0.0, &mut app, &mut events)?;
                    let now = shell.find(&label);
                    if now.is_some() && now == at {
                        break;
                    }
                    at = now;
                }
                let at = shell.pressable(&label, at)?;
                events.extend(script::click(at, egui::PointerButton::Primary));
            }
            Some(Step::A11yClick(label)) => {
                let mut id = shell.find_node_id(&label);
                for _ in 0..PRESS_FRAMES {
                    if id.is_some() {
                        break;
                    }
                    driver.turn(&mut shell, 0.0, &mut app, &mut events)?;
                    id = shell.find_node_id(&label);
                }
                let target_node = id.ok_or_else(|| format!("Nothing in the accessibility tree is labelled “{label}”."))?;
                events.push(egui::Event::AccessKitActionRequest(egui::accesskit::ActionRequest {
                    action: egui::accesskit::Action::Click,
                    target_tree: egui::accesskit::TreeId::ROOT,
                    target_node,
                    data: None,
                }));
            }
            Some(Step::OsClick(label)) => return Err(format!("os-click “{label}” needs a window; the headless driver has none")),
            Some(Step::Timeout(turns)) => driver.failing = turns,
            Some(Step::Draw(on)) => {
                if on && !driver.drawing {
                    driver.woken.wake_now();
                }
                driver.drawing = on;
            }
            Some(Step::FullScreen(on)) => shell.set_full_screen(on.then_some(crate::shell::FullScreen::Main)),
            Some(Step::Until { label, frames }) => {
                let mut left = frames;
                while shell.find(&label).is_none() {
                    if left == 0 {
                        return Err(format!("“{label}” did not appear within {frames} frames."));
                    }
                    left -= 1;
                    app.push(app_state::app::AppEvent::Tick(0.0));
                    driver.turn(&mut shell, 1.0 / 60.0, &mut app, &mut events)?;
                }
            }
            Some(Step::RestUntil { label, seconds }) => {
                if !driver.rest(&mut shell, seconds, &mut app, &mut events, |shell| shell.find(&label).is_some())? {
                    return Err(format!("“{label}” did not appear within {seconds} seconds of rest."));
                }
            }
            Some(Step::UntilSnapshot { at, is, seconds }) => {
                if !driver.rest(&mut shell, seconds, &mut app, &mut events, |shell| crate::snapshot::snapshot(shell).pointer(&at) == Some(&is))? {
                    let now = crate::snapshot::snapshot(&shell).pointer(&at).cloned().unwrap_or_default();
                    return Err(format!("{at} is {now} after {seconds} seconds of rest, not {is}."));
                }
            }
            Some(Step::UntilMap { held, seen, seconds }) => {
                let began = std::time::Instant::now();
                let mut last = began;
                while !held.has(seen) {
                    if (last - began).as_secs_f64() > seconds {
                        return Err(format!("The map’s held {held:?} were not {seen:?} within {seconds} seconds."));
                    }
                    std::thread::sleep(WAIT_FRAME);
                    let now = std::time::Instant::now();
                    driver.turn(&mut shell, (now - last).as_secs_f64(), &mut app, &mut events)?;
                    last = now;
                }
            }
            Some(Step::Resize(size)) => driver.resize(&shell, size),
            Some(Step::Frames { count, dt }) => {
                for _ in 0..count {
                    driver.turn(&mut shell, dt, &mut app, &mut events)?;
                }
            }
            Some(Step::Wait(millis)) => {
                driver.rest(&mut shell, std::time::Duration::from_millis(millis).as_secs_f64(), &mut app, &mut events, |_| false)?;
            }
            Some(Step::Settle) => {
                driver.turn(&mut shell, 0.0, &mut app, &mut events)?;
                shell.settle();
                if let Some((gpu, cache)) = shell.wait_recycled_gpu() {
                    driver.install_gpu(&mut shell, gpu, cache.as_deref())?;
                }
                shell.wait_gpu_retire();
                content_reader_layers::disk_cache::flush_async();
                recording::release_scratch();
                recording::broadcast_workers(|| {
                    recording::release_scratch();
                    engine_heap::return_freed();
                });
                dashboard_engine::broadcast_workers(|| {
                    recording::release_scratch();
                    engine_heap::return_freed();
                });
                engine_heap::purge_all();
                driver.turn(&mut shell, 0.0, &mut app, &mut events)?;
                while shell.library_under_way() {
                    shell.settle();
                    driver.turn(&mut shell, 0.0, &mut app, &mut events)?;
                }
            }
            Some(Step::Hide) => driver.window.minimised = true,
            Some(Step::Unhide) => driver.window.minimised = false,
            Some(Step::PopoutLost) => {
                if let Some((token, _)) = driver.popout.as_ref() {
                    app.push(app_state::app::AppEvent::PopOut(app_state::map::PopOutEvent::Lost { token: *token, why: crate::map::POPOUT_STOPPED.into() }));
                }
            }
            Some(Step::Shot(path)) => {
                if !driver.drawing {
                    driver.draw_once(&mut shell, &mut app, &mut events)?;
                }
                write_shot(&shell, &driver.shot(&shell)?, &path)?;
            }
            Some(Step::PopoutShot(path)) => {
                if !driver.drawing {
                    driver.draw_once(&mut shell, &mut app, &mut events)?;
                }
                let shot = driver.popout_shot(&shell)?;
                write_shot(&shell, &shot, &path)?;
            }
            Some(step) => {
                let mut paced = |shell: &mut Shell, dt: f64, more: Vec<app_state::app::AppEvent>, more_events: Vec<egui::Event>| {
                    app.extend(more);
                    events.extend(more_events);
                    let turned = driver.turn(shell, dt, &mut app, &mut events);
                    crate::measure::sample_memory(&peak, shell);
                    turned
                };
                match step {
                    Step::Measure { name, beside } => measured.start(&shell, name, beside),
                    Step::Lap { name } => measured.lap(&shell, name),
                    Step::UntilPictured { name, seconds } => measured.until_pictured(&mut shell, &mut paced, name, seconds)?,
                    Step::Seeks { name, at, seconds, release_caches } => measured.seeks(&mut shell, &mut paced, name, &at, seconds, release_caches)?,
                    Step::Drag { name, sweeps, seconds } => measured.drag(&mut shell, &mut paced, name, &sweeps, seconds)?,
                    Step::Play { name, speeds, from, seconds, hover } => measured.play(&mut shell, &mut paced, name, &speeds, from, seconds, &hover)?,
                    Step::StartupReport { name } => measured.startup_report(&shell, name)?,
                    Step::ExportScrub { name, at, drag_steps, seconds, release_caches } => measured.export_scrub(&mut shell, &mut paced, name, &at, drag_steps, seconds, release_caches)?,
                    Step::Interactions { name, seconds } => measured.interactions(&mut shell, &mut paced, name, seconds)?,
                    Step::MapInteractions { name, seconds } => measured.map_interactions(&mut shell, &mut paced, name, seconds)?,
                    Step::Storm { name, seed, transitions, pages, mix, seconds } => measured.storm(&mut shell, &mut paced, name, seed, transitions, &pages, mix, seconds)?,
                    Step::Catalogue(path) => crate::measure::catalogue(&shell, &path)?,
                    Step::Surfaced { name, seconds } => measured.surfaced(&mut shell, &mut paced, name, seconds)?,
                    _ => {}
                }
            }
            None => {}
        }
        if shell.exiting() {
            break;
        }
    }
    if !app.is_empty() || !events.is_empty() {
        driver.turn(&mut shell, 0.0, &mut app, &mut events)?;
    }
    if run.shot.is_some() && !driver.drawing {
        driver.draw_once(&mut shell, &mut app, &mut events)?;
    }
    Ok(())
    };
    let played = play();
    let played = measured.print(&shell).and(played);
    let finished = shell.end(std::mem::take(&mut app), std::mem::take(&mut events));
    let shot = run.shot.map_or(Ok(()), |path| driver.shot(&shell).and_then(|shot| output_shot(&shell, &shot, path)));
    let snapshot = run.snapshot.map_or(Ok(()), |path| output_snapshot(&shell, path));
    shell.leave();
    let failures: Vec<String> = [played, finished, shot, snapshot].into_iter().filter_map(Result::err).collect();
    if failures.is_empty() { Ok(()) } else { Err(failures.join("; ")) }
}

#[derive(Clone, Default)]
pub struct Woken(Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>);

impl Woken {
    pub fn wake(&self) -> Arc<dyn Fn() + Send + Sync> {
        let woken = Arc::clone(&self.0);
        Arc::new(move || {
            *woken.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            woken.1.notify_one();
        })
    }

    pub(crate) fn wake_now(&self) {
        *self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = true;
        self.0.1.notify_one();
    }

    pub fn take(&self) -> bool {
        let mut held = self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        std::mem::replace(&mut *held, false)
    }

    pub fn wait(&self, within: std::time::Duration) -> bool {
        let held = self.0.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if *held {
            return true;
        }
        let (held, _) = self.0.1.wait_timeout_while(held, within, |woken| !*woken).unwrap_or_else(std::sync::PoisonError::into_inner);
        *held
    }
}

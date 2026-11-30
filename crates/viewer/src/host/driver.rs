
use super::{
    Lost,
    window::{Input, Inputs, Window},
};
use crate::{app, embed, renderer_host};
use eframe::{App as _, egui, egui_wgpu, wgpu};
use std::{
    sync::{Arc, Mutex, mpsc::RecvTimeoutError},
    time::{Duration, Instant},
};

pub(crate) fn map_device(window: Option<&Window>) -> Result<(egui_wgpu::RenderState, Option<wgpu::Surface<'static>>), String> {
    let instance = embed::instance();
    let surface = window.map(Window::take_surface).transpose()?;
    let gpu = embed::Gpu::new(&instance, surface.as_ref())?;
    let target_format = match &surface {
        Some(surface) => gpu.surface_format(surface)?,
        None => viewer_gpu::gpu_contract::OUTPUT_FORMAT,
    };
    Ok((gpu.render_state(target_format), surface))
}

struct Released<T>(Option<T>);

impl<T> std::ops::Deref for Released<T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.0.as_ref().expect("held until dropped")
    }
}

impl<T> std::ops::DerefMut for Released<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.0.as_mut().expect("held until dropped")
    }
}

impl<T> Drop for Released<T> {
    fn drop(&mut self) {
        let _held = shader_pipeline::gpu::device_lifecycle();
        self.0.take();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Transport {
    clock: Option<embed::Clock>,
    hours_per_second: f64,
    held: Vec<egui::Key>,
}

impl Default for Transport {
    fn default() -> Self {
        Self { clock: None, hours_per_second: 24.0, held: Vec::new() }
    }
}

fn fresh_press(held: &mut Vec<egui::Key>, key: egui::Key, pressed: bool) -> bool {
    let down = held.contains(&key);
    if !pressed {
        held.retain(|held| *held != key);
    } else if !down {
        held.push(key);
    }
    pressed && !down
}

impl Transport {
    fn position(clock: &embed::Clock, now: Instant) -> (i32, f64) {
        let elapsed = if clock.playing { now.saturating_duration_since(clock.at) } else { Duration::ZERO };
        advanced(clock.hour, clock.fraction, clock.hours_per_second, elapsed)
    }

    fn anchor(&mut self, head: Option<embed::Head>, playing: bool, now: Instant) {
        let (branch, hour, fraction, seek) = match (&self.clock, head) {
            (Some(clock), Some(head)) if clock.playing && !head.playing && head.branch == clock.branch => (head.branch, head.hour, head.fraction, clock.seek),
            (Some(clock), _) => {
                let (hour, fraction) = Self::position(clock, now);
                (clock.branch, hour, fraction, clock.seek)
            }
            (None, Some(head)) => (head.branch, head.hour, head.fraction, 0),
            (None, None) => return,
        };
        self.clock = Some(embed::Clock { branch, hour, fraction, at: now, playing, hours_per_second: self.hours_per_second, seek });
    }

    pub(crate) fn key(&mut self, event: &egui::Event, head: Option<embed::Head>, now: Instant) -> bool {
        let egui::Event::Key { key, pressed, modifiers, .. } = event else { return false };
        if !matches!(key, egui::Key::Space | egui::Key::PageUp | egui::Key::PageDown) {
            return false;
        }
        if !pressed {
            let held = self.held.contains(key);
            self.held.retain(|held| held != key);
            return held || modifiers.ctrl;
        }
        if !modifiers.ctrl {
            return false;
        }
        if fresh_press(&mut self.held, *key, true) {
            let playing = self.clock.is_some_and(|clock| clock.playing);
            match key {
                egui::Key::Space => self.anchor(head, !playing, now),
                egui::Key::PageUp => {
                    self.hours_per_second = (self.hours_per_second * 2.0).min(1440.0);
                    self.anchor(head, playing, now);
                }
                _ => {
                    self.hours_per_second = (self.hours_per_second / 2.0).max(0.25);
                    self.anchor(head, playing, now);
                }
            }
        }
        true
    }

    pub(crate) fn clock(&self) -> Option<&embed::Clock> {
        self.clock.as_ref()
    }

    fn release_keys(&mut self) {
        self.held.clear();
    }
}

fn advanced(hour: i32, fraction: f64, hours_per_second: f64, elapsed: Duration) -> (i32, f64) {
    let at = f64::from(hour) + fraction + elapsed.as_secs_f64() * hours_per_second;
    (at.floor() as i32, at.fract())
}

pub(crate) fn run(
    window: &Window,
    inputs: Inputs,
    lost: &Lost,
    setup: embed::Setup,
    failure: Arc<Mutex<Option<String>>>,
    transport: Option<Transport>,
) -> Result<(), String> {
    let _followed = viewer_runtime::display_refresh::follow(window.refresh_reader());
    let (state, surface) = map_device(Some(window))?;
    let state = Released(Some(state));
    let mut surface = Released(Some(renderer_host::WindowSurface::new(surface.ok_or("The map’s window gave no surface")?)));
    let wake = window.clone();
    let mut map = embed::Map::with_failure(state.clone(), setup, failure, move |delay| wake.repaint(delay));
    let repaint = map.context().clone();
    lost.watch(&state.device, move || repaint.request_repaint());
    window.attach(map.context());
    let mut transport = transport;
    let mut head = None;
    let mut due = Some(Instant::now());
    let mut limited = viewer_runtime::frame_limit::Grid::default();
    let mut focused = false;
    loop {
        let input = match due {
            Some(at) => match inputs.received.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(input) => Some(input),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            },
            None => match inputs.received.recv() {
                Ok(input) => Some(input),
                Err(_) => return Ok(()),
            },
        };
        let mut closed = false;
        for input in input.into_iter().chain(inputs.received.try_iter()) {
            match input {
                Input::Event(event) => {
                    if !transport.as_mut().is_some_and(|transport| transport.key(&event, head, Instant::now())) {
                        map.input(event);
                    }
                    due = Some(Instant::now());
                }
                Input::Focus(now) => {
                    focused = now;
                    if !now && let Some(transport) = &mut transport {
                        transport.release_keys();
                    }
                    due = Some(Instant::now());
                }
                Input::Resized => due = Some(Instant::now()),
                Input::Repaint(delay) => {
                    let at = Instant::now() + delay;
                    due = Some(due.map_or(at, |due| due.min(at)));
                }
                Input::Close => closed = true,
            }
        }
        if closed {
            return Ok(());
        }
        if due.is_none_or(|at| at > Instant::now()) {
            continue;
        }
        if lost.reason().is_some() {
            return Ok(());
        }
        let waiting = limited.until(Instant::now());
        if !waiting.is_zero() {
            due = Some(Instant::now() + waiting);
            continue;
        }
        limited.take(Instant::now());
        due = None;
        let (size, pixels_per_point) = window.metrics();
        let output = map.frame(embed::View {
            area: embed::Area { x: 0, y: 0, width: size[0], height: size[1] },
            pixels_per_point,
            focused,
            clock: transport.as_ref().and_then(Transport::clock),
        });
        head = output.head;
        if let Some(grab) = output.grab {
            window.capture(grab);
        }
        window.output(output.platform);
        if let Some(delay) = output.repaint {
            let at = Instant::now() + delay;
            due = Some(due.map_or(at, |due| due.min(at)));
        }
        let painting = Instant::now();
        let shown = window.shown() && size[0] > 0 && size[1] > 0;
        if shown {
            let mut encoder = state.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("map frame") });
            let user = map.prepare(&mut encoder, size);
            let painted = match surface.acquire(&state, state.surface_config, size)? {
                renderer_host::Acquire::Frame(frame) => {
                    map.render(&mut encoder, &frame.view);
                    state.queue.submit(user.into_iter().chain([encoder.finish()]));
                    frame.present(&state.queue)
                }
                skipped => {
                    state.queue.submit(user.into_iter().chain([encoder.finish()]));
                    if matches!(skipped, renderer_host::Acquire::Lost) {
                        drop(std::mem::replace(&mut surface, Released(None)));
                        surface = Released(Some(renderer_host::WindowSurface::new(window.renew_surface()?)));
                    }
                    let retry = Instant::now() + Duration::from_secs_f64(1.0 / viewer_runtime::display_refresh::rate());
                    due = Some(due.map_or(retry, |due| due.min(retry)));
                    renderer_host::Painted { acquire: 0.0, presented: false }
                }
            };
            crate::perf_log::frame_painted(painting.elapsed(), painted.acquire, painted.presented);
        }
        if output.close {
            return Ok(());
        }
    }
}

pub(crate) fn run_headless(
    size: [u32; 2],
    lost: &Lost,
    cancel: Arc<std::sync::atomic::AtomicBool>,
    make: impl FnOnce(&egui::Context, &egui_wgpu::RenderState) -> Result<app::Viewer, String>,
) -> Result<(), String> {
    let (state, _) = map_device(None)?;
    let state = Released(Some(state));
    renderer_host::bind(&state);
    let ctx = egui::Context::default();
    lost.watch(&state.device, || {});
    let mut viewer = make(&ctx, &state)?;
    let mut frame = eframe::Frame::_new_kittest();
    frame.wgpu_render_state = Some(state.clone());
    let started = Instant::now();
    let max_texture_side = state.device.limits().max_texture_dimension_2d as usize;
    let rect = egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(size[0] as f32, size[1] as f32),
    );
    loop {
        if cancel.load(std::sync::atomic::Ordering::Acquire) {
            viewer.cancel_video_export();
            return Ok(());
        }
        if let Some(reason) = lost.reason() {
            viewer.fail_video_export(reason.clone());
            return Err(reason);
        }
        let mut raw = egui::RawInput {
            screen_rect: Some(rect),
            max_texture_side: Some(max_texture_side),
            time: Some(started.elapsed().as_secs_f64()),
            focused: false,
            events: vec![egui::Event::PointerGone],
            ..Default::default()
        };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(1.0);
        viewport.inner_rect = Some(rect);
        viewport.focused = Some(false);
        viewer.raw_input_hook(&ctx, &mut raw);
        let output = ctx.run_ui(raw, |ui| {
            viewer.logic(ui.ctx(), &mut frame);
            viewer.ui(ui, &mut frame);
        });
        let close = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .is_some_and(|root| {
                root.commands
                    .iter()
                    .any(|command| matches!(command, egui::ViewportCommand::Close))
            });
        if close {
            return Ok(());
        }
        if viewer.video_export_idle() {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_transport_key_acts_once_until_it_is_released() {
        let mut held = Vec::new();
        assert!(fresh_press(&mut held, egui::Key::Space, true));
        assert!(!fresh_press(&mut held, egui::Key::Space, true), "the key's repeat does not toggle again");
        assert!(!fresh_press(&mut held, egui::Key::Space, false));
        assert!(fresh_press(&mut held, egui::Key::Space, true), "a new press after the release acts");
    }

    fn key(key: egui::Key, pressed: bool, ctrl: bool) -> egui::Event {
        let modifiers = if ctrl { egui::Modifiers::CTRL } else { egui::Modifiers::NONE };
        egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }
    }

    #[test]
    fn a_transport_key_released_after_its_modifier_acts_again_on_its_next_press() {
        let now = Instant::now();
        let head = Some(embed::Head { branch: 1, hour: 10, fraction: 0.0, playing: false });
        let mut transport = Transport::default();
        assert!(transport.key(&key(egui::Key::Space, true, true), head, now));
        assert!(transport.clock().is_some_and(|clock| clock.playing));
        transport.key(&key(egui::Key::Space, false, false), head, now);
        assert!(transport.key(&key(egui::Key::Space, true, true), head, now));
        assert!(transport.clock().is_some_and(|clock| !clock.playing), "the second Ctrl+Space pauses");
    }

    #[test]
    fn a_transport_that_ran_past_the_maps_end_takes_the_maps_head() {
        let at = Instant::now();
        let mut transport = Transport { clock: Some(embed::Clock { branch: 1, hour: 100, fraction: 0.0, at, playing: true, hours_per_second: 24.0, seek: 1 }), ..Transport::default() };
        let stopped = Some(embed::Head { branch: 1, hour: 110, fraction: 0.0, playing: false });
        transport.key(&key(egui::Key::Space, true, true), stopped, at + Duration::from_secs(10));
        assert_eq!(transport.clock().map(|clock| (clock.hour, clock.playing)), Some((110, false)), "paused where the map stopped, not at hour 340");
        transport.key(&key(egui::Key::Space, false, true), stopped, at + Duration::from_secs(10));
        let running = Some(embed::Head { branch: 1, hour: 110, fraction: 0.0, playing: true });
        transport.key(&key(egui::Key::Space, true, true), running, at + Duration::from_secs(11));
        assert_eq!(transport.clock().map(|clock| (clock.hour, clock.playing)), Some((110, true)));
    }

    #[test]
    fn the_standalone_clock_runs_on_from_its_anchor_at_its_speed() {
        assert_eq!(advanced(100, 0.5, 24.0, Duration::from_secs(2)), (148, 0.5), "two seconds at 24 hours a second");
        assert_eq!(advanced(100, 0.75, 0.5, Duration::from_millis(500)), (101, 0.0));
        assert_eq!(advanced(100, 0.25, 1440.0, Duration::ZERO), (100, 0.25), "an anchor stands where it was placed");
    }
}

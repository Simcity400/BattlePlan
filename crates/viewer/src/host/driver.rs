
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
    clock: playback_clock::Clock,
    advanced: Option<Instant>,
    down: Vec<(egui::Key, bool)>,
}

impl Default for Transport {
    fn default() -> Self {
        Self { clock: playback_clock::Clock::new(24.0).expect("24 hours a second can play"), advanced: None, down: Vec::new() }
    }
}

impl Transport {
    fn advance(&mut self, now: Instant) {
        if let Some(before) = self.advanced.replace(now) {
            self.clock.advance(now.saturating_duration_since(before).as_secs_f64());
        }
    }

    pub(crate) fn key(&mut self, event: &egui::Event, now: Instant) -> bool {
        let egui::Event::Key { key, pressed, modifiers, .. } = event else { return false };
        let owner = self.down.iter().position(|(held, _)| held == key).map(|at| self.down[at].1);
        if !pressed {
            self.down.retain(|(held, _)| held != key);
            return owner.unwrap_or(false);
        }
        if let Some(ours) = owner {
            return ours;
        }
        let ours = modifiers.ctrl && matches!(key, egui::Key::Space | egui::Key::PageUp | egui::Key::PageDown);
        self.down.push((*key, ours));
        if !ours {
            return false;
        }
        self.advance(now);
        let speed = self.clock.hours_per_second();
        match key {
            egui::Key::Space if self.clock.sample().is_some_and(|sample| sample.playing) => self.clock.pause(),
            egui::Key::Space => self.clock.play(),
            egui::Key::PageUp => drop(self.clock.set_speed((speed * 2.0).min(1440.0))),
            _ => drop(self.clock.set_speed((speed / 2.0).max(0.25))),
        }
        true
    }

    pub(crate) fn sample(&mut self, head: Option<embed::Head>, extent: Option<embed::Extent>, now: Instant) -> Result<Option<embed::Sample>, String> {
        if self.clock.sample().is_none()
            && let (Some(head), Some(extent)) = (head, extent)
        {
            self.clock.open(head.branch, extent, f64::from(head.hour) + head.fraction).map_err(|refused| refused.to_string())?;
        }
        self.advance(now);
        Ok(self.clock.sample())
    }

    fn release_keys(&mut self) {
        self.down.clear();
    }
}

#[derive(Debug, Default)]
struct Pacing {
    due: Option<Instant>,
    occluded: bool,
}

impl Pacing {
    fn native(&mut self, at: Instant) {
        self.occluded = false;
        self.due = Some(at);
    }

    fn asked(&mut self, at: Instant) {
        if !self.occluded {
            self.due = Some(self.due.map_or(at, |due| due.min(at)));
        }
    }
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
    if transport.is_some() {
        map.drive_privately();
    }
    let repaint = map.context().clone();
    lost.watch(&state.device, move || repaint.request_repaint());
    window.attach(map.context());
    let mut transport = transport;
    let (mut head, mut extent) = (None, None);
    let mut pacing = Pacing { due: Some(Instant::now()), occluded: false };
    let mut limited = viewer_runtime::frame_limit::Grid::default();
    let mut focused = false;
    loop {
        let input = match pacing.due {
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
                    if !transport.as_mut().is_some_and(|transport| transport.key(&event, Instant::now())) {
                        map.input(event);
                    }
                    pacing.native(Instant::now());
                }
                Input::Focus(now) => {
                    focused = now;
                    if !now && let Some(transport) = &mut transport {
                        transport.release_keys();
                    }
                    pacing.native(Instant::now());
                }
                Input::Resized | Input::Redraw => pacing.native(Instant::now()),
                Input::Repaint(delay) => pacing.asked(Instant::now() + delay),
                Input::Close => closed = true,
            }
        }
        if closed {
            return Ok(());
        }
        if pacing.due.is_none_or(|at| at > Instant::now()) {
            continue;
        }
        if lost.reason().is_some() {
            return Ok(());
        }
        let waiting = limited.until(Instant::now());
        if !waiting.is_zero() {
            pacing.due = Some(Instant::now() + waiting);
            continue;
        }
        limited.take(Instant::now());
        pacing.due = None;
        let (size, pixels_per_point) = window.metrics();
        let output = map.frame(embed::View {
            area: embed::Area { x: 0, y: 0, width: size[0], height: size[1] },
            pixels_per_point,
            focused,
            sample: match transport.as_mut() {
                Some(transport) => transport.sample(head, extent, Instant::now())?,
                None => None,
            },
            scrubbing: false,
            apart: false,
            reveal: 0.0,
            text: 1.0,
        });
        (head, extent) = (output.head, output.extent);
        if let Some(grab) = output.grab {
            window.capture(grab);
        }
        window.output(output.platform);
        if let Some(delay) = output.repaint {
            pacing.asked(Instant::now() + delay);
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
                    if matches!(skipped, renderer_host::Acquire::Occluded) {
                        (pacing.occluded, pacing.due) = (true, None);
                    } else {
                        pacing.asked(Instant::now() + Duration::from_secs_f64(1.0 / viewer_runtime::display_refresh::rate()));
                    }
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

    fn key(key: egui::Key, pressed: bool, repeat: bool, ctrl: bool) -> egui::Event {
        let modifiers = if ctrl { egui::Modifiers::CTRL } else { egui::Modifiers::NONE };
        egui::Event::Key { key, physical_key: None, pressed, repeat, modifiers }
    }

    #[test]
    fn a_key_belongs_to_whoever_took_it_down_until_it_is_released() {
        let now = crate::app::tests::origin();
        let head = Some(embed::Head { branch: 1, hour: 10, fraction: 0.0, playing: false });
        let mut transport = Transport::default();
        assert_eq!(transport.sample(head, Some(embed::Extent { first: 0, last: 20 }), now).unwrap().map(|sample| sample.playing), Some(false));
        let playing = |transport: &mut Transport| transport.sample(None, None, now).unwrap().is_some_and(|sample| sample.playing);
        assert!(transport.key(&key(egui::Key::Space, true, false, true), now));
        assert!(playing(&mut transport));
        assert!(transport.key(&key(egui::Key::Space, true, true, false), now), "a repeat after Ctrl was let go is still the transport's");
        assert!(playing(&mut transport), "and does not toggle again");
        assert!(transport.key(&key(egui::Key::Space, false, false, false), now), "so is its release");
        assert!(!transport.key(&key(egui::Key::Space, true, false, false), now), "a Space pressed without Ctrl is the map's");
        assert!(!transport.key(&key(egui::Key::Space, true, true, true), now), "and so is its repeat once Ctrl is down");
        assert!(!transport.key(&key(egui::Key::Space, false, false, true), now), "and its release");
        assert!(transport.key(&key(egui::Key::Space, true, false, true), now));
        assert!(!playing(&mut transport), "the next Ctrl+Space pauses");
    }

    #[test]
    fn an_occluded_window_waits_for_the_window_and_not_for_the_map() {
        let now = crate::app::tests::origin();
        let mut pacing = Pacing { due: None, occluded: true };
        pacing.asked(now);
        assert_eq!(pacing.due, None, "a playing map's repaint waits while the window is hidden");
        pacing.native(now + Duration::from_secs(1));
        assert_eq!((pacing.due, pacing.occluded), (Some(now + Duration::from_secs(1)), false), "a redraw or an unocclusion draws again");
        pacing.asked(now);
        assert_eq!(pacing.due, Some(now), "and the map's own repaints count again");
    }

    #[test]
    fn a_clock_that_cannot_open_is_reported() {
        let head = Some(embed::Head { branch: 1, hour: 11, fraction: 0.5, playing: false });
        let opened = Transport::default().sample(head, Some(embed::Extent { first: 0, last: 11 }), crate::app::tests::origin());
        assert_eq!(opened, Err("Position 11.5 is outside branch 1 (0..11)".to_owned()), "the refusal to open at 11.5 is reported, not dropped");
    }

    #[test]
    fn the_standalone_clock_stops_itself_at_the_end_of_the_branch() {
        let now = crate::app::tests::origin();
        let head = Some(embed::Head { branch: 1, hour: 10, fraction: 0.0, playing: false });
        let mut transport = Transport::default();
        transport.sample(head, Some(embed::Extent { first: 0, last: 11 }), now).unwrap();
        transport.key(&key(egui::Key::Space, true, false, true), now);
        transport.key(&key(egui::Key::Space, false, false, true), now);
        let stopped = transport.sample(None, None, now + Duration::from_secs(10)).unwrap().expect("an open clock");
        assert_eq!((stopped.position, stopped.playing), (11.0, false));
        transport.key(&key(egui::Key::Space, true, false, true), now + Duration::from_secs(11));
        assert_eq!(transport.sample(None, None, now + Duration::from_secs(11)).unwrap().map(|sample| (sample.position, sample.playing)), Some((11.0, false)), "a stopped clock at the end cannot play");
    }
}

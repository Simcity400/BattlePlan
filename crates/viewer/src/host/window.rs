
use eframe::{egui, wgpu};
use std::{
    io,
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};
use winit::{
    application::ApplicationHandler,
    dpi::{PhysicalPosition, PhysicalSize},
    event::{DeviceEvent, DeviceId, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    window::{CursorGrabMode, Window as Native, WindowId, WindowLevel},
};

#[derive(Debug, PartialEq)]
pub(crate) enum Input {
    Event(egui::Event),
    Focus(bool),
    Resized,
    Repaint(Duration),
    Close,
}

pub(crate) enum Request {
    Attach(egui::Context),
    Renew(mpsc::SyncSender<Result<wgpu::Surface<'static>, String>>),
    Output(Box<egui::PlatformOutput>),
    Grab(bool),
    Retire,
}

#[derive(Clone)]
pub struct Window {
    native: Arc<Native>,
    surface: Arc<Mutex<Option<Result<wgpu::Surface<'static>, String>>>>,
    proxy: EventLoopProxy<Request>,
    sender: mpsc::Sender<Input>,
}

pub struct Inputs {
    pub(crate) received: mpsc::Receiver<Input>,
}

impl Window {
    pub(crate) fn take_surface(&self) -> Result<wgpu::Surface<'static>, String> {
        self.surface
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
            .unwrap_or_else(|| Err("The map’s window gave its surface away already".into()))
    }

    pub(crate) fn metrics(&self) -> ([u32; 2], f32) {
        let size = self.native.inner_size();
        ([size.width, size.height], self.native.scale_factor() as f32)
    }

    pub(crate) fn shown(&self) -> bool {
        self.native.is_visible().unwrap_or(true) && !self.native.is_minimized().unwrap_or(false)
    }

    pub(crate) fn refresh_hz(&self) -> Option<u32> {
        refresh_reader(&self.native)()
    }

    pub(crate) fn refresh_reader(&self) -> impl Fn() -> Option<u32> + Send + Sync + 'static {
        refresh_reader(&self.native)
    }

    pub(crate) fn renew_surface(&self) -> Result<wgpu::Surface<'static>, String> {
        let (sent, renewed) = mpsc::sync_channel(1);
        self.proxy.send_event(Request::Renew(sent)).map_err(|_| "The map’s window closed".to_owned())?;
        renewed.recv().map_err(|_| "The map’s window closed".to_owned())?
    }

    pub(crate) fn repaint(&self, delay: Duration) {
        let _ = self.sender.send(Input::Repaint(delay));
    }

    pub(crate) fn attach(&self, ctx: &egui::Context) {
        let _ = self.proxy.send_event(Request::Attach(ctx.clone()));
    }

    pub(crate) fn output(&self, output: egui::PlatformOutput) {
        let _ = self.proxy.send_event(Request::Output(Box::new(output)));
    }

    pub(crate) fn capture(&self, captured: bool) {
        let _ = self.proxy.send_event(Request::Grab(captured));
    }

    pub fn destroy(&self) {
        let _ = self.proxy.send_event(Request::Retire);
    }
}

fn surface_of(native: &Arc<Native>) -> Result<wgpu::Surface<'static>, String> {
    crate::embed::instance()
        .create_surface(Arc::clone(native))
        .map_err(|error| format!("Couldn’t draw in the map’s window: {error}"))
}

fn refresh_reader(native: &Arc<Native>) -> impl Fn() -> Option<u32> + Send + Sync + 'static {
    let native = Arc::downgrade(native);
    move || {
        let millihertz = native.upgrade()?.current_monitor()?.refresh_rate_millihertz()?;
        Some(millihertz.saturating_add(500) / 1000).filter(|&hz| hz > 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Grab {
    Free,
    Warped,
    Locked,
}

fn centre(native: &Native) -> PhysicalPosition<f64> {
    let size = native.inner_size();
    PhysicalPosition::new(f64::from(size.width / 2), f64::from(size.height / 2))
}

fn warped_delta(at: PhysicalPosition<f64>, centre: PhysicalPosition<f64>) -> Option<egui::Vec2> {
    let delta = egui::vec2((at.x - centre.x) as f32, (at.y - centre.y) as f32);
    (delta != egui::Vec2::ZERO).then_some(delta)
}

struct Host<S> {
    title: String,
    size: [u32; 2],
    background: bool,
    start: Option<S>,
    proxy: EventLoopProxy<Request>,
    window: Option<Window>,
    state: Option<egui_winit::State>,
    grab: Grab,
    failed: Option<io::Error>,
}

impl<S> Host<S> {
    fn send(&self, input: Input) {
        if let Some(window) = &self.window {
            let _ = window.sender.send(input);
        }
    }

    fn grab(&mut self, wanted: bool) {
        let Some(window) = &self.window else { return };
        let native = &window.native;
        self.grab = if wanted {
            native.set_cursor_visible(false);
            if native.set_cursor_grab(CursorGrabMode::Confined).is_ok()
                && native.set_cursor_position(centre(native)).is_ok()
            {
                Grab::Warped
            } else {
                let _ = native.set_cursor_grab(CursorGrabMode::Locked);
                Grab::Locked
            }
        } else {
            let _ = native.set_cursor_grab(CursorGrabMode::None);
            native.set_cursor_visible(true);
            Grab::Free
        };
    }
}

impl<S: FnOnce(Window, Inputs)> ApplicationHandler<Request> for Host<S> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        let Some(start) = self.start.take() else { return };
        let mut attributes = Native::default_attributes()
            .with_title(self.title.clone())
            .with_inner_size(PhysicalSize::new(self.size[0].max(1), self.size[1].max(1)));
        if self.background {
            attributes = attributes.with_active(false).with_window_level(WindowLevel::AlwaysOnBottom);
        }
        let native = match event_loop.create_window(attributes) {
            Ok(native) => Arc::new(native),
            Err(error) => {
                self.failed = Some(io::Error::other(format!("Couldn’t open the map’s window: {error}")));
                event_loop.exit();
                return;
            }
        };
        let surface = surface_of(&native);
        let (sender, received) = mpsc::channel();
        let window = Window { native, surface: Arc::new(Mutex::new(Some(surface))), proxy: self.proxy.clone(), sender };
        self.window = Some(window.clone());
        start(window, Inputs { received });
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, request: Request) {
        match request {
            Request::Attach(ctx) => {
                if let Some(window) = &self.window {
                    let native = &window.native;
                    self.state = Some(egui_winit::State::new(
                        ctx,
                        egui::ViewportId::ROOT,
                        event_loop,
                        Some(native.scale_factor() as f32),
                        native.theme(),
                        None,
                    ));
                }
            }
            Request::Renew(sent) => {
                let surface = self.window.as_ref().map_or_else(
                    || Err("The map’s window closed".to_owned()),
                    |window| surface_of(&window.native),
                );
                let _ = sent.send(surface);
            }
            Request::Output(mut output) => {
                if self.grab != Grab::Free {
                    output.cursor_icon = egui::CursorIcon::None;
                }
                if let (Some(state), Some(window)) = (&mut self.state, &self.window) {
                    state.handle_platform_output(&window.native, *output);
                }
            }
            Request::Grab(wanted) => {
                if wanted != (self.grab != Grab::Free) {
                    self.grab(wanted);
                }
            }
            Request::Retire => {
                self.grab(false);
                self.state = None;
                self.window = None;
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, _event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else { return };
        match &event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => return self.send(Input::Close),
            WindowEvent::RedrawRequested => return self.send(Input::Repaint(Duration::ZERO)),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(_) => {
                self.send(Input::Resized);
            }
            WindowEvent::Focused(focused) => self.send(Input::Focus(*focused)),
            WindowEvent::CursorMoved { position, .. } if self.grab == Grab::Warped => {
                let middle = centre(&window.native);
                if let Some(delta) = warped_delta(*position, middle) {
                    self.send(Input::Event(egui::Event::MouseMoved(delta)));
                    let _ = window.native.set_cursor_position(middle);
                }
                return;
            }
            _ => {}
        }
        if let Some(state) = &mut self.state {
            let _ = state.on_window_event(&window.native, &event);
            let events = std::mem::take(&mut state.egui_input_mut().events);
            for event in events {
                self.send(Input::Event(event));
            }
        }
    }

    fn device_event(&mut self, _event_loop: &ActiveEventLoop, _device: DeviceId, event: DeviceEvent) {
        if self.grab == Grab::Locked
            && let DeviceEvent::MouseMotion { delta: (x, y) } = event
        {
            self.send(Input::Event(egui::Event::MouseMoved(egui::vec2(x as f32, y as f32))));
        }
    }
}

pub(crate) fn run(
    title: &str,
    size: [u32; 2],
    background: bool,
    start: impl FnOnce(Window, Inputs),
) -> io::Result<()> {
    let event_loop = EventLoop::<Request>::with_user_event()
        .build()
        .map_err(|error| io::Error::other(format!("Couldn’t start the map’s window: {error}")))?;
    let mut host = Host {
        title: title.to_owned(),
        size,
        background,
        start: Some(start),
        proxy: event_loop.create_proxy(),
        window: None,
        state: None,
        grab: Grab::Free,
        failed: None,
    };
    event_loop
        .run_app(&mut host)
        .map_err(|error| io::Error::other(format!("The map’s window stopped: {error}")))?;
    host.failed.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grabbed_pointer_moves_by_its_distance_from_the_centre_it_returns_to() {
        let middle = PhysicalPosition::new(400.0, 300.0);
        assert_eq!(warped_delta(PhysicalPosition::new(407.0, 296.0), middle), Some(egui::vec2(7.0, -4.0)));
        assert_eq!(warped_delta(middle, middle), None, "the warp back to the centre is not a movement");
    }
}

use crate::{
    host::AppEvent,
    kit::{self, Kit},
    model::Model,
    panel::{self, Area, Placement, Screen},
    view::{self, Out, Pictures},
};
use std::sync::Arc;
use winit::{
    dpi::{LogicalSize, PhysicalPosition, PhysicalSize},
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoopProxy},
    platform::windows::{IconExtWindows, WindowAttributesExtWindows},
    window::{Icon, Window, WindowLevel},
};

struct Gpu {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    renderer: egui_wgpu::Renderer,
    freed: Vec<egui::TextureId>,
}

impl Gpu {
    fn new(window: &Arc<Window>) -> Result<Self, String> {
        let open = |backends: wgpu::Backends| {
            let instance = wgpu::Instance::new(wgpu::InstanceDescriptor { backends, ..wgpu::InstanceDescriptor::new_without_display_handle() }.with_env());
            let surface = instance.create_surface(Arc::clone(window)).map_err(|error| format!("The panel couldn’t draw in its window: {error}"))?;
            Ok::<_, String>((instance, surface))
        };
        let ask = |instance: &wgpu::Instance, surface: &wgpu::Surface<'static>, fallback: bool| {
            pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::LowPower, force_fallback_adapter: fallback, compatible_surface: Some(surface), apply_limit_buckets: false }))
        };
        let direct = open(wgpu::Backends::DX12).ok().and_then(|(instance, surface)| Some((ask(&instance, &surface, true).or_else(|_| ask(&instance, &surface, false)).ok()?, surface)));
        let (adapter, surface) = match direct {
            Some(found) => found,
            None => {
                let (instance, surface) = open(wgpu::Backends::DX12 | wgpu::Backends::VULKAN)?;
                let adapter = ask(&instance, &surface, true).or_else(|_| ask(&instance, &surface, false)).map_err(|error| format!("No graphics adapter can draw the panel: {error}"))?;
                (adapter, surface)
            }
        };
        let descriptor = wgpu::DeviceDescriptor { label: Some("recorder panel"), required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()), ..Default::default() };
        let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).map_err(|error| format!("Couldn’t use the graphics device: {error}"))?;
        let format = egui_wgpu::preferred_framebuffer_format(&surface.get_capabilities(&adapter).formats).map_err(|error| format!("The panel couldn’t draw in its window: {error}"))?;
        let size = window.inner_size();
        let config = surface.get_default_config(&adapter, size.width.max(1), size.height.max(1)).ok_or("The graphics adapter can’t draw in this window.")?;
        let config = wgpu::SurfaceConfiguration { format, present_mode: wgpu::PresentMode::AutoNoVsync, desired_maximum_frame_latency: 1, view_formats: Vec::new(), ..config };
        surface.configure(&device, &config);
        let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        Ok(Self { surface, device, queue, config, renderer, freed: Vec::new() })
    }

    fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 || (size.width, size.height) == (self.config.width, self.config.height) {
            return;
        }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
    }

    fn paint(&mut self, window: &Window, ctx: &egui::Context, mut output: egui::FullOutput, background: egui::Color32) {
        for id in self.freed.drain(..) {
            self.renderer.free_texture(&id);
        }
        for (id, deltas) in output.textures_delta.set.drain() {
            for delta in deltas {
                self.renderer.update_texture(&self.device, &self.queue, id, &delta);
            }
        }
        self.freed.extend(output.textures_delta.free.drain());
        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(frame) | wgpu::CurrentSurfaceTexture::Suboptimal(frame) => frame,
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                window.request_redraw();
                return;
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                window.request_redraw();
                return;
            }
            _ => return,
        };
        let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: output.pixels_per_point };
        let mut encoder = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("recorder panel") });
        let extra = self.renderer.update_buffers(&self.device, &self.queue, &mut encoder, &primitives, &screen);
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let [r, g, b, a] = background.to_normalized_gamma_f32();
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("recorder panel"),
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
        self.queue.submit(extra.into_iter().chain([encoder.finish()]));
        window.pre_present_notify();
        self.queue.present(frame);
    }
}

pub struct PanelWindow {
    pub window: Arc<Window>,
    pub instance: u64,
    gpu: Gpu,
    ctx: egui::Context,
    state: egui_winit::State,
    kit: Kit,
    pictures: Pictures,
    height: f32,
}

pub fn screens(event_loop: &ActiveEventLoop) -> Vec<Screen> {
    let mut screens = Vec::new();
    for monitor in event_loop.primary_monitor().into_iter().chain(event_loop.available_monitors()) {
        let position = monitor.position();
        let size = monitor.size();
        let bounds = Area { x: position.x, y: position.y, width: size.width as i32, height: size.height as i32 };
        let screen = Screen { bounds, work: work_area(bounds).unwrap_or(bounds), scale: monitor.scale_factor() };
        if !screens.contains(&screen) {
            screens.push(screen);
        }
    }
    screens
}

fn work_area(bounds: Area) -> Option<Area> {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint},
    };
    let centre = POINT { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 };
    let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, rcMonitor: RECT::default(), rcWork: RECT::default(), dwFlags: 0 };
    // SAFETY: the structure is sized for the call, and the monitor handle comes straight from Windows.
    let found = unsafe { GetMonitorInfoW(MonitorFromPoint(centre, MONITOR_DEFAULTTONEAREST), &raw mut info) } != 0;
    let work = info.rcWork;
    found.then(|| Area { x: work.left, y: work.top, width: work.right - work.left, height: work.bottom - work.top })
}

impl PanelWindow {
    pub fn open(event_loop: &ActiveEventLoop, proxy: &EventLoopProxy<AppEvent>, instance: u64) -> Result<Self, String> {
        let settings = kit::read_settings();
        let attributes = Window::default_attributes()
            .with_title(app_update::recorder_name())
            .with_decorations(false)
            .with_resizable(false)
            .with_maximized(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            .with_visible(false)
            .with_active(true)
            .with_inner_size(LogicalSize::new(panel::width(kit::type_factor(&settings)), panel::OPENING_HEIGHT))
            .with_skip_taskbar(true)
            .with_undecorated_shadow(true)
            .with_window_icon(Icon::from_resource(1, None).ok());
        let window = Arc::new(event_loop.create_window(attributes).map_err(|error| format!("The panel’s window couldn’t be made: {error}"))?);
        let gpu = Gpu::new(&window)?;
        let ctx = egui::Context::default();
        ctx.set_fonts(kit::fonts());
        if scene_text::cjk_faces_ready().is_none() {
            let proxy = proxy.clone();
            let looking = std::thread::Builder::new().name("recorder-system-fonts".into()).spawn(move || {
                scene_text::cjk_faces();
                let _ = proxy.send_event(AppEvent::Fonts);
            });
            if let Err(error) = looking {
                eprintln!("The panel couldn’t look for system CJK fonts, so it keeps its own: {error}");
            }
        }
        let dark = window.theme().is_none_or(|theme| theme == winit::window::Theme::Dark);
        let kit = Kit::new(&kit::theme(&settings, kit::mode(&settings, dark)), kit::reduced(&settings), kit::type_factor(&settings));
        ctx.set_global_style(kit.style());
        let mut state = egui_winit::State::new(ctx.clone(), egui::ViewportId::ROOT, event_loop, Some(window.scale_factor() as f32), window.theme(), None);
        state.init_accesskit(event_loop, &window, proxy.clone());
        Ok(Self { window, instance, gpu, ctx, state, kit, pictures: Pictures::default(), height: panel::OPENING_HEIGHT as f32 })
    }

    pub fn refont(&self) {
        self.ctx.set_fonts(kit::fonts());
        self.window.request_redraw();
    }

    pub fn event(&mut self, event: &WindowEvent) -> bool {
        if let WindowEvent::Resized(size) = event {
            self.gpu.resize(*size);
        }
        let response = self.state.on_window_event(&self.window, event);
        if response.repaint && !matches!(event, WindowEvent::RedrawRequested) {
            self.window.request_redraw();
        }
        response.consumed
    }

    pub fn access(&mut self, event: egui_winit::accesskit_winit::WindowEvent) {
        use egui_winit::accesskit_winit::WindowEvent as Access;
        match event {
            Access::InitialTreeRequested => {
                self.ctx.enable_accesskit();
                self.window.request_redraw();
            }
            Access::ActionRequested(request) => {
                self.state.on_accesskit_action_request(request);
                self.window.request_redraw();
            }
            Access::AccessibilityDeactivated => self.ctx.disable_accesskit(),
        }
    }

    pub fn escape_pressed(&self) -> bool {
        self.ctx.input(|input| input.key_pressed(egui::Key::Escape))
    }

    pub fn acted(&self) -> bool {
        self.ctx.input(|input| input.pointer.any_pressed() || input.events.iter().any(|event| matches!(event, egui::Event::Key { pressed: true, .. })))
    }

    pub fn redraw(&mut self, model: &Model, now: u64) -> (Out, Option<f32>, Option<std::time::Duration>) {
        let raw = self.state.take_egui_input(&self.window);
        let kit = &self.kit;
        let pictures = &mut self.pictures;
        let mut out = Out::default();
        let mut used = self.height;
        let output = self.ctx.run_ui(raw, |ui| (out, used) = view::panel(ui, kit, model, now, pictures));
        let delay = output.viewport_output.get(&egui::ViewportId::ROOT).map(|viewport| viewport.repaint_delay);
        self.state.handle_platform_output(&self.window, output.platform_output.clone());
        let background = self.kit.background();
        self.gpu.paint(&self.window, &self.ctx, output, background);
        let resized = ((used - self.height).abs() >= 1.0).then(|| {
            self.height = used;
            used
        });
        (out, resized, delay)
    }

    pub fn place(&self, placement: Option<Placement>) {
        match placement {
            Some(placed) => {
                let _ = self.window.request_inner_size(PhysicalSize::new(placed.width, placed.height));
                self.window.set_outer_position(PhysicalPosition::new(placed.x, placed.y));
            }
            None => {
                let _ = self.window.request_inner_size(LogicalSize::new(self.width(), f64::from(self.height)));
            }
        }
    }

    pub fn height(&self) -> f64 {
        f64::from(self.height)
    }

    pub fn width(&self) -> f64 {
        panel::width(self.kit.type_factor)
    }

    pub fn show(&self, activate: bool) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOW, SW_SHOWNOACTIVATE};
        if activate {
            self.show_window(SW_SHOW);
            self.focus();
        } else {
            self.show_window(SW_SHOWNOACTIVATE);
        }
        self.window.request_redraw();
    }

    pub fn hide(&self) {
        self.show_window(windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE);
    }

    pub fn focus(&self) {
        if let Some(hwnd) = self.hwnd() {
            // SAFETY: the handle names this live window, owned by this thread.
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(hwnd) };
        }
    }

    pub fn visible(&self) -> bool {
        // SAFETY: the handle names this live window, owned by this thread.
        self.hwnd().is_some_and(|hwnd| unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindowVisible(hwnd) } != 0)
    }

    fn show_window(&self, how: windows_sys::Win32::UI::WindowsAndMessaging::SHOW_WINDOW_CMD) {
        if let Some(hwnd) = self.hwnd() {
            // SAFETY: the handle names this live window, owned by this thread.
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::ShowWindow(hwnd, how) };
        }
    }

    fn hwnd(&self) -> Option<windows_sys::Win32::Foundation::HWND> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        match self.window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as _),
            _ => None,
        }
    }
}

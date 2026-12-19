use std::sync::{Arc, Mutex, PoisonError};

use scene_render::Renderer;
use viewer::embed;

pub fn load_ramps(renderer: &mut Renderer, tokens: &scene_style::Tokens) {
    for kind in [scene_style::RampKind::Sequential, scene_style::RampKind::Diverging] {
        renderer.set_ramp(widget_core::paint::ramp_id(kind), tokens.ramp(kind));
    }
}

pub fn unstarted(error: &scene_render::OptionsError) -> String {
    eprintln!("battleplan: drawing couldn’t be set up: {error:?}");
    format!("Drawing couldn’t be set up: {error}.")
}

#[derive(Clone)]
pub struct Gpu {
    pub map: embed::Gpu,
    pub format: wgpu::TextureFormat,
    lost: Arc<Mutex<Option<String>>>,
}

impl Gpu {
    fn from_embed(map: embed::Gpu, surface: Option<&wgpu::Surface<'_>>, format: Option<wgpu::TextureFormat>) -> Result<Self, String> {
        let format = match (format, surface) {
            (Some(format), _) => format,
            (None, Some(surface)) => map.surface_format(surface)?,
            (None, None) => wgpu::TextureFormat::Bgra8Unorm,
        };
        let lost = Arc::new(Mutex::new(None));
        let held = Arc::clone(&lost);
        map.device.set_device_lost_callback(move |reason, message| {
            *held.lock().unwrap_or_else(PoisonError::into_inner) = Some(format!("{reason:?}: {message}"));
        });
        Ok(Self { map, format, lost })
    }

    pub fn new(instance: &wgpu::Instance, surface: Option<&wgpu::Surface<'_>>, format: Option<wgpu::TextureFormat>) -> Result<Self, String> {
        let map = embed::Gpu::new(instance, surface)?;
        Self::from_embed(map, surface, format)
    }

    pub fn open_headless() -> Result<Self, String> {
        let (map, _) = embed::Gpu::open_with(|_| Ok(None))?;
        Self::from_embed(map, None, None)
    }

    pub fn open_recycled(format: wgpu::TextureFormat) -> Result<Self, String> {
        let map = embed::Gpu::open_recycled()?;
        Self::from_embed(map, None, Some(format))
    }

    pub fn open_for_window(window: impl Into<wgpu::SurfaceTarget<'static>> + Clone) -> Result<(Self, wgpu::Surface<'static>), String> {
        let (map, surface) = embed::Gpu::open_with(|instance| {
            dashboard_base::stamps::span("window: surface", || {
                instance.create_surface(window.clone()).map(Some).map_err(|error| error.to_string())
            })
        })?;
        let surface = surface.ok_or_else(|| "No window surface was created.".to_owned())?;
        let gpu = Self::from_embed(map, Some(&surface), None)?;
        Ok((gpu, surface))
    }

    pub fn instance(&self) -> &wgpu::Instance {
        &self.map.instance
    }

    pub fn device(&self) -> &wgpu::Device {
        &self.map.device
    }

    pub fn queue(&self) -> &wgpu::Queue {
        &self.map.queue
    }

    pub fn lost(&self) -> Option<String> {
        self.lost.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub fn mark_lost(&self, why: &str) {
        *self.lost.lock().unwrap_or_else(PoisonError::into_inner) = Some(why.to_owned());
    }
}

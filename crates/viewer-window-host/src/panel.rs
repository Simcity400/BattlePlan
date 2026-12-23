use super::{Composition, GameWindowError, Tip, normalize_scale, refused_draws, surface_pixels};
use std::sync::Arc;
use viewer_native_gui::sprites::{IconTextures, Placed, SpritePass};

pub struct Panel {
    composition: Arc<Composition>,
    pass: SpritePass,
    arena: shader_pipeline::gpu::Arena,
    pixels: [u32; 2],
    lit: Option<(usize, bool, f32)>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PanelBytes {
    pub gpu: u64,
    pub cpu: u64,
}

fn renderer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    format: wgpu::TextureFormat,
    composition: &Composition,
) -> Result<SpritePass, GameWindowError> {
    let mut pass = SpritePass::new(device, queue, &composition.textures, &composition.lazy, format).map_err(|error| {
        GameWindowError::failed(format!("Could not prepare the game window's renderer: {error}"))
    })?;
    pass.set_layer(true);
    pass.warm(device, composition.effects.iter().cloned());
    Ok(pass)
}

impl Panel {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        composition: Arc<Composition>,
    ) -> Result<Self, GameWindowError> {
        let pass = renderer(device, queue, format, &composition)?;
        Ok(Self {
            composition,
            pass,
            arena: shader_pipeline::gpu::Arena::new(device),
            pixels: [0; 2],
            lit: None,
        })
    }

    pub fn replace(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        composition: Arc<Composition>,
    ) -> Result<(), GameWindowError> {
        if !composition.textures.same_pages(&self.composition.textures) {
            self.pass = renderer(device, queue, self.pass.format(), &composition)?;
        }
        self.composition = composition;
        self.lit = None;
        Ok(())
    }

    pub fn light(&mut self, lit: Option<(&str, bool, f32)>) {
        self.lit = lit.and_then(|(path, down, seconds)| Some((self.composition.lights.iter().position(|light| light.path == path)?, down, seconds)));
    }

    pub fn composition(&self) -> &Arc<Composition> {
        &self.composition
    }

    pub fn textures(&self) -> &IconTextures {
        &self.composition.textures
    }

    pub fn art(&self) -> (usize, u64) {
        let textures = &self.composition.textures;
        (textures.identity(), textures.resident_bytes())
    }

    pub fn pixels(&self, scale: f32) -> Result<[u32; 2], GameWindowError> {
        surface_pixels(self.composition.logical_size, scale)
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        scale: f32,
    ) -> Result<Vec<wgpu::CommandBuffer>, GameWindowError> {
        let scale = normalize_scale(scale);
        let pixels = surface_pixels(self.composition.logical_size, scale)?;
        self.pass.sync(device, queue);
        let lit = self.lit.map(|(at, down, seconds)| self.composition.lights[at].on(&self.composition.batch, down, seconds));
        self.pass.upload(device, queue, &self.arena, lit.as_ref().unwrap_or(&self.composition.batch), pixels, scale);
        self.pixels = pixels;
        let made = self.pass.bake_buffers();
        refused_draws(&self.pass)?;
        Ok(made)
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        origin: [i32; 2],
        clip: [u32; 4],
        target: [u32; 2],
    ) -> Result<(), GameWindowError> {
        self.pass
            .draw_placed(encoder, view, Placed { origin, size: self.pixels, clip, target })
            .map_err(|error| GameWindowError::failed(format!("Could not draw the game window: {error}")))
    }

    pub fn bytes(&self) -> PanelBytes {
        PanelBytes {
            gpu: self.pass.held_bytes(),
            cpu: self.composition.cpu_bytes() + self.pass.mirror_bytes(),
        }
    }
}

pub struct TipPanel {
    composition: Arc<Composition>,
    pass: SpritePass,
    arena: shader_pipeline::gpu::Arena,
    pixels: [u32; 2],
    pub failed: Option<String>,
}

impl TipPanel {
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        composition: Arc<Composition>,
    ) -> Result<Self, GameWindowError> {
        let pass = renderer(device, queue, format, &composition)?;
        Ok(Self {
            composition,
            pass,
            arena: shader_pipeline::gpu::Arena::new(device),
            pixels: [0; 2],
            failed: None,
        })
    }

    pub fn composition(&self) -> &Arc<Composition> {
        &self.composition
    }

    pub fn replace(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        composition: Arc<Composition>,
    ) -> Result<(), GameWindowError> {
        if !composition.textures.same_pages(&self.composition.textures) {
            self.pass = renderer(device, queue, self.pass.format(), &composition)?;
        }
        self.composition = composition;
        self.failed = None;
        Ok(())
    }

    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        tip: &Tip,
        scale: f32,
    ) -> Result<Vec<wgpu::CommandBuffer>, GameWindowError> {
        let scale = normalize_scale(scale);
        let pixels = surface_pixels(tip.size, scale)?;
        self.pass.sync(device, queue);
        self.pass.upload(device, queue, &self.arena, &tip.batch, pixels, scale);
        self.pixels = pixels;
        let made = self.pass.bake_buffers();
        refused_draws(&self.pass)?;
        Ok(made)
    }

    pub fn render(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        origin: [i32; 2],
        clip: [u32; 4],
        target: [u32; 2],
    ) -> Result<(), GameWindowError> {
        self.pass
            .draw_placed(encoder, view, Placed { origin, size: self.pixels, clip, target })
            .map_err(|error| GameWindowError::failed(format!("Could not draw the game window's tooltip: {error}")))
    }

    pub fn bytes(&self) -> PanelBytes {
        PanelBytes {
            gpu: self.pass.held_bytes(),
            cpu: self.pass.mirror_bytes(),
        }
    }
}

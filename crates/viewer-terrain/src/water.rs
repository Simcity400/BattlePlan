use viewer_gpu::gpu_contract::{SeaBed, Targets};
use wgpu;
use std::{cell::{Cell, RefCell}, io, sync::Arc};
use viewer_gpu::gpu_contract::DEPTH_FORMAT;

pub struct WaterPass {
    compiled: RefCell<Option<(String, Result<super::water_shader::Water, String>)>>,
    effect: RefCell<Arc<shader_pipeline::library::Effect>>,
    map: [u32; 2],
    samples: u32,
    format: wgpu::TextureFormat,
    copies: Cell<usize>,
    whole: Cell<bool>,
    whole_before: Cell<bool>,
}

impl WaterPass {
    pub fn new(
        effect: &Arc<shader_pipeline::library::Effect>,
        map: [u32; 2],
        samples: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        Self {
            compiled: RefCell::new(None),
            effect: RefCell::new(effect.clone()),
            map,
            samples,
            format,
            copies: Cell::new(0),
            whole: Cell::new(false),
            whole_before: Cell::new(false),
        }
    }
    pub fn shows_snow_mud(&self) -> bool {
        self.compiled
            .borrow()
            .as_ref()
            .is_some_and(|(_, water)| water.as_ref().is_ok_and(|water| water.reads_snow_mud))
    }

    pub fn sea_bed(&self, device: &wgpu::Device, high: bool, refractions: bool) -> SeaBed {
        self.compile(device, super::water_shader::technique(high, refractions));
        self.compiled
            .borrow()
            .as_ref()
            .and_then(|(_, water)| water.as_ref().ok())
            .map_or(SeaBed::Half, |water| water.sea_bed.0)
    }

    pub fn texel_reads(&self, visit: &mut dyn FnMut(&str)) {
        if let Some((_, Ok(water))) = &*self.compiled.borrow()
            && let Some(reads) = &water.texel_reads
        {
            visit(reads);
        }
    }

    pub fn sea_bed_refusal(&self) -> Option<String> {
        self.compiled
            .borrow()
            .as_ref()
            .and_then(|(_, water)| water.as_ref().ok())
            .and_then(|water| water.sea_bed.1.clone())
    }

    pub fn begin_frame(&self) {
        self.whole_before.set(self.whole.take());
        self.copies.set(0);
    }

    pub fn end_frame(&self, copies: usize) -> bool {
        self.whole.set(copies != 0 && self.copies.get() == copies);
        self.whole.get()
    }

    pub fn drawn(&self, high: bool, refractions: bool) -> Option<Arc<shader_pipeline::library::Effect>> {
        let compiled = self.compiled.borrow();
        let (technique, water) = compiled.as_ref().filter(|_| self.whole_before.get())?;
        (technique == super::water_shader::technique(high, refractions))
            .then(|| water.as_ref().ok().map(|water| Arc::clone(&water.effect)))
            .flatten()
    }

    pub fn warm(&self, device: &wgpu::Device, high: bool, refractions: bool) {
        self.compile(device, super::water_shader::technique(high, refractions));
    }

    fn compile(&self, device: &wgpu::Device, technique: &'static str) {
        let mut compiled = self.compiled.borrow_mut();
        if compiled.as_ref().is_none_or(|(name, _)| name != technique) {
            self.copies.set(0);
            self.whole.set(false);
            self.whole_before.set(false);
            *compiled = Some((
                technique.into(),
                super::water_shader::Water::new(
                    device,
                    &self.effect.borrow(),
                    self.map,
                    self.samples,
                    self.format,
                    DEPTH_FORMAT,
                    technique,
                )
                .map_err(|error| error.to_string()),
            ));
        }
    }

    pub fn draw(
        &self,
        arena: &shader_pipeline::gpu::Arena,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        inputs: super::water_shader::Inputs<'_>,
        high: bool,
        refractions: bool,
    ) -> io::Result<()> {
        let technique = super::water_shader::technique(high, refractions);
        loop {
            self.compile(arena.device(), technique);
            let drawn = self.draw_compiled(arena, encoder, targets, inputs);
            let Err(error) = &drawn else {
                return drawn;
            };
            let next = self
                .compiled
                .borrow()
                .as_ref()
                .and_then(|(_, water)| water.as_ref().ok()?.effect.fall_back(&error.to_string()));
            let Some(next) = next else {
                return drawn;
            };
            self.effect.replace(next);
            self.compiled.replace(None);
        }
    }

    fn draw_compiled(
        &self,
        arena: &shader_pipeline::gpu::Arena,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        inputs: super::water_shader::Inputs<'_>,
    ) -> io::Result<()> {
        let compiled = self.compiled.borrow();
        let drawn = viewer_gpu::gpu_contract::compiled(
            &compiled.as_ref().expect("compiled above").1,
        )
        .and_then(|water| water.draw(arena, encoder, targets, inputs));
        self.copies.set(self.copies.get() + usize::from(drawn.is_ok()));
        drawn
    }
}

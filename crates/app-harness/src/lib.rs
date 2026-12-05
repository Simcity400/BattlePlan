pub mod breakdown_page;
pub mod capture;
pub mod card_page;
pub mod dashboard;
pub mod family_charts;
pub mod family_page;
pub mod flow_page;
pub mod meter_page;
pub mod heat_page;
pub mod table_page;
pub mod timeline_page;
pub mod page;
pub mod present;

use scene_marks::{Build, Fades, Scene};
use scene_render::{BackdropSpec, GlassTier, Placement, Renderer, RendererOptions, Target, WidgetId};
use scene_text::TextSystem;
use std::path::Path;
use std::sync::Arc;

pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

pub struct Gpu {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter: wgpu::AdapterInfo,
}

impl Gpu {
    pub fn new() -> Result<Self, String> {
        Self::with_limits(wgpu::Limits::default())
    }

    pub fn with_limits(limits: wgpu::Limits) -> Result<Self, String> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))
        .map_err(|e| format!("no GPU adapter: {e}"))?;
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor { required_limits: limits, ..Default::default() }))
            .map_err(|e| format!("no GPU device on {}: {e}", info.name))?;
        Ok(Gpu { device, queue, adapter: info })
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Difference {
    pub max: u8,
    pub mean: f64,
    pub over: f64,
}

impl Shot {
    pub fn write_png(&self, path: &Path) -> std::io::Result<()> {
        self.png_into(std::fs::File::create(path)?)
    }

    pub fn png_into<W: std::io::Write>(&self, out: W) -> std::io::Result<()> {
        use std::io::Write;
        let mut f = std::io::BufWriter::new(out);
        let mut e = png::Encoder::new(&mut f, self.width, self.height);
        e.set_color(png::ColorType::Rgba);
        e.set_depth(png::BitDepth::Eight);
        let mut w = e.write_header().map_err(std::io::Error::other)?;
        w.write_image_data(&self.rgba).map_err(std::io::Error::other)?;
        w.finish().map_err(std::io::Error::other)?;
        f.flush()
    }

    pub fn read_png(path: &Path) -> std::io::Result<Shot> {
        let d = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
        let mut r = d.read_info().map_err(std::io::Error::other)?;
        let mut buf = vec![0; r.output_buffer_size().unwrap_or(0)];
        let info = r.next_frame(&mut buf).map_err(std::io::Error::other)?;
        buf.truncate(info.buffer_size());
        if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
            return Err(std::io::Error::other("golden is not 8-bit RGBA"));
        }
        Ok(Shot { width: info.width, height: info.height, rgba: buf })
    }

    pub fn compare(&self, other: &Shot, threshold: u8) -> Option<Difference> {
        if (self.width, self.height) != (other.width, other.height) {
            return None;
        }
        let mut max = 0u8;
        let mut sum = 0u64;
        let mut over = 0u64;
        for (a, b) in self.rgba.chunks_exact(4).zip(other.rgba.chunks_exact(4)) {
            let d = (0..4).map(|i| a[i].abs_diff(b[i])).max().unwrap_or(0);
            max = max.max(d);
            sum += u64::from(d);
            if d > threshold {
                over += 1;
            }
        }
        let n = (self.width * self.height).max(1) as f64;
        Some(Difference { max, mean: sum as f64 / n, over: over as f64 / n })
    }

    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Result<Shot, String> {
        let inside = |at: u32, len: u32, max: u32| len > 0 && at.checked_add(len).is_some_and(|end| end <= max);
        if !inside(x, w, self.width) || !inside(y, h, self.height) {
            return Err(format!("crop {x},{y},{w},{h} is not inside the {}x{} picture", self.width, self.height));
        }
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in y..y + h {
            let a = ((row * self.width + x) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[a..a + (w * 4) as usize]);
        }
        Ok(Shot { width: w, height: h, rgba })
    }
}

pub struct Offscreen {
    pub renderer: Renderer,
    texture: wgpu::Texture,
    readback: wgpu::Buffer,
    size: (u32, u32),
}

impl Offscreen {
    pub fn new(gpu: &Gpu, size: (u32, u32), options: RendererOptions, text: Arc<TextSystem>) -> Self {
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("harness target"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let stride = (size.0 * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("harness readback"),
            size: u64::from(stride * size.1),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let renderer = Renderer::new(&gpu.device, FORMAT, options, text).expect("renderer options the device supports");
        Offscreen { renderer, texture, readback, size }
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn draw(&mut self, gpu: &Gpu) -> wgpu::SubmissionIndex {
        self.renderer.prepare(&gpu.device, &gpu.queue);
        let view = self.texture.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let target = Target { view: &view, texture: Some(&self.texture), size: self.size, backdrop: true };
        self.renderer.render(&gpu.device, &gpu.queue, &mut encoder, &target);
        gpu.queue.submit([encoder.finish()])
    }

    pub fn shot(&mut self, gpu: &Gpu) -> Shot {
        self.draw(gpu);
        let (w, h) = self.size;
        let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            self.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.readback,
                layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(stride), rows_per_image: None },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        gpu.queue.submit([encoder.finish()]);
        let slice = self.readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        gpu.device.poll(wgpu::PollType::wait_indefinitely()).expect("GPU poll");
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        {
            let data = slice.get_mapped_range().expect("mapped readback");
            for row in 0..h {
                let a = (row * stride) as usize;
                rgba.extend_from_slice(&data[a..a + (w * 4) as usize]);
            }
        }
        self.readback.unmap();
        for p in rgba.chunks_exact_mut(4) {
            p[3] = 255;
        }
        Shot { width: w, height: h, rgba }
    }
}

pub struct Look {
    pub backdrop: BackdropSpec,
    pub tier: GlassTier,
    pub text_gamma: (f32, f32),
    pub glass: scene_style::LiquidGlass,
}

impl Look {
    pub fn dress(&self, renderer: &mut Renderer) {
        renderer.set_backdrop(self.backdrop.clone());
        renderer.set_tier(self.tier);
        renderer.set_text_gamma(self.text_gamma.0, self.text_gamma.1);
        renderer.set_faces(&self.glass);
    }
}

pub fn render_scenes(gpu: &Gpu, text: &Arc<TextSystem>, size: (u32, u32), look: &Look, ramps: &[(scene_marks::RampId, &scene_style::Ramp)], scenes: Vec<(Placement, Build)>) -> Shot {
    let mut off = Offscreen::new(gpu, size, RendererOptions::default(), text.clone());
    look.dress(&mut off.renderer);
    for (id, ramp) in ramps {
        off.renderer.set_ramp(*id, ramp);
    }
    let mut held: Vec<(WidgetId, Scene)> = Vec::new();
    for (placement, build) in scenes {
        let id = off.renderer.add_widget(placement).expect("a widget handle");
        let mut scene = Scene::new();
        scene.reconcile(build, Fades::NONE);
        off.renderer.apply(id, &scene.patch()).expect("the scene patch applies");
        held.push((id, scene));
    }
    off.shot(gpu)
}

pub fn golden(name: &str, shot: &Shot) {
    let root = std::env::var_os("CARGO_MANIFEST_DIR").expect("cargo sets CARGO_MANIFEST_DIR when it runs a test");
    let path = Path::new(&root).join("goldens").join(format!("{name}.png"));
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        shot.write_png(&path).expect("write golden");
        return;
    }
    let want = Shot::read_png(&path).unwrap_or_else(|e| panic!("{}: {e}; run with BATTLEPLAN_BLESS=1 to create it", path.display()));
    let d = shot.compare(&want, 8).expect("golden has the same size");
    if d.over > 0.005 || d.mean > 0.6 {
        let failed = std::env::temp_dir().join(format!("{name}.actual.png"));
        shot.write_png(&failed).expect("write actual");
        panic!("{name} differs from its golden: {d:?}; actual written to {}", failed.display());
    }
}

pub trait Page {
    fn look(&self) -> Look;
    fn ramps(&self) -> Vec<(scene_marks::RampId, &scene_style::Ramp)>;
    fn flags(&self) -> Vec<(scene_marks::ArtId, u32, u32, Vec<u8>)>;
    fn placements(&self) -> Vec<Placement>;
    fn step(&mut self, dt: f64, text: &TextSystem, out: &mut dyn FnMut(usize, &Placement, scene_marks::Patch)) -> page::StepStats;
    fn seek(&mut self, _hours: f64) {}
}

impl Page for page::DemoPage {
    fn look(&self) -> Look {
        page::DemoPage::look(self)
    }
    fn ramps(&self) -> Vec<(scene_marks::RampId, &scene_style::Ramp)> {
        page::DemoPage::ramps(self).to_vec()
    }
    fn flags(&self) -> Vec<(scene_marks::ArtId, u32, u32, Vec<u8>)> {
        let mut all = page::DemoPage::flags(self);
        all.extend(family_page::flags(&self.styles, &self.tokens));
        all
    }
    fn placements(&self) -> Vec<Placement> {
        self.widgets.iter().map(|w| w.placement).collect()
    }
    fn step(&mut self, dt: f64, text: &TextSystem, out: &mut dyn FnMut(usize, &Placement, scene_marks::Patch)) -> page::StepStats {
        page::DemoPage::step(self, dt, text, out)
    }
}

impl Page for family_page::FamilyPage {
    fn look(&self) -> Look {
        family_page::FamilyPage::look(self)
    }
    fn ramps(&self) -> Vec<(scene_marks::RampId, &scene_style::Ramp)> {
        family_page::FamilyPage::ramps(self).to_vec()
    }
    fn flags(&self) -> Vec<(scene_marks::ArtId, u32, u32, Vec<u8>)> {
        family_page::FamilyPage::flags(self)
    }
    fn placements(&self) -> Vec<Placement> {
        self.widgets.iter().map(|(p, _)| *p).collect()
    }
    fn step(&mut self, dt: f64, text: &TextSystem, out: &mut dyn FnMut(usize, &Placement, scene_marks::Patch)) -> page::StepStats {
        family_page::FamilyPage::step(self, dt, text, out)
    }
    fn seek(&mut self, hours: f64) {
        self.hour += hours;
    }
}

pub fn ctx_revision(mode: scene_style::Mode, scale: f32) -> u64 {
    scene_marks::Key::of(("widget-ctx", mode, scale.to_bits())).0
}

pub fn open_page(cfg: page::PageConfig) -> Box<dyn Page> {
    if cfg.family { Box::new(family_page::FamilyPage::new(cfg)) } else { Box::new(page::DemoPage::new(cfg)) }
}

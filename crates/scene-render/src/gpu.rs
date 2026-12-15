use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct UniformGpu {
    pub page: [f32; 2],
    pub tier: u32,
    pub pad0: u32,
    pub text_gamma: [f32; 2],
    pub saturation: f32,
    pub clock: f32,
}

pub(crate) const REGIONS: usize = 4;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub(crate) struct BandGpu {
    pub rects: [[f32; 4]; REGIONS],
    pub low: [f32; REGIONS],
    pub high: [f32; REGIONS],
    pub count: u32,
    pub pad: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct WidgetGpu {
    pub rect: [f32; 4],
    pub shown: [f32; 4],
    pub fraction: f32,
    pub opacity: f32,
    pub slot_base: u32,
    pub clip_base: u32,
    pub clip_count: u32,
    pub slot_count: u32,
    pub overlay: u32,
    pub pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct GlyphGpu {
    pub xy: u32,
    pub wh: u32,
    pub lt: u32,
    pub page: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct ArtGpu {
    pub rect: [f32; 4],
    pub layer: u32,
    pub pad: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct LightsGpu {
    pub page: [f32; 2],
    pub count: u32,
    pub sigma: f32,
    pub canvas: [f32; 4],
    pub rects: [[f32; 4]; 4],
    pub colours: [[f32; 4]; 4],
    pub pattern: [f32; 4],
    pub ink: [f32; 4],
    pub image: [f32; 4],
    pub main_rect: [f32; 4],
    pub main: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct LensGpu {
    pub fill_in: [f32; 4],
    pub fill_out: [f32; 4],
    pub fill_shape: [f32; 4],
    pub lit: [f32; 4],
    pub shade: [f32; 4],
    pub ring: [f32; 4],
    pub glow: [f32; 4],
    pub sheen: [f32; 4],
    pub sheen_shape: [f32; 4],
    pub stops: [f32; 4],
    pub bend: [f32; 4],
    pub edge: [f32; 4],
    pub extra: [f32; 4],
}

pub(crate) const LENSES: usize = 256;

pub(crate) const TAPS: usize = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(crate) struct PassGpu {
    pub texel: [f32; 2],
    pub dir: [f32; 2],
    pub count: u32,
    pub pad: [u32; 3],
    pub offsets: [[f32; 4]; TAPS / 4],
    pub weights: [[f32; 4]; TAPS / 4],
}

pub(crate) struct Grow {
    pub buffer: wgpu::Buffer,
    pub capacity: u64,
    label: &'static str,
    usage: wgpu::BufferUsages,
}

impl Grow {
    pub fn new(device: &wgpu::Device, label: &'static str, usage: wgpu::BufferUsages, capacity: u64) -> Self {
        let capacity = capacity.max(wgpu::COPY_BUFFER_ALIGNMENT);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Grow { buffer, capacity, label, usage }
    }

    pub fn ensure(&mut self, device: &wgpu::Device, need: u64, limit: u64) -> bool {
        if need <= self.capacity {
            return false;
        }
        let roomy = (need.saturating_mul(3) / 2).checked_next_power_of_two().unwrap_or(limit);
        let size = roomy.min(limit).max(need).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        *self = Grow::new(device, self.label, self.usage, size);
        true
    }
}

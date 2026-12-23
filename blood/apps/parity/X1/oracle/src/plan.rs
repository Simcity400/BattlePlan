//! What cases.py writes. The words are those of the wgpu crate, which reads them itself.
use serde::Deserialize;

#[derive(Deserialize)]
pub struct Sheet {
    pub shaders: Vec<String>,
    /// Compute shaders and drawing ones in turn, for the store of pipelines.
    pub kept: Vec<String>,
    pub cases: Vec<Case>,
    pub choices: Vec<Choice>,
}

#[derive(Deserialize)]
pub struct Choice {
    pub power: wgpu::PowerPreference,
    pub candidates: Vec<Candidate>,
}

#[derive(Deserialize)]
pub struct Candidate {
    pub name: String,
    pub kind: wgpu::DeviceType,
    pub backend: wgpu::Backend,
    pub compute: bool,
    pub textures: bool,
    pub presents: bool,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Case {
    pub name: String,
    pub buffers: Vec<Buffer>,
    pub textures: Vec<Texture>,
    pub views: Vec<View>,
    pub samplers: Vec<Sampler>,
    pub modules: Vec<usize>,
    pub layouts: Vec<Vec<Slot>>,
    pub groups: Vec<Group>,
    pub renders: Vec<Render>,
    pub computes: Vec<Compute>,
    pub queries: Vec<u32>,
    pub steps: Vec<Step>,
    pub read: Vec<usize>,
}

#[derive(Deserialize)]
pub struct Buffer {
    pub size: u64,
    pub usage: Vec<String>,
    pub at: u64,
    pub data: String,
}

#[derive(Deserialize)]
pub struct Texels {
    pub mip: u32,
    pub origin: [u32; 3],
    pub aspect: wgpu::TextureAspect,
}

#[derive(Deserialize)]
pub struct Fill {
    pub at: Texels,
    pub size: [u32; 3],
    pub row: u32,
    pub rows: u32,
    pub data: String,
}

#[derive(Deserialize)]
pub struct Texture {
    pub size: [u32; 3],
    pub mips: u32,
    pub samples: u32,
    pub dimension: wgpu::TextureDimension,
    pub format: wgpu::TextureFormat,
    pub usage: Vec<String>,
    pub view_formats: Vec<wgpu::TextureFormat>,
    pub fill: Vec<Fill>,
}

#[derive(Deserialize)]
pub struct View {
    pub texture: usize,
    pub format: wgpu::TextureFormat,
    pub dimension: wgpu::TextureViewDimension,
    pub base_mip: u32,
    pub mips: u32,
    pub base_layer: u32,
    pub layers: u32,
    pub aspect: wgpu::TextureAspect,
    /// Empty for all that the texture is for.
    pub usage: Vec<String>,
}

#[derive(Deserialize)]
pub struct Sampler {
    pub address: [wgpu::AddressMode; 3],
    pub mag: wgpu::FilterMode,
    pub min: wgpu::FilterMode,
    pub mip: wgpu::MipmapFilterMode,
    pub lod_min: f32,
    pub lod_max: f32,
    pub compare: Option<wgpu::CompareFunction>,
    pub anisotropy: u16,
    pub border: Option<wgpu::SamplerBorderColor>,
}

#[derive(Deserialize)]
pub struct Slot {
    pub binding: u32,
    pub stages: Vec<String>,
    pub kind: String,
    #[serde(default)]
    pub moves: bool,
    #[serde(default)]
    pub size: u64,
    #[serde(default)]
    pub sample: String,
    pub dimension: Option<wgpu::TextureViewDimension>,
    #[serde(default)]
    pub multisampled: bool,
    #[serde(default)]
    pub access: String,
    pub format: Option<wgpu::TextureFormat>,
    #[serde(default)]
    pub sampler: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Bound {
    Buffer,
    View,
    Sampler,
}

#[derive(Deserialize)]
pub struct Entry {
    pub binding: u32,
    pub kind: Bound,
    pub at: usize,
    pub offset: u64,
    pub size: u64,
}

#[derive(Deserialize)]
pub struct Group {
    pub layout: usize,
    pub entries: Vec<Entry>,
}

#[derive(Deserialize)]
pub struct Stream {
    pub stride: u64,
    pub step: wgpu::VertexStepMode,
    pub attributes: Vec<wgpu::VertexAttribute>,
}

#[derive(Deserialize)]
pub struct Target {
    pub format: wgpu::TextureFormat,
    pub mask: u32,
    pub blend: Option<wgpu::BlendState>,
}

#[derive(Deserialize)]
pub struct Depth {
    pub format: wgpu::TextureFormat,
    pub write: bool,
    pub compare: wgpu::CompareFunction,
    pub front: wgpu::StencilFaceState,
    pub back: wgpu::StencilFaceState,
    pub read_mask: u32,
    pub write_mask: u32,
    pub bias: i32,
    pub bias_slope: f32,
    pub bias_clamp: f32,
}

#[derive(Deserialize)]
pub struct Render {
    pub layouts: Vec<usize>,
    pub module: usize,
    pub vertex: String,
    /// Empty for a pipeline that only writes depth.
    pub fragment: String,
    pub streams: Vec<Stream>,
    pub targets: Vec<Target>,
    pub topology: wgpu::PrimitiveTopology,
    pub strip: Option<wgpu::IndexFormat>,
    pub front: wgpu::FrontFace,
    pub cull: Option<wgpu::Face>,
    pub unclipped: bool,
    pub depth: Option<Depth>,
    pub samples: u32,
    pub sample_mask: u64,
    pub alpha_to_coverage: bool,
}

#[derive(Deserialize)]
pub struct Compute {
    pub layouts: Vec<usize>,
    pub module: usize,
    pub entry: String,
}

#[derive(Deserialize)]
pub struct Color {
    pub view: usize,
    pub resolve: Option<usize>,
    pub load: String,
    pub store: wgpu::StoreOp,
    pub clear: [f64; 4],
}

#[derive(Deserialize)]
pub struct DepthTarget {
    pub view: usize,
    pub has_depth: bool,
    pub depth_load: String,
    pub depth_store: wgpu::StoreOp,
    pub depth_clear: f32,
    pub has_stencil: bool,
    pub stencil_load: String,
    pub stencil_store: wgpu::StoreOp,
    pub stencil_clear: u32,
}

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct Command {
    pub what: String,
    pub at: usize,
    pub slot: u32,
    pub offsets: Vec<u32>,
    pub offset: u64,
    pub size: u64,
    pub format: Option<wgpu::IndexFormat>,
    pub base: i32,
    pub numbers: Vec<u32>,
    pub floats: Vec<f32>,
}

#[derive(Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case")]
pub enum Step {
    Render { colors: Vec<Color>, depth: Option<DepthTarget>, queries: Option<usize>, commands: Vec<Command> },
    Compute { commands: Vec<Command> },
    CopyBuffer { from: usize, from_at: u64, to: usize, to_at: u64, bytes: u64 },
    BufferToTexture { buffer: usize, offset: u64, row: u32, rows: u32, texture: usize, at: Texels, size: [u32; 3] },
    TextureToBuffer { buffer: usize, offset: u64, row: u32, rows: u32, texture: usize, at: Texels, size: [u32; 3] },
    TextureToTexture { texture: usize, at: Texels, into: usize, into_at: Texels, size: [u32; 3] },
    Resolve { set: usize, first: u32, count: u32, to: usize, to_at: u64 },
}

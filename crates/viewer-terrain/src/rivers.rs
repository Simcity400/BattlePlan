use viewer_gpu::gpu_contract::Targets;
use std::{cell::RefCell, collections::BTreeMap, io, sync::Arc};

use wgpu;
use content_reader_layers::ResolvedLayers;
use content_reader_defines::defines::Defines;
use content_reader_image::native::Decode;

use viewer_gpu::{
    gpu_contract::{DEPTH_FORMAT, buffer},
    province_map::HeightField,
    textures::{Bound, ColorSpace},
};

pub use map_rivers::{MIN_RIVER_POINTS, River, RiverImage, Seed, Trace, trace, width_for_index};
use viewer_runtime::errors::invalid;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverDefines {
    pub fade_from: f32,
    pub fade_to: f32,
}

impl RiverDefines {
    pub fn load(defines: &Defines) -> io::Result<Self> {
        let read = |name: &str| -> io::Result<f32> {
            let value = defines.fixed5("NGraphics", name)?;
            Ok(value as f32 / 100_000.0)
        };
        let fade_from = read("RIVER_FADE_FROM")?;
        let fade_to = read("RIVER_FADE_TO")?;
        if !(fade_from.is_finite() && fade_to.is_finite()) || fade_from <= fade_to {
            return Err(invalid(format!(
                "NDefines.NGraphics.RIVER_FADE_FROM ({fade_from}) must exceed \
                 NDefines.NGraphics.RIVER_FADE_TO ({fade_to})"
            )));
        }
        Ok(Self { fade_from, fade_to })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct RiverVertex {
    pub position: [f32; 4],
    pub uv_tangent: [f32; 4],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RiverMesh {
    pub vertices: Vec<RiverVertex>,
    pub indices: Vec<u32>,
    pub ribbons: usize,
    pub runs: Vec<super::river_shader::Run>,
    pub coarse_indices: Vec<u32>,
    pub coarse_runs: Vec<super::river_shader::Run>,
}

const COARSE_ALPHA_TOLERANCE: f32 = 1.0 / 32.0;
const COARSE_KEEPS_AT_MOST: f32 = 0.8;

impl RiverMesh {
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }
}

type RiverReload = Arc<dyn Fn() -> io::Result<RiverMesh> + Send + Sync>;

pub struct RiverBuffers {
    pub ribbons: usize,
    vertex_count: usize,
    index_count: usize,
    held: std::sync::Mutex<Option<RiverMesh>>,
    reload: Option<RiverReload>,
}

impl std::fmt::Debug for RiverBuffers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RiverBuffers")
            .field("ribbons", &self.ribbons)
            .field("vertex_count", &self.vertex_count)
            .field("index_count", &self.index_count)
            .finish()
    }
}

impl RiverBuffers {
    pub fn from_mesh(mesh: RiverMesh) -> Self {
        Self {
            ribbons: mesh.ribbons,
            vertex_count: mesh.vertices.len(),
            index_count: mesh.indices.len(),
            held: std::sync::Mutex::new(Some(mesh)),
            reload: None,
        }
    }

    pub fn with_reload(
        mesh: RiverMesh,
        reload: impl Fn() -> io::Result<RiverMesh> + Send + Sync + 'static,
    ) -> Self {
        Self {
            ribbons: mesh.ribbons,
            vertex_count: mesh.vertices.len(),
            index_count: mesh.indices.len(),
            held: std::sync::Mutex::new(Some(mesh)),
            reload: Some(Arc::new(reload)),
        }
    }

    pub fn vertex_count(&self) -> usize {
        self.vertex_count
    }

    pub fn index_count(&self) -> usize {
        self.index_count
    }

    pub fn is_empty(&self) -> bool {
        self.index_count == 0
    }

    pub fn release(&self) {
        if self.reload.is_some() {
            *self
                .held
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
    }

    pub(crate) fn with_mesh<R>(&self, f: impl FnOnce(&RiverMesh) -> io::Result<R>) -> io::Result<R> {
        let guard = self
            .held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(mesh) = guard.as_ref() {
            return f(mesh);
        }
        drop(guard);
        if let Some(reload) = &self.reload {
            let mesh = reload()?;
            return f(&mesh);
        }
        f(&RiverMesh::default())
    }
}

pub fn build(
    image: &RiverImage<'_>,
    heights: &HeightField<'_>,
    defines: RiverDefines,
) -> io::Result<(RiverMesh, Trace)> {
    heights.validate()?;
    if heights.width != image.width || heights.height != image.height {
        return Err(invalid(format!(
            "the height field is {} x {} but the river bitmap is {} x {}",
            heights.width, heights.height, image.width, image.height
        )));
    }
    let trace = trace(image)?;
    let mut mesh = RiverMesh::default();
    for river in &trace.rivers {
        ribbon(river, heights, defines, &mut mesh);
    }
    Ok((mesh, trace))
}

fn smooth_river(points: &mut [[f32; 2]]) {
    for i in 2..points.len().saturating_sub(2) {
        points[i] = std::array::from_fn(|axis| {
            (points[i - 2][axis]
                + points[i - 1][axis]
                + points[i][axis]
                + points[i + 1][axis]
                + points[i + 2][axis])
                / 5.0
        });
    }
}

fn river_height(heights: &HeightField<'_>, x: f32, z: f32) -> f32 {
    let x = (x + 0.5) - 0.5;
    let z = (z + 0.5) - 0.5;
    let ix = (x as i32).clamp(0, heights.width.saturating_sub(2) as i32);
    let iz = (z as i32).clamp(0, heights.height.saturating_sub(2) as i32);
    let sample = |dx: i32, dz: i32| {
        let column = (ix + dx).min(heights.width as i32 - 1) as usize;
        let row =
            (heights.height as i32 - 1 - iz - dz).clamp(0, heights.height as i32 - 1) as usize;
        f32::from(heights.values[row * heights.width as usize + column])
    };
    let fx = x - ix as f32;
    let fz = z - iz as f32;
    let a = sample(0, 0);
    let b = sample(0, 1);
    let low = (sample(1, 0) - a) * fx + a;
    let high = (sample(1, 1) - b) * fx + b;
    ((high - low) * fz + low) * 0.1
}

fn quads(
    indices: &mut Vec<u32>,
    runs: &mut Vec<super::river_shader::Run>,
    base: usize,
    count: usize,
    direction: f32,
) {
    let first = indices.len() as u32;
    for segment in 0..count as u32 - 1 {
        let quad = base as u32 + segment * 2;
        indices.extend_from_slice(&[quad, quad + 2, quad + 1, quad + 2, quad + 3, quad + 1]);
    }
    let end = indices.len() as u32;
    if let Some(last) = runs.last_mut().filter(|last| last.direction == direction) {
        last.indices.end = end;
    } else {
        runs.push(super::river_shader::Run {
            indices: first..end,
            direction,
        });
    }
}

fn ribbon(river: &River, heights: &HeightField<'_>, defines: RiverDefines, mesh: &mut RiverMesh) {
    let mut points = river.points.clone();
    smooth_river(&mut points);
    let count = points.len();
    if count < 2 {
        return;
    }
    let junction = matches!(river.seed, Seed::Junction(_));
    let mut lengths = Vec::with_capacity(count - 1);
    let mut halves = Vec::with_capacity(count);
    let mut total = 0.0_f64;
    for index in 0..count - 1 {
        let length = distance(points[index.saturating_sub(1)], points[index + 1]);
        let endpoint_index = if junction { count - 2 - index } else { index };
        halves.push((width_for_index(river.widths[index]) * 0.5).min(endpoint_index as f32 * 0.05));
        lengths.push(length);
        total += f64::from(length);
    }
    halves.push(halves[count - 2]);
    let unfaded = (total - f64::from(defines.fade_from)).max(0.0);
    let mut along = 0.0_f64;
    let mut alphas: Vec<f32> = lengths
        .iter()
        .map(|&length| {
            along += f64::from(length);
            let distance = if junction { along } else { total - along };
            let alpha =
                1.0 - (distance - unfaded) / f64::from(defines.fade_from - defines.fade_to);
            (alpha as f32).clamp(0.0, 1.0)
        })
        .collect();
    alphas.push(f32::from(!junction));
    let direction = match river.seed {
        Seed::Junction(value) if value & 1 != 0 => 1.0,
        _ => -1.0,
    };
    let every: Vec<usize> = (0..count).collect();
    let fine = frames(&points, &halves, &every);
    let base = mesh.vertices.len();
    push_rails(&points, &every, &fine, &alphas, heights, &mut mesh.vertices);
    quads(&mut mesh.indices, &mut mesh.runs, base, count, direction);
    let (kept, coarse) = coarse_points(&points, &halves, &alphas, &fine, heights);
    let (coarse_base, coarse_count) = if kept.len() as f32 > count as f32 * COARSE_KEEPS_AT_MOST {
        (base, count)
    } else {
        let coarse_base = mesh.vertices.len();
        push_rails(&points, &kept, &coarse, &alphas, heights, &mut mesh.vertices);
        (coarse_base, kept.len())
    };
    quads(&mut mesh.coarse_indices, &mut mesh.coarse_runs, coarse_base, coarse_count, direction);
    mesh.ribbons += 1;
}

#[derive(Clone, Copy, Debug)]
struct Frame {
    tangent: [f32; 2],
    offset: [f32; 2],
}

fn distance(a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    (d[0] * d[0] + d[1] * d[1]).sqrt()
}

fn rail(point: [f32; 2], offset: [f32; 2], sign: f32) -> [f32; 2] {
    [point[0] + offset[0] * sign, point[1] + offset[1] * sign]
}

fn frames(points: &[[f32; 2]], halves: &[f32], kept: &[usize]) -> Vec<Frame> {
    let mut frames: Vec<Frame> = Vec::with_capacity(kept.len());
    for (at, &index) in kept.iter().enumerate() {
        let tangent = match kept.get(at + 1) {
            Some(&next) => {
                let previous = points[kept[at.saturating_sub(1)]];
                let next = points[next];
                let length = distance(previous, next);
                if length > 0.0 {
                    [(next[0] - previous[0]) / length, (next[1] - previous[1]) / length]
                } else {
                    [0.0; 2]
                }
            }
            None => frames.last().map_or([0.0; 2], |frame| frame.tangent),
        };
        let half = halves[index];
        frames.push(Frame {
            tangent,
            offset: [tangent[1] * half, -tangent[0] * half],
        });
    }
    frames
}

fn push_rails(
    points: &[[f32; 2]],
    kept: &[usize],
    frames: &[Frame],
    alphas: &[f32],
    heights: &HeightField<'_>,
    out: &mut Vec<RiverVertex>,
) {
    for (&index, frame) in kept.iter().zip(frames) {
        for (side, sign) in [(0.0_f32, 1.0_f32), (1.0, -1.0)] {
            let [x, z] = rail(points[index], frame.offset, sign);
            out.push(RiverVertex {
                position: [x, river_height(heights, x, z), z, alphas[index]],
                uv_tangent: [side, index as f32, frame.tangent[0], frame.tangent[1]],
            });
        }
    }
}

fn coarse_points(
    points: &[[f32; 2]],
    halves: &[f32],
    alphas: &[f32],
    fine: &[Frame],
    heights: &HeightField<'_>,
) -> (Vec<usize>, Vec<Frame>) {
    use viewer_gpu::line_lod::{self, TOLERANCE, lerp};
    let centre: Vec<f32> = points.iter().map(|point| river_height(heights, point[0], point[1])).collect();
    let deviation = |a: usize, b: usize, index: usize| {
        let (off, t) = line_lod::offset(points[a], points[b], points[index]);
        let widen = (halves[index] - lerp(halves[a], halves[b], t)).abs();
        let rise = (centre[index] - lerp(centre[a], centre[b], t)).abs();
        let fade = (alphas[index] - lerp(alphas[a], alphas[b], t)).abs();
        ((off + widen) / TOLERANCE)
            .max(rise / line_lod::HEIGHT_TOLERANCE)
            .max(fade / COARSE_ALPHA_TOLERANCE)
    };
    let mut kept = line_lod::simplify(points.len(), &[], &deviation);
    loop {
        let frames = frames(points, halves, &kept);
        let mut more = Vec::new();
        for (at, &index) in kept.iter().enumerate() {
            if distance(frames[at].offset, fine[index].offset) > TOLERANCE {
                if at > 0 && kept[at - 1] + 1 < index {
                    more.push(index - 1);
                }
                if kept.get(at + 1).is_some_and(|&next| next > index + 1) {
                    more.push(index + 1);
                }
            }
            let Some(&next) = kept.get(at + 1) else {
                continue;
            };
            let mut scalar = (1.0, None);
            let mut worst = (TOLERANCE, None);
            for dropped in index + 1..next {
                let off = deviation(index, next, dropped);
                if off > scalar.0 {
                    scalar = (off, Some(dropped));
                }
                for sign in [1.0, -1.0] {
                    let (off, t) = line_lod::offset(
                        rail(points[index], frames[at].offset, sign),
                        rail(points[next], frames[at + 1].offset, sign),
                        rail(points[dropped], fine[dropped].offset, sign),
                    );
                    if off > worst.0 {
                        worst = (off, Some(dropped));
                    }
                    let fade = (alphas[dropped] - lerp(alphas[index], alphas[next], t)).abs() / COARSE_ALPHA_TOLERANCE;
                    if fade > scalar.0 {
                        scalar = (fade, Some(dropped));
                    }
                }
            }
            more.extend(worst.1);
            more.extend(scalar.1);
        }
        if more.is_empty() {
            return (kept, frames);
        }
        kept.extend(more);
        kept.sort_unstable();
        kept.dedup();
    }
}


pub struct RiverAssets {
    pub shader: Arc<shader_pipeline::library::Effect>,
    pub diffuse: viewer_gpu::textures::DeferredTexture,
    pub normal: viewer_gpu::textures::DeferredTexture,
    pub masks: viewer_gpu::textures::DeferredTexture,
}

impl RiverAssets {
    pub fn load(
        layers: &ResolvedLayers,
        map: [u32; 2],
        texture_quality: u8,
        decode: Decode,
    ) -> io::Result<Self> {
        let texture = |name: &str, space: ColorSpace| -> io::Result<viewer_gpu::textures::DeferredTexture> {
            let path = format!("map/terrain/{name}");
            viewer_gpu::textures::DeferredTexture::load_artwork(layers, path, decode, space)
        };
        Ok(Self {
            shader: super::river_shader::load(layers, map, decode)?,
            diffuse: texture(
                &format!("RiverSurface_diffuse_{texture_quality}.dds"),
                ColorSpace::Srgb,
            )?,
            normal: texture(
                &format!("RiverSurface_normal_{texture_quality}.dds"),
                ColorSpace::Linear,
            )?,
            masks: texture("RiverSurface_masks.dds", ColorSpace::Linear)?,
        })
    }
}

pub struct RiverPass {
    effect: Arc<shader_pipeline::library::Effect>,
    compiled: RefCell<BTreeMap<bool, Result<super::river_shader::River, String>>>,
    samples: u32,
    format: wgpu::TextureFormat,
    runs: Vec<super::river_shader::Run>,
    coarse_runs: Vec<super::river_shader::Run>,
    diffuse: Bound,
    normal: Bound,
    masks: Bound,
    vertices: Option<wgpu::Buffer>,
    indices: Option<wgpu::Buffer>,
}

impl RiverPass {
    pub fn texel_reads(&self, high: bool, visit: &mut dyn FnMut(&str)) {
        if let Some(Ok(river)) = self.compiled.borrow().get(&high)
            && let Some(reads) = &river.texel_reads
        {
            visit(reads);
        }
    }

    pub fn new(
        device: &wgpu::Device,
        samples: u32,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets: &RiverAssets,
    ) -> io::Result<Self> {
        Ok(Self {
            effect: assets.shader.clone(),
            compiled: RefCell::new(BTreeMap::new()),
            samples,
            format,
            runs: Vec::new(),
            coarse_runs: Vec::new(),
            diffuse: assets.diffuse.upload(
                device,
                queue,
                "RiverSurface diffuse",
                ColorSpace::Srgb,
            )?,
            normal: assets.normal.upload(
                device,
                queue,
                "RiverSurface normal",
                ColorSpace::Linear,
            )?,
            masks: assets.masks.upload(
                device,
                queue,
                "RiverSurface_masks",
                ColorSpace::Linear,
            )?,
            vertices: None,
            indices: None,
        })
    }

    pub fn upload_buffers(&mut self, device: &wgpu::Device, buffers: &RiverBuffers) -> io::Result<()> {
        buffers.with_mesh(|mesh| self.upload(device, mesh))
    }

    pub fn upload(&mut self, device: &wgpu::Device, mesh: &RiverMesh) -> io::Result<()> {
        self.runs.clone_from(&mesh.runs);
        let index_base = mesh.indices.len() as u32;
        self.coarse_runs = mesh
            .coarse_runs
            .iter()
            .map(|run| super::river_shader::Run {
                indices: run.indices.start + index_base..run.indices.end + index_base,
                direction: run.direction,
            })
            .collect();
        if mesh.is_empty() {
            self.vertices = None;
            self.indices = None;
            return Ok(());
        }
        let indices = [mesh.indices.as_slice(), mesh.coarse_indices.as_slice()].concat();
        self.vertices = Some(buffer(
            device,
            "river ribbons",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(&mesh.vertices),
        )?);
        self.indices = Some(buffer(
            device,
            "river indices",
            wgpu::BufferUsages::INDEX,
            bytemuck::cast_slice(&indices),
        )?);
        Ok(())
    }

    pub fn textures(&self) -> [&wgpu::TextureView; 3] {
        [&self.diffuse.view, &self.normal.view, &self.masks.view]
    }

    pub fn warm(&self, device: &wgpu::Device, high: bool) {
        if let std::collections::btree_map::Entry::Vacant(entry) =
            self.compiled.borrow_mut().entry(high)
        {
            entry.insert(
                super::river_shader::River::new(
                    device,
                    &self.effect,
                    self.samples,
                    self.format,
                    DEPTH_FORMAT,
                    high,
                )
                .map_err(|error| error.to_string()),
            );
        }
    }

    pub fn draw(
        &self,
        arena: &shader_pipeline::gpu::Arena,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        inputs: super::river_shader::Inputs<'_>,
        high: bool,
        coarse: bool,
    ) -> io::Result<()> {
        let (Some(vertices), Some(indices)) = (&self.vertices, &self.indices) else {
            return Ok(());
        };
        self.warm(arena.device(), high);
        let compiled = self.compiled.borrow();
        viewer_gpu::gpu_contract::compiled(&compiled[&high])?.draw(
            arena,
            encoder,
            targets,
            inputs,
            super::river_shader::Geometry {
                vertices,
                indices,
                runs: if coarse { &self.coarse_runs } else { &self.runs },
            },
        )
    }
}

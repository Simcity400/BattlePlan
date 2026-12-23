use bytemuck::{Pod, Zeroable};
use wgpu;
use content_reader_gui::pdxshader::{Address, program::{Filter, Sampler, Stage}};
use shader_pipeline::{
    ScalarKind, VertexInput, binding, gpu,
    vertices::{NativeBuffer, pack_native},
};
use std::sync::Arc;
use std::{collections::BTreeMap, io};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Geometry {
    pub vertices: Vec<f32>,
    pub skin: Vec<SkinVertex>,
    pub indices: Vec<u32>,
    pub uv1: bool,
    pub stride: u64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeometryFormat {
    pub uv1: bool,
    pub skinned: bool,
    pub stride: u64,
}

pub struct ModelGeometry {
    pub format: GeometryFormat,
    pub load: Box<dyn Fn(&mut Option<content_reader_mesh::mesh::Mesh>) -> io::Result<Geometry> + Send + Sync>,
}

impl PartialEq for ModelGeometry {
    fn eq(&self, other: &Self) -> bool {
        self.format == other.format
    }
}


impl From<&Geometry> for GeometryFormat {
    fn from(geometry: &Geometry) -> Self {
        Self { uv1: geometry.uv1, skinned: !geometry.skin.is_empty(), stride: geometry.stride }
    }
}

impl Geometry {
    pub fn from_mesh(sub: &content_reader_mesh::mesh::SubMesh, scale: f32) -> io::Result<Self> {
        let count = sub.vertex_count();
        if count == 0 {
            return Err(io::Error::other("native mesh has no positions"));
        }
        let normals = (sub.normals.len() == count).then_some(&sub.normals);
        let tangents = (sub.tangents.len() == count).then_some(&sub.tangents);
        let uv0 = (sub.uv0.len() == count).then_some(&sub.uv0);
        let coordinates = [&sub.uv1, &sub.uv2, &sub.uv3]
            .map(|values| values.as_ref().filter(|v| v.len() == count));
        let width = 3
            + usize::from(normals.is_some()) * 3
            + usize::from(tangents.is_some()) * 4
            + usize::from(uv0.is_some()) * 2
            + coordinates.iter().filter(|v| v.is_some()).count() * 2;
        let mut vertices = Vec::with_capacity(count * width);
        let direction = |mut v: [f32; 3]| {
            if v == [0.; 3] {
                v[1] = 0.01;
            }
            v
        };
        for i in 0..count {
            vertices.extend(sub.positions[i].map(|v| v * scale));
            if let Some(normals) = normals {
                vertices.extend(direction(normals[i]));
            }
            if let Some(tangents) = tangents {
                let [x, y, z, w] = tangents[i];
                vertices.extend(direction([x, y, z]));
                vertices.push(if w == 0. { 0.01 } else { w });
            }
            if let Some(uv0) = uv0 {
                vertices.extend(uv0[i]);
            }
            for values in coordinates.iter().flatten() {
                vertices.extend(values[i]);
            }
        }
        let skin = sub.skin.as_ref().map_or_else(Vec::new, |skin| {
            skin.joints
                .iter()
                .zip(&skin.weights)
                .map(|(i, w)| SkinVertex::from_authored(*i, *w))
                .collect()
        });
        Ok(Self {
            vertices,
            skin,
            indices: sub.indices.clone(),
            uv1: sub.uv1.is_some(),
            stride: (width * 4) as u64,
        })
    }

    pub fn packed(&self, uv1: bool) -> io::Result<Vec<f32>> {
        let bytes = bytemuck::cast_slice(&self.vertices);
        let known = 0..bytes.len() as u64;
        let buffers = BTreeMap::from([(
            0,
            Some(NativeBuffer {
                bytes,
                size: known.end,
                offset: 0,
                known: std::slice::from_ref(&known),
            }),
        )]);
        let count = u32::try_from(bytes.len() as u64 / self.stride).map_err(io::Error::other)?;
        let packed = pack_native(&[declaration(uv1, self.stride)], &buffers, count, 1)
            .map_err(io::Error::other)?;
        Ok(packed.bytes[0]
            .chunks_exact(4)
            .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
            .collect())
    }
}

pub struct Pass {
    pub pipeline: Arc<gpu::Pipeline>,
    pub selection: shader_pipeline::library::Selection,
    reference: u32,
    order: Option<Order>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    writes: u32,
    bias: [u32; 3],
    stencil: (u32, u32),
}


impl Pass {
    #[expect(clippy::too_many_arguments, reason = "the technique, its geometry and its target")]
    pub fn new(
        cache: &mut gpu::Cache,
        device: &wgpu::Device,
        selection: &shader_pipeline::library::Selection,
        geometry: impl Into<GeometryFormat>,
        format: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        samples: u32,
        instanced: u32,
    ) -> io::Result<Self> {
        Self::with_mode(
            cache, device, selection, geometry.into(), format, depth, samples, false, instanced,
        )
    }

    pub fn caster(
        cache: &mut gpu::Cache,
        device: &wgpu::Device,
        selection: &shader_pipeline::library::Selection,
        geometry: impl Into<GeometryFormat>,
        format: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        instanced: u32,
    ) -> io::Result<Self> {
        Self::with_mode(
            cache, device, selection, geometry.into(), format, depth, 1, true, instanced,
        )
    }

    #[expect(clippy::too_many_arguments, reason = "the cache and device, the selection and geometry, and the pass's formats, samples and modes")]
    fn with_mode(
        cache: &mut gpu::Cache,
        device: &wgpu::Device,
        selection: &shader_pipeline::library::Selection,
        geometry: GeometryFormat,
        format: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        samples: u32,
        caster: bool,
        instanced: u32,
    ) -> io::Result<Self> {
        shader_pipeline::library::with_recorded_selection(selection, |selection| {
            Self::build(
                cache, device, selection, geometry, format, depth, samples, caster, instanced,
            )
        })
    }

    #[expect(clippy::too_many_arguments, reason = "the cache and device, the selection and geometry, and the pass's formats, samples and modes")]
    fn build(
        cache: &mut gpu::Cache,
        device: &wgpu::Device,
        selection: &shader_pipeline::library::Selection,
        geometry: GeometryFormat,
        format: wgpu::TextureFormat,
        depth: wgpu::TextureFormat,
        samples: u32,
        caster: bool,
        instanced: u32,
    ) -> io::Result<Self> {
        let source = &selection.effect.source;
        let technique = &source.techniques[selection.index];
        let compiled = selection
            .effect
            .compiled(selection.index)
            .map_err(io::Error::other)?;
        let mut state = gpu::State::authored(source, technique).map_err(io::Error::other)?;
        state.samplers.retain(|key, _| {
            (0..if caster { 1 } else { 3 }).any(|i| *key == binding(i, Stage::Pixel))
        });
        if !caster {
            state.samplers.extend(map_samplers());
        }
        let mut pass = gpu::Pass::packed(&compiled, &state, format, samples);
        pass.vertices = vertex_layouts(
            &compiled.vertex.inputs,
            geometry.uv1,
            geometry.skinned,
        )?;
        let raster = source.rasterizer(technique);
        pass.primitive = gpu::primitive(&raster, wgpu::PrimitiveTopology::TriangleList).0;
        let (depth, reference) =
            gpu::depth_stencil(&source.depth_stencil(technique), &raster, depth);
        pass.depth_stencil = Some(depth);
        pass.instanced = instanced;
        let order = order(&pass.targets, pass.depth_stencil.as_ref(), reference);
        let pipeline = cache
            .get_pass(device, selection, &state, &pass)
            .map_err(io::Error::other)?;
        super::shader_constants::scene(&pipeline).map_err(io::Error::other)?;
        Ok(Self {
            pipeline,
            selection: selection.clone(),
            reference,
            order,
        })
    }

    pub fn reference(&self) -> u32 {
        self.reference
    }

    pub fn order(&self) -> Option<Order> {
        self.order
    }

    pub fn begin(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_stencil_reference(self.reference);
        pass.set_blend_constant(wgpu::Color::WHITE);
    }
}

fn order(
    targets: &[Option<wgpu::ColorTargetState>],
    depth: Option<&wgpu::DepthStencilState>,
    reference: u32,
) -> Option<Order> {
    let depth = depth?;
    let nearest = matches!(
        depth.depth_compare,
        Some(wgpu::CompareFunction::Less) | Some(wgpu::CompareFunction::LessEqual)
    );
    if depth.depth_write_enabled != Some(true) || !nearest || targets.len() > 1 {
        return None;
    }
    let stencil = stencil(&depth.stencil, reference)?;
    let mut writes = 0;
    for target in targets.iter().flatten() {
        if target.blend.is_some() {
            return None;
        }
        writes = target.write_mask.bits();
    }
    Some(Order {
        writes,
        bias: [
            depth.bias.constant as u32,
            depth.bias.slope_scale.to_bits(),
            depth.bias.clamp.to_bits(),
        ],
        stencil,
    })
}

fn stencil(state: &wgpu::StencilState, reference: u32) -> Option<(u32, u32)> {
    use wgpu::StencilOperation as O;
    let kept = |face: &wgpu::StencilFaceState| {
        face.fail_op == O::Keep && face.depth_fail_op == O::Keep && face.pass_op == O::Keep
    };
    if state.write_mask == 0 || (kept(&state.front) && kept(&state.back)) {
        return Some((0, 0));
    }
    let face = state.front;
    if face != state.back
        || face.compare != wgpu::CompareFunction::Always
        || face.fail_op != O::Keep
        || face.depth_fail_op != O::Keep
    {
        return None;
    }
    let value = match face.pass_op {
        O::Replace => reference & state.write_mask,
        O::Zero => 0,
        _ => return None,
    };
    Some((state.write_mask, value))
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct SkinVertex {
    pub indices: [u8; 4],
    pub weights: [f32; 3],
}

impl SkinVertex {
    pub(crate) fn from_authored(indices: [i32; 4], weights: [f32; 4]) -> Self {
        Self {
            indices: indices.map(|index| if index < 0 { 0 } else { index as u8 }),
            weights: std::array::from_fn(|i| if indices[i] < 0 { 0.0 } else { weights[i] }),
        }
    }
}

const MESH_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x4, 3 => Float32x2, 4 => Float32x2
];
const SKIN_ATTRIBUTES: [wgpu::VertexAttribute; 2] =
    wgpu::vertex_attr_array![5 => Uint8x4, 6 => Float32x3];

fn declaration(uv1: bool, stride: u64) -> gpu::VertexLayout {
    gpu::VertexLayout {
        stride,
        step: wgpu::VertexStepMode::Vertex,
        attributes: MESH_ATTRIBUTES[..if uv1 { 5 } else { 4 }].to_vec(),
    }
}

pub fn vertex_layouts(
    inputs: &[VertexInput],
    uv1: bool,
    skinned: bool,
) -> io::Result<Vec<gpu::VertexLayout>> {
    let mut layouts = vec![gpu::VertexLayout {
        stride: if uv1 { 56 } else { 48 },
        step: wgpu::VertexStepMode::Vertex,
        attributes: Vec::new(),
    }];
    if skinned {
        layouts.push(gpu::VertexLayout {
            stride: 16,
            step: wgpu::VertexStepMode::Vertex,
            attributes: Vec::new(),
        });
    }
    for input in inputs {
        let (stream, attribute) = match input.semantic.as_str() {
            "POSITION" | "POSITION0" => (0, MESH_ATTRIBUTES[0]),
            "TEXCOORD" | "TEXCOORD0" => (0, MESH_ATTRIBUTES[1]),
            "TEXCOORD1" => (0, MESH_ATTRIBUTES[2]),
            "TEXCOORD2" => (0, MESH_ATTRIBUTES[3]),
            "TEXCOORD3" if uv1 => (0, MESH_ATTRIBUTES[4]),
            "TEXCOORD4" if skinned => (1, SKIN_ATTRIBUTES[0]),
            "TEXCOORD5" if skinned => (1, SKIN_ATTRIBUTES[1]),
            _ => {
                return Err(io::Error::other(format!(
                    "native mesh declaration cannot supply {input:?}"
                )));
            }
        };
        let (kind, width) = if attribute.format == wgpu::VertexFormat::Uint8x4 {
            (ScalarKind::Uint, 4)
        } else {
            (ScalarKind::Float, attribute.format.size() / 4)
        };
        if input.kind != kind || u64::from(input.components) > width {
            return Err(io::Error::other(format!(
                "native mesh declaration cannot supply {input:?}"
            )));
        }
        layouts[stream].attributes.push(wgpu::VertexAttribute {
            shader_location: input.location,
            ..attribute
        });
    }
    Ok(layouts)
}

pub fn map_samplers() -> BTreeMap<u32, Sampler> {
    (4..14)
        .map(|index| {
            let filter = if matches!(index, 8 | 9) {
                Filter::Point
            } else {
                Filter::Linear
            };
            let address = if matches!(index, 5 | 8..=11) {
                Address::Clamp
            } else {
                Address::Wrap
            };
            (
                binding(index, Stage::Pixel),
                Sampler {
                    name: format!("map callback slot{index}"),
                    index,
                    cube: index == 7,
                    mag: filter,
                    min: filter,
                    mip: filter,
                    u: address,
                    v: address,
                    w: Address::Wrap,
                    lod_bias: 0.0,
                    min_lod: 0,
                    max_lod: 1024,
                },
            )
        })
        .collect()
}


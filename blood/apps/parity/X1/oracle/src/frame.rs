//! Plays a frame that the capturing viewer wrote (`scene.json` and its files) through the wgpu crate, so that every card
//! and system has a Rust picture of the same inputs. On the card of the capture it has to be the viewer's own picture.
use crate::{Answer, Card, extent, sample_type, sampler_type};
use serde::Deserialize;
use std::{borrow::Cow, fs, path::Path};

#[derive(Deserialize)]
struct Scene {
    passes: Vec<Pass>,
    pipelines: Vec<Pipeline>,
    groups: Vec<Group>,
    samplers: Vec<Sampler>,
    views: Vec<View>,
    textures: Vec<Image>,
    buffers: Vec<Block>,
    modules: Vec<String>,
}

#[derive(Deserialize)]
struct Pass {
    color: Vec<Color>,
    depth: Vec<Depth>,
    commands: Vec<Command>,
}

#[derive(Deserialize)]
struct Color {
    view: usize,
    load: String,
    clear: [f64; 4],
    store: wgpu::StoreOp,
}

#[derive(Deserialize)]
struct Depth {
    view: usize,
    depth_load: String,
    depth_clear: f32,
    depth_store: wgpu::StoreOp,
    stencil_load: String,
    stencil_clear: u32,
    stencil_store: wgpu::StoreOp,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Command {
    kind: String,
    at: usize,
    slot: u32,
    offsets: Vec<u32>,
    offset: u64,
    size: u64,
    format: String,
    first: u32,
    count: u32,
    base: i32,
    first_instance: u32,
    instances: u32,
    color: Vec<f64>,
    reference: u32,
}

#[derive(Deserialize)]
struct Slot {
    binding: u32,
    visibility: u32,
    kind: String,
    dynamic: bool,
    size: u64,
    dimension: String,
    detail: String,
}

#[derive(Deserialize)]
struct Attribute {
    format: wgpu::VertexFormat,
    offset: u64,
    location: u32,
}

#[derive(Deserialize)]
struct Stream {
    stride: u64,
    step: wgpu::VertexStepMode,
    attributes: Vec<Attribute>,
}

#[derive(Deserialize)]
struct Part {
    source: wgpu::BlendFactor,
    destination: wgpu::BlendFactor,
    operation: wgpu::BlendOperation,
}

#[derive(Deserialize)]
struct Blend {
    color: Part,
    alpha: Part,
}

#[derive(Deserialize)]
struct Target {
    format: wgpu::TextureFormat,
    mask: u32,
    blend: Vec<Blend>,
}

#[derive(Deserialize)]
struct Face {
    compare: wgpu::CompareFunction,
    fail: wgpu::StencilOperation,
    depth_fail: wgpu::StencilOperation,
    pass: wgpu::StencilOperation,
}

#[derive(Deserialize)]
struct DepthState {
    format: wgpu::TextureFormat,
    write: bool,
    compare: wgpu::CompareFunction,
    front: Face,
    back: Face,
    read_mask: u32,
    write_mask: u32,
    bias: i32,
    bias_slope: f32,
    bias_clamp: f32,
}

#[derive(Deserialize)]
struct Pipeline {
    layout: Vec<Vec<Slot>>,
    vertex_module: usize,
    vertex_entry: String,
    buffers: Vec<Stream>,
    fragment_module: usize,
    fragment_entry: String,
    targets: Vec<Target>,
    topology: wgpu::PrimitiveTopology,
    strip: String,
    front_face: wgpu::FrontFace,
    cull: String,
    unclipped_depth: bool,
    depth: Vec<DepthState>,
    samples: u32,
    sample_mask: u64,
    alpha_to_coverage: bool,
}

#[derive(Deserialize)]
struct Entry {
    binding: u32,
    kind: String,
    at: usize,
    offset: u64,
    size: u64,
}

#[derive(Deserialize)]
struct Group {
    layout: Vec<Slot>,
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Sampler {
    address: [wgpu::AddressMode; 3],
    mag: wgpu::FilterMode,
    min: wgpu::FilterMode,
    mip: wgpu::MipmapFilterMode,
    lod_min: f32,
    lod_max: f32,
    anisotropy: u16,
    compare: String,
    border: String,
}

#[derive(Deserialize)]
struct View {
    texture: usize,
    format: wgpu::TextureFormat,
    dimension: wgpu::TextureViewDimension,
    base_mip: u32,
    mips: u32,
    base_layer: u32,
    layers: u32,
    aspect: wgpu::TextureAspect,
}

#[derive(Deserialize)]
struct Image {
    file: String,
    drawn: bool,
    size: [u32; 3],
    mips: u32,
    samples: u32,
    dimension: wgpu::TextureDimension,
    format: wgpu::TextureFormat,
    usage: u32,
}

#[derive(Deserialize)]
struct Block {
    file: String,
    size: u64,
    usage: u32,
}

/// What the wgpu crate calls `text`.
fn word<T: serde::de::DeserializeOwned>(text: &str) -> T {
    serde_json::from_value(text.into()).unwrap_or_else(|_| panic!("no word {text}"))
}

fn some_word<T: serde::de::DeserializeOwned>(text: &str) -> Option<T> {
    (!text.is_empty()).then(|| word(text))
}

fn layout(card: &Card, slots: &[Slot]) -> wgpu::BindGroupLayout {
    let entries = slots
        .iter()
        .map(|slot| {
            let buffer = |ty| wgpu::BindingType::Buffer { ty, has_dynamic_offset: slot.dynamic, min_binding_size: std::num::NonZeroU64::new(slot.size) };
            wgpu::BindGroupLayoutEntry {
                binding: slot.binding,
                visibility: wgpu::ShaderStages::from_bits_truncate(slot.visibility),
                ty: match slot.kind.as_str() {
                    "uniform" => buffer(wgpu::BufferBindingType::Uniform),
                    "storage" => buffer(wgpu::BufferBindingType::Storage { read_only: false }),
                    "read-only-storage" => buffer(wgpu::BufferBindingType::Storage { read_only: true }),
                    "texture" => wgpu::BindingType::Texture { sample_type: sample_type(&slot.detail), view_dimension: word(&slot.dimension), multisampled: false },
                    "sampler" => wgpu::BindingType::Sampler(sampler_type(&slot.detail)),
                    kind => panic!("no binding {kind}"),
                },
                count: None,
            }
        })
        .collect::<Vec<_>>();
    card.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &entries })
}

fn image(card: &Card, folder: &Path, plan: &Image) -> Answer<wgpu::Texture> {
    let more = if plan.drawn { wgpu::TextureUsages::RENDER_ATTACHMENT } else { wgpu::TextureUsages::COPY_DST };
    let texture = card.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent(plan.size),
        mip_level_count: plan.mips,
        sample_count: plan.samples,
        dimension: plan.dimension,
        format: plan.format,
        usage: wgpu::TextureUsages::from_bits_truncate(plan.usage) | more,
        view_formats: &[],
    });
    if !plan.drawn {
        let (data, mut at) = (fs::read(folder.join(&plan.file))?, 0);
        let (side, bytes) = (plan.format.block_dimensions().0, plan.format.block_copy_size(None).unwrap());
        for mip in 0..plan.mips {
            let [columns, rows] = [plan.size[0], plan.size[1]].map(|size| (size >> mip).max(1).div_ceil(side));
            let size = columns as usize * bytes as usize * rows as usize * plan.size[2] as usize;
            card.queue.write_texture(
                wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: mip, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                &data[at..at + size],
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(columns * bytes), rows_per_image: Some(rows) },
                extent([columns * side, rows * side, plan.size[2]]),
            );
            at += size;
        }
    }
    Ok(texture)
}

fn pipeline(card: &Card, plan: &Pipeline, modules: &[wgpu::ShaderModule]) -> wgpu::RenderPipeline {
    let layouts = plan.layout.iter().map(|slots| layout(card, slots)).collect::<Vec<_>>();
    let groups = layouts.iter().map(Some).collect::<Vec<_>>();
    let whole = card.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &groups, immediate_size: 0 });
    let attributes = plan
        .buffers
        .iter()
        .map(|stream| {
            stream.attributes.iter().map(|a| wgpu::VertexAttribute { format: a.format, offset: a.offset, shader_location: a.location }).collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let streams = plan
        .buffers
        .iter()
        .zip(&attributes)
        .map(|(stream, attributes)| Some(wgpu::VertexBufferLayout { array_stride: stream.stride, step_mode: stream.step, attributes }))
        .collect::<Vec<_>>();
    let part = |part: &Part| wgpu::BlendComponent { src_factor: part.source, dst_factor: part.destination, operation: part.operation };
    let targets = plan
        .targets
        .iter()
        .map(|target| {
            Some(wgpu::ColorTargetState {
                format: target.format,
                blend: target.blend.first().map(|blend| wgpu::BlendState { color: part(&blend.color), alpha: part(&blend.alpha) }),
                write_mask: wgpu::ColorWrites::from_bits_retain(target.mask),
            })
        })
        .collect::<Vec<_>>();
    let face = |face: &Face| wgpu::StencilFaceState { compare: face.compare, fail_op: face.fail, depth_fail_op: face.depth_fail, pass_op: face.pass };
    card.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&whole),
        vertex: wgpu::VertexState {
            module: &modules[plan.vertex_module],
            entry_point: Some(&plan.vertex_entry),
            compilation_options: Default::default(),
            buffers: &streams,
        },
        primitive: wgpu::PrimitiveState {
            topology: plan.topology,
            strip_index_format: some_word(&plan.strip),
            front_face: plan.front_face,
            cull_mode: some_word(if plan.cull == "none" { "" } else { &plan.cull }),
            unclipped_depth: plan.unclipped_depth,
            ..Default::default()
        },
        depth_stencil: plan.depth.first().map(|depth| wgpu::DepthStencilState {
            format: depth.format,
            depth_write_enabled: Some(depth.write),
            depth_compare: Some(depth.compare),
            stencil: wgpu::StencilState { front: face(&depth.front), back: face(&depth.back), read_mask: depth.read_mask, write_mask: depth.write_mask },
            bias: wgpu::DepthBiasState { constant: depth.bias, slope_scale: depth.bias_slope, clamp: depth.bias_clamp },
        }),
        multisample: wgpu::MultisampleState { count: plan.samples, mask: plan.sample_mask, alpha_to_coverage_enabled: plan.alpha_to_coverage },
        fragment: Some(wgpu::FragmentState {
            module: &modules[plan.fragment_module],
            entry_point: Some(&plan.fragment_entry),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Writes every drawn colour as FORMAT.bin, rows without padding, as z5 does.
pub fn draw(card: &Card, folder: &Path, out: &Path) -> Answer<()> {
    let scene: Scene = serde_json::from_slice(&fs::read(folder.join("scene.json"))?)?;
    let device = &card.device;
    let mut buffers = Vec::new();
    for plan in &scene.buffers {
        let usage = wgpu::BufferUsages::from_bits_truncate(plan.usage) | wgpu::BufferUsages::COPY_DST;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: plan.size, usage, mapped_at_creation: false });
        card.queue.write_buffer(&buffer, 0, &fs::read(folder.join(&plan.file))?);
        buffers.push(buffer);
    }
    let textures = scene.textures.iter().map(|plan| image(card, folder, plan)).collect::<Answer<Vec<_>>>()?;
    let views = scene
        .views
        .iter()
        .map(|view| {
            textures[view.texture].create_view(&wgpu::TextureViewDescriptor {
                format: Some(view.format),
                dimension: Some(view.dimension),
                aspect: view.aspect,
                base_mip_level: view.base_mip,
                mip_level_count: Some(view.mips),
                base_array_layer: view.base_layer,
                array_layer_count: Some(view.layers),
                ..Default::default()
            })
        })
        .collect::<Vec<_>>();
    let samplers = scene
        .samplers
        .iter()
        .map(|plan| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: None,
                address_mode_u: plan.address[0],
                address_mode_v: plan.address[1],
                address_mode_w: plan.address[2],
                mag_filter: plan.mag,
                min_filter: plan.min,
                mipmap_filter: plan.mip,
                lod_min_clamp: plan.lod_min,
                lod_max_clamp: plan.lod_max,
                compare: some_word(&plan.compare),
                anisotropy_clamp: plan.anisotropy,
                border_color: some_word(&plan.border),
            })
        })
        .collect::<Vec<_>>();
    let mut modules = Vec::new();
    for file in &scene.modules {
        let source = wgpu::ShaderSource::Wgsl(Cow::Owned(fs::read_to_string(folder.join(file))?));
        modules.push(device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source }));
    }
    let groups = scene
        .groups
        .iter()
        .map(|group| {
            let entries = group
                .entries
                .iter()
                .map(|entry| wgpu::BindGroupEntry {
                    binding: entry.binding,
                    resource: match entry.kind.as_str() {
                        "buffer" => wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buffers[entry.at], offset: entry.offset, size: std::num::NonZeroU64::new(entry.size) }),
                        "view" => wgpu::BindingResource::TextureView(&views[entry.at]),
                        "sampler" => wgpu::BindingResource::Sampler(&samplers[entry.at]),
                        kind => panic!("nothing is bound as {kind}"),
                    },
                })
                .collect::<Vec<_>>();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layout(card, &group.layout), entries: &entries })
        })
        .collect::<Vec<_>>();
    let pipelines = scene.pipelines.iter().map(|plan| pipeline(card, plan, &modules)).collect::<Vec<_>>();
    let mut encoder = device.create_command_encoder(&Default::default());
    for plan in &scene.passes {
        let colors = plan
            .color
            .iter()
            .map(|color| {
                let [r, g, b, a] = color.clear;
                let load = if color.load == "clear" { wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }) } else { wgpu::LoadOp::Load };
                Some(wgpu::RenderPassColorAttachment { view: &views[color.view], depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: color.store } })
            })
            .collect::<Vec<_>>();
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &colors,
            depth_stencil_attachment: plan.depth.first().map(|depth| wgpu::RenderPassDepthStencilAttachment {
                view: &views[depth.view],
                depth_ops: Some(wgpu::Operations {
                    load: if depth.depth_load == "clear" { wgpu::LoadOp::Clear(depth.depth_clear) } else { wgpu::LoadOp::Load },
                    store: depth.depth_store,
                }),
                stencil_ops: Some(wgpu::Operations {
                    load: if depth.stencil_load == "clear" { wgpu::LoadOp::Clear(depth.stencil_clear) } else { wgpu::LoadOp::Load },
                    store: depth.stencil_store,
                }),
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        for c in &plan.commands {
            let span = || buffers[c.at].slice(c.offset..c.offset + c.size);
            match c.kind.as_str() {
                "pipeline" => pass.set_pipeline(&pipelines[c.at]),
                "group" => pass.set_bind_group(c.slot, &groups[c.at], &c.offsets),
                "blend" => pass.set_blend_constant(wgpu::Color { r: c.color[0], g: c.color[1], b: c.color[2], a: c.color[3] }),
                "stencil" => pass.set_stencil_reference(c.reference),
                "index" => pass.set_index_buffer(span(), word(&c.format)),
                "vertex" => pass.set_vertex_buffer(c.slot, span()),
                "draw" => pass.draw(c.first..c.first + c.count, c.first_instance..c.first_instance + c.instances),
                "draw_indexed" => pass.draw_indexed(c.first..c.first + c.count, c.base, c.first_instance..c.first_instance + c.instances),
                kind => panic!("no command {kind}"),
            }
        }
    }
    card.queue.submit([encoder.finish()]);
    for (plan, texture) in scene.textures.iter().zip(&textures) {
        if !plan.drawn || plan.format.has_depth_aspect() {
            continue;
        }
        let name = serde_json::to_string(&plan.format)?.replace('"', "");
        fs::write(out.join(format!("{name}.bin")), texels_of(card, texture))?;
        println!("frame {name} {}x{}", plan.size[0], plan.size[1]);
    }
    Ok(())
}

fn texels_of(card: &Card, texture: &wgpu::Texture) -> Vec<u8> {
    let row = texture.width() * texture.format().block_copy_size(None).unwrap();
    let padded = row.next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buffer = card.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(padded) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = card.device.create_command_encoder(&Default::default());
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(padded), rows_per_image: Some(texture.height()) };
    encoder.copy_texture_to_buffer(texture.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, texture.size());
    card.queue.submit([encoder.finish()]);
    crate::read(card, &buffer).chunks(padded as usize).flat_map(|line| line[..row as usize].to_vec()).collect()
}

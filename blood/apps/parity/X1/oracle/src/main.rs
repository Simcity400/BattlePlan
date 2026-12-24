use std::{borrow::Cow, error::Error, fs, io::Write as _, path::Path};
use viewer_gpu::gpu_contract::{self, AdapterCandidate};

mod cost;
mod frame;
#[cfg(windows)]
#[path = "../../app-runtime/src/graphics_log.rs"]
mod graphics_log;
mod plan;
use plan::{Bound, Case, Command, Step};

type Answer<T> = Result<T, Box<dyn Error>>;

struct Card {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
}

fn open(window: Option<&dyn Fn(&wgpu::Instance) -> Result<wgpu::Surface<'static>, String>>) -> Result<(Card, Option<wgpu::Surface<'static>>), String> {
    let probe = |backends: wgpu::Backends| {
        let instance = shader_pipeline::gpu::instance_for(backends);
        let surface = window.map(|make| make(&instance)).transpose()?;
        let adapters = pollster::block_on(instance.enumerate_adapters(backends));
        let adapter = gpu_contract::select_adapter(&adapters, surface.as_ref()).map_err(|error| error.to_string())?;
        Ok((surface, adapter))
    };
    let (surface, adapter) = if !cfg!(windows) || shader_pipeline::gpu::backend_overridden() {
        probe(wgpu::Backends::all())?
    } else {
        shader_pipeline::gpu::vulkan_then_dx12(probe, |found| found.1.get_info().device_type == wgpu::DeviceType::Cpu)?
    };
    let descriptor = gpu_contract::device_descriptor(&adapter);
    let (device, queue) = pollster::block_on(adapter.request_device(&descriptor)).map_err(|error| format!("Couldn’t use the graphics device: {error}"))?;
    Ok((Card { adapter, device, queue }, surface))
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len() / 2).map(|at| u8::from_str_radix(&text[at * 2..at * 2 + 2], 16).unwrap()).collect()
}

struct Made {
    buffers: Vec<wgpu::Buffer>,
    textures: Vec<wgpu::Texture>,
    views: Vec<wgpu::TextureView>,
    groups: Vec<wgpu::BindGroup>,
    renders: Vec<wgpu::RenderPipeline>,
    computes: Vec<wgpu::ComputePipeline>,
    queries: Vec<wgpu::QuerySet>,
}

fn stages(words: &[String]) -> wgpu::ShaderStages {
    words.iter().fold(wgpu::ShaderStages::NONE, |all, word| {
        all | match word.as_str() {
            "vertex" => wgpu::ShaderStages::VERTEX,
            "fragment" => wgpu::ShaderStages::FRAGMENT,
            "compute" => wgpu::ShaderStages::COMPUTE,
            _ => panic!("no stage {word}"),
        }
    })
}

fn sample_type(word: &str) -> wgpu::TextureSampleType {
    match word {
        "float" => wgpu::TextureSampleType::Float { filterable: true },
        "unfilterable-float" => wgpu::TextureSampleType::Float { filterable: false },
        "depth" => wgpu::TextureSampleType::Depth,
        "sint" => wgpu::TextureSampleType::Sint,
        "uint" => wgpu::TextureSampleType::Uint,
        _ => panic!("no sample type {word}"),
    }
}

fn sampler_type(word: &str) -> wgpu::SamplerBindingType {
    match word {
        "filtering" => wgpu::SamplerBindingType::Filtering,
        "non-filtering" => wgpu::SamplerBindingType::NonFiltering,
        "comparison" => wgpu::SamplerBindingType::Comparison,
        _ => panic!("no sampler type {word}"),
    }
}

fn slot(slot: &plan::Slot) -> wgpu::BindGroupLayoutEntry {
    let buffer = |ty| wgpu::BindingType::Buffer { ty, has_dynamic_offset: slot.moves, min_binding_size: std::num::NonZeroU64::new(slot.size) };
    wgpu::BindGroupLayoutEntry {
        binding: slot.binding,
        visibility: stages(&slot.stages),
        ty: match slot.kind.as_str() {
            "uniform" => buffer(wgpu::BufferBindingType::Uniform),
            "storage" => buffer(wgpu::BufferBindingType::Storage { read_only: true }),
            "written" => buffer(wgpu::BufferBindingType::Storage { read_only: false }),
            "texture" => wgpu::BindingType::Texture {
                sample_type: sample_type(&slot.sample),
                view_dimension: slot.dimension.unwrap(),
                multisampled: slot.multisampled,
            },
            "storage-texture" => wgpu::BindingType::StorageTexture {
                access: match slot.access.as_str() {
                    "write-only" => wgpu::StorageTextureAccess::WriteOnly,
                    "read-only" => wgpu::StorageTextureAccess::ReadOnly,
                    "read-write" => wgpu::StorageTextureAccess::ReadWrite,
                    word => panic!("no access {word}"),
                },
                format: slot.format.unwrap(),
                view_dimension: slot.dimension.unwrap(),
            },
            "sampler" => wgpu::BindingType::Sampler(sampler_type(&slot.sampler)),
            word => panic!("no binding {word}"),
        },
        count: None,
    }
}

fn texture_usage(words: &[String]) -> wgpu::TextureUsages {
    words.iter().fold(wgpu::TextureUsages::empty(), |all, word| {
        all | match word.as_str() {
            "copy-src" => wgpu::TextureUsages::COPY_SRC,
            "copy-dst" => wgpu::TextureUsages::COPY_DST,
            "texture" => wgpu::TextureUsages::TEXTURE_BINDING,
            "storage" => wgpu::TextureUsages::STORAGE_BINDING,
            "render" => wgpu::TextureUsages::RENDER_ATTACHMENT,
            _ => panic!("no texture usage {word}"),
        }
    })
}

fn texture(card: &Card, plan: &plan::Texture) -> wgpu::Texture {
    let made = card.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent(plan.size),
        mip_level_count: plan.mips,
        sample_count: plan.samples,
        dimension: plan.dimension,
        format: plan.format,
        usage: texture_usage(&plan.usage),
        view_formats: &plan.view_formats,
    });
    for part in &plan.fill {
        card.queue.write_texture(
            texels(&made, &part.at),
            &hex(&part.data),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(part.row), rows_per_image: Some(part.rows) },
            extent(part.size),
        );
    }
    made
}

fn extent([width, height, depth_or_array_layers]: [u32; 3]) -> wgpu::Extent3d {
    wgpu::Extent3d { width, height, depth_or_array_layers }
}

fn texels<'a>(texture: &'a wgpu::Texture, at: &plan::Texels) -> wgpu::TexelCopyTextureInfo<'a> {
    let [x, y, z] = at.origin;
    wgpu::TexelCopyTextureInfo { texture, mip_level: at.mip, origin: wgpu::Origin3d { x, y, z }, aspect: at.aspect }
}

fn render(card: &Card, plan: &plan::Render, layouts: &[wgpu::BindGroupLayout], modules: &[wgpu::ShaderModule]) -> wgpu::RenderPipeline {
    let groups = plan.layouts.iter().map(|&at| Some(&layouts[at])).collect::<Vec<_>>();
    let layout = card.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &groups, immediate_size: 0 });
    let streams = plan
        .streams
        .iter()
        .map(|stream| Some(wgpu::VertexBufferLayout { array_stride: stream.stride, step_mode: stream.step, attributes: &stream.attributes }))
        .collect::<Vec<_>>();
    let targets = plan
        .targets
        .iter()
        .map(|target| {
            Some(wgpu::ColorTargetState { format: target.format, blend: target.blend, write_mask: wgpu::ColorWrites::from_bits_retain(target.mask) })
        })
        .collect::<Vec<_>>();
    card.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&layout),
        vertex: wgpu::VertexState { module: &modules[plan.module], entry_point: Some(&plan.vertex), compilation_options: Default::default(), buffers: &streams },
        primitive: wgpu::PrimitiveState {
            topology: plan.topology,
            strip_index_format: plan.strip,
            front_face: plan.front,
            cull_mode: plan.cull,
            unclipped_depth: plan.unclipped,
            ..Default::default()
        },
        depth_stencil: plan.depth.as_ref().map(|depth| wgpu::DepthStencilState {
            format: depth.format,
            depth_write_enabled: Some(depth.write),
            depth_compare: Some(depth.compare),
            stencil: wgpu::StencilState { front: depth.front, back: depth.back, read_mask: depth.read_mask, write_mask: depth.write_mask },
            bias: wgpu::DepthBiasState { constant: depth.bias, slope_scale: depth.bias_slope, clamp: depth.bias_clamp },
        }),
        multisample: wgpu::MultisampleState { count: plan.samples, mask: plan.sample_mask, alpha_to_coverage_enabled: plan.alpha_to_coverage },
        fragment: (!plan.fragment.is_empty()).then(|| wgpu::FragmentState {
            module: &modules[plan.module],
            entry_point: Some(&plan.fragment),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn make(card: &Card, case: &Case, shaders: &[String]) -> Made {
    let device = &card.device;
    let buffers = case
        .buffers
        .iter()
        .map(|plan| {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: plan.size,
                usage: plan.usage.iter().fold(wgpu::BufferUsages::COPY_DST, |all, word| {
                    all | match word.as_str() {
                        "copy-src" => wgpu::BufferUsages::COPY_SRC,
                        "index" => wgpu::BufferUsages::INDEX,
                        "vertex" => wgpu::BufferUsages::VERTEX,
                        "uniform" => wgpu::BufferUsages::UNIFORM,
                        "storage" => wgpu::BufferUsages::STORAGE,
                        "indirect" => wgpu::BufferUsages::INDIRECT,
                        "query-resolve" => wgpu::BufferUsages::QUERY_RESOLVE,
                        _ => panic!("no buffer usage {word}"),
                    }
                }),
                mapped_at_creation: false,
            });
            if !plan.data.is_empty() {
                card.queue.write_buffer(&buffer, plan.at, &hex(&plan.data));
            }
            buffer
        })
        .collect::<Vec<_>>();
    let textures = case.textures.iter().map(|plan| texture(card, plan)).collect::<Vec<_>>();
    let views = case
        .views
        .iter()
        .map(|view| {
            textures[view.texture].create_view(&wgpu::TextureViewDescriptor {
                label: None,
                format: Some(view.format),
                dimension: Some(view.dimension),
                usage: (!view.usage.is_empty()).then(|| texture_usage(&view.usage)),
                aspect: view.aspect,
                base_mip_level: view.base_mip,
                mip_level_count: Some(view.mips),
                base_array_layer: view.base_layer,
                array_layer_count: Some(view.layers),
            })
        })
        .collect::<Vec<_>>();
    let samplers = case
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
                compare: plan.compare,
                anisotropy_clamp: plan.anisotropy,
                border_color: plan.border,
            })
        })
        .collect::<Vec<_>>();
    let layouts = case
        .layouts
        .iter()
        .map(|slots| device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &slots.iter().map(slot).collect::<Vec<_>>() }))
        .collect::<Vec<_>>();
    let groups = case
        .groups
        .iter()
        .map(|group| {
            let entries = group
                .entries
                .iter()
                .map(|entry| wgpu::BindGroupEntry {
                    binding: entry.binding,
                    resource: match entry.kind {
                        Bound::Buffer => wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &buffers[entry.at],
                            offset: entry.offset,
                            size: std::num::NonZeroU64::new(entry.size),
                        }),
                        Bound::View => wgpu::BindingResource::TextureView(&views[entry.at]),
                        Bound::Sampler => wgpu::BindingResource::Sampler(&samplers[entry.at]),
                    },
                })
                .collect::<Vec<_>>();
            device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout: &layouts[group.layout], entries: &entries })
        })
        .collect();
    let modules = case
        .modules
        .iter()
        .map(|&at| device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(&shaders[at])) }))
        .collect::<Vec<_>>();
    let renders = case.renders.iter().map(|plan| render(card, plan, &layouts, &modules)).collect();
    let computes = case
        .computes
        .iter()
        .map(|plan| {
            let groups = plan.layouts.iter().map(|&at| Some(&layouts[at])).collect::<Vec<_>>();
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &groups, immediate_size: 0 });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&layout),
                module: &modules[plan.module],
                entry_point: Some(&plan.entry),
                compilation_options: Default::default(),
                cache: None,
            })
        })
        .collect();
    let queries =
        case.queries.iter().map(|&count| device.create_query_set(&wgpu::QuerySetDescriptor { label: None, ty: wgpu::QueryType::Occlusion, count })).collect();
    Made { buffers, textures, views, groups, renders, computes, queries }
}

fn span<'a>(made: &'a Made, command: &Command) -> wgpu::BufferSlice<'a> {
    let buffer = &made.buffers[command.at];
    if command.size == 0 { buffer.slice(command.offset..) } else { buffer.slice(command.offset..command.offset + command.size) }
}

fn play(made: &Made, pass: &mut wgpu::RenderPass<'_>, command: &Command) {
    let (n, f) = (&command.numbers, &command.floats);
    match command.what.as_str() {
        "pipeline" => pass.set_pipeline(&made.renders[command.at]),
        "group" => pass.set_bind_group(command.slot, &made.groups[command.at], &command.offsets),
        "vertex" => pass.set_vertex_buffer(command.slot, span(made, command)),
        "index" => pass.set_index_buffer(span(made, command), command.format.unwrap()),
        "blend" => pass.set_blend_constant(wgpu::Color { r: f[0].into(), g: f[1].into(), b: f[2].into(), a: f[3].into() }),
        "stencil" => pass.set_stencil_reference(n[0]),
        "scissor" => pass.set_scissor_rect(n[0], n[1], n[2], n[3]),
        "viewport" => pass.set_viewport(f[0], f[1], f[2], f[3], f[4], f[5]),
        "draw" => pass.draw(n[2]..n[2] + n[0], n[3]..n[3] + n[1]),
        "draw-indexed" => pass.draw_indexed(n[2]..n[2] + n[0], command.base, n[3]..n[3] + n[1]),
        "draw-indirect" => pass.draw_indirect(&made.buffers[command.at], command.offset),
        "draw-indexed-indirect" => pass.draw_indexed_indirect(&made.buffers[command.at], command.offset),
        "begin-count" => pass.begin_occlusion_query(n[0]),
        "end-count" => pass.end_occlusion_query(),
        word => panic!("no command {word}"),
    }
}

fn compute(made: &Made, pass: &mut wgpu::ComputePass<'_>, command: &Command) {
    let n = &command.numbers;
    match command.what.as_str() {
        "pipeline" => pass.set_pipeline(&made.computes[command.at]),
        "group" => pass.set_bind_group(command.slot, &made.groups[command.at], &command.offsets),
        "dispatch" => pass.dispatch_workgroups(n[0], n[1], n[2]),
        "dispatch-indirect" => pass.dispatch_workgroups_indirect(&made.buffers[command.at], command.offset),
        word => panic!("no command {word}"),
    }
}

fn step(made: &Made, encoder: &mut wgpu::CommandEncoder, step: &Step) {
    match step {
        Step::Render { colors, depth, queries, commands } => {
            let colors = colors
                .iter()
                .map(|color| {
                    let [r, g, b, a] = color.clear;
                    Some(wgpu::RenderPassColorAttachment {
                        view: &made.views[color.view],
                        depth_slice: None,
                        resolve_target: color.resolve.map(|at| &made.views[at]),
                        ops: wgpu::Operations {
                            load: if color.load == "clear" { wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }) } else { wgpu::LoadOp::Load },
                            store: color.store,
                        },
                    })
                })
                .collect::<Vec<_>>();
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &colors,
                depth_stencil_attachment: depth.as_ref().map(|depth| wgpu::RenderPassDepthStencilAttachment {
                    view: &made.views[depth.view],
                    depth_ops: depth.has_depth.then(|| wgpu::Operations {
                        load: if depth.depth_load == "clear" { wgpu::LoadOp::Clear(depth.depth_clear) } else { wgpu::LoadOp::Load },
                        store: depth.depth_store,
                    }),
                    stencil_ops: depth.has_stencil.then(|| wgpu::Operations {
                        load: if depth.stencil_load == "clear" { wgpu::LoadOp::Clear(depth.stencil_clear) } else { wgpu::LoadOp::Load },
                        store: depth.stencil_store,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: queries.map(|at| &made.queries[at]),
                multiview_mask: None,
            });
            for command in commands {
                play(made, &mut pass, command);
            }
        }
        Step::Compute { commands } => {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            for command in commands {
                compute(made, &mut pass, command);
            }
        }
        Step::CopyBuffer { from, from_at, to, to_at, bytes } => encoder.copy_buffer_to_buffer(&made.buffers[*from], *from_at, &made.buffers[*to], *to_at, *bytes),
        Step::BufferToTexture { buffer, offset, row, rows, texture, at, size } => {
            let layout = wgpu::TexelCopyBufferLayout { offset: *offset, bytes_per_row: Some(*row), rows_per_image: Some(*rows) };
            encoder.copy_buffer_to_texture(wgpu::TexelCopyBufferInfo { buffer: &made.buffers[*buffer], layout }, texels(&made.textures[*texture], at), extent(*size));
        }
        Step::TextureToBuffer { buffer, offset, row, rows, texture, at, size } => {
            let layout = wgpu::TexelCopyBufferLayout { offset: *offset, bytes_per_row: Some(*row), rows_per_image: Some(*rows) };
            encoder.copy_texture_to_buffer(texels(&made.textures[*texture], at), wgpu::TexelCopyBufferInfo { buffer: &made.buffers[*buffer], layout }, extent(*size));
        }
        Step::TextureToTexture { texture, at, into, into_at, size } => {
            encoder.copy_texture_to_texture(texels(&made.textures[*texture], at), texels(&made.textures[*into], into_at), extent(*size));
        }
        Step::Resolve { set, first, count, to, to_at } => {
            encoder.resolve_query_set(&made.queries[*set], *first..*first + *count, &made.buffers[*to], *to_at);
        }
        Step::NextList => unreachable!(),
    }
}

fn read(card: &Card, buffer: &wgpu::Buffer) -> Vec<u8> {
    let staging = card.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: buffer.size(),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = card.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(buffer, 0, &staging, 0, buffer.size());
    card.queue.submit([encoder.finish()]);
    staging.slice(..).map_async(wgpu::MapMode::Read, |_| ());
    card.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    staging.slice(..).get_mapped_range().unwrap().to_vec()
}

fn run(card: &Card, case: &Case, shaders: &[String]) -> Result<Vec<u8>, String> {
    let memory = card.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    let validation = card.device.push_error_scope(wgpu::ErrorFilter::Validation);
    let made = make(card, case, shaders);
    let lists = case.steps.split(|one| matches!(one, Step::NextList)).map(|steps| {
        let mut encoder = card.device.create_command_encoder(&Default::default());
        for one in steps {
            step(&made, &mut encoder, one);
        }
        encoder.finish()
    });
    card.queue.submit(lists.collect::<Vec<_>>());
    match pollster::block_on(validation.pop()).or(pollster::block_on(memory.pop())) {
        Some(error) => Err(error.to_string()),
        None => Ok(case.read.iter().flat_map(|&at| read(card, &made.buffers[at])).collect()),
    }
}

fn cases(card: &Card, plans: &Path, out: &Path) -> Answer<()> {
    let sheet: plan::Sheet = serde_json::from_slice(&fs::read(plans)?)?;
    let (mut words, mut bytes) = (String::new(), fs::File::create(out.join("answers.bin"))?);
    for case in &sheet.cases {
        match run(card, case, &sheet.shaders) {
            Ok(found) => {
                bytes.write_all(&found)?;
                words += &format!("{} drew {}\n", case.name, found.len());
            }
            Err(why) => words += &format!("{} refused {}\n", case.name, serde_json::to_string(&why)?),
        }
    }
    fs::write(out.join("answers.txt"), words)?;
    Ok(())
}

fn spirv(plans: &Path, out: &Path, points: bool) -> Answer<()> {
    use wgpu::naga::{back::spv, front::wgsl, proc, valid};
    let sheet: plan::Sheet = serde_json::from_slice(&fs::read(plans)?)?;
    let options = spv::Options {
        flags: if points { spv::WriterFlags::FORCE_POINT_SIZE } else { spv::WriterFlags::empty() },
        bounds_check_policies: proc::BoundsCheckPolicies {
            index: proc::BoundsCheckPolicy::Restrict,
            buffer: proc::BoundsCheckPolicy::Restrict,
            image_load: proc::BoundsCheckPolicy::Restrict,
            binding_array: proc::BoundsCheckPolicy::Unchecked,
        },
        zero_initialize_workgroup_memory: spv::ZeroInitializeWorkgroupMemoryMode::Polyfill,
        force_loop_bounding: true,
        ..Default::default()
    };
    for (at, code) in sheet.shaders.iter().enumerate() {
        let module = wgsl::parse_str(code)?;
        let info = valid::Validator::new(valid::ValidationFlags::all(), valid::Capabilities::all()).validate(&module)?;
        let words = spv::write_vec(&module, &info, &options, None)?;
        fs::write(out.join(format!("{at}.spv")), words.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<_>>())?;
    }
    Ok(())
}

fn told(card: &Card) {
    let (info, limits, features) = (card.adapter.get_info(), card.device.limits(), card.device.features());
    println!("name {}", info.name);
    println!("kind {:?} backend {:?} vendor {} device {}", info.device_type, info.backend, info.vendor, info.device);
    println!("driver {} / {}", info.driver, info.driver_info);
    println!("limits {} {} {}", limits.max_texture_dimension_2d, limits.max_buffer_size, limits.max_storage_buffer_binding_size);
    println!("tick {}", card.queue.get_timestamp_period().to_bits());
    println!(
        "features {} {} {} {} {} {}",
        features.contains(wgpu::Features::TEXTURE_COMPRESSION_BC),
        features.contains(wgpu::Features::FLOAT32_FILTERABLE),
        features.contains(wgpu::Features::DUAL_SOURCE_BLENDING),
        features.contains(wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES),
        features.contains(wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER),
        features.contains(wgpu::Features::PIPELINE_CACHE)
    );
    println!("samples {:?}", gpu_contract::sample_counts(&card.adapter, card.device.features()));
    let each = [
        wgpu::TextureFormat::Rgba8Unorm,
        wgpu::TextureFormat::Rgba8Uint,
        wgpu::TextureFormat::R32Float,
        wgpu::TextureFormat::Rgba32Float,
        wgpu::TextureFormat::Depth32Float,
    ]
    .map(|format| {
        let flags = card.adapter.get_texture_format_features(format).flags;
        let joins = format.has_depth_aspect() || flags.contains(wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE);
        let counts = [1, 2, 4, 8].into_iter().filter(|&count| count == 1 || flags.sample_count_supported(count) && joins);
        counts.map(|count| count.to_string()).collect::<Vec<_>>().join(" ")
    });
    println!("samples of each: {}", each.join(", "));
    for missing in gpu_contract::device_requirements(card.adapter.features()) {
        println!("lacks {missing}");
    }
}

fn cached(card: &Card, sheet: &plan::Sheet, cache: Option<&wgpu::PipelineCache>) {
    for (at, code) in sheet.kept.iter().enumerate() {
        let module = card.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(code)) });
        let layout = card.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[], immediate_size: 0 });
        if at % 2 == 0 {
            let _ = card.device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: None,
                layout: Some(&layout),
                module: &module,
                entry_point: Some("work"),
                compilation_options: Default::default(),
                cache,
            });
        } else {
            let _ = card.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(&layout),
                vertex: wgpu::VertexState { module: &module, entry_point: Some("corners"), compilation_options: Default::default(), buffers: &[] },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("paint"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
                }),
                multiview_mask: None,
                cache,
            });
        }
    }
}

fn cache(card: &Card, plans: &Path, out: &Path) -> Answer<()> {
    let sheet: plan::Sheet = serde_json::from_slice(&fs::read(plans)?)?;
    if !card.device.features().contains(wgpu::Features::PIPELINE_CACHE) {
        println!("cache none");
        return Ok(());
    }
    let make = |data: Option<&[u8]>| unsafe {
        card.device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label: None, data, fallback: true })
    };
    let size = |cache: &wgpu::PipelineCache| cache.get_data().map_or(0, |data| data.len());
    let given = |data: &[u8]| {
        let scope = card.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let made = make(Some(data));
        match pollster::block_on(scope.pop()) {
            Some(error) => format!("refused: {}", error.to_string().trim().lines().last().unwrap().trim()),
            None => size(&made).to_string(),
        }
    };
    println!("cache new {}", size(&make(None)));
    let filled = make(None);
    cached(card, &sheet, Some(&filled));
    let data = filled.get_data().unwrap_or_default();
    println!("cache filled {}", data.len());
    println!("cache again {}", size(&make(Some(&data))));
    let mut damaged = data.clone();
    damaged[20] ^= 0x40;
    println!("cache of another card {}", given(&damaged));
    println!("cache cut {}", given(&data[..10]));
    let mut other = data.clone();
    *other.last_mut().unwrap() ^= 0x40;
    println!("cache damaged at its end {}", given(&other));
    fs::write(out, data)?;
    Ok(())
}

fn memory(card: &Card) {
    let device = &card.device;
    let buffers = [100, 5_000, 70_000, 3 << 20, 9 << 20].map(|size| {
        device.create_buffer(&wgpu::BufferDescriptor { label: Some("held"), size, usage: wgpu::BufferUsages::STORAGE, mapped_at_creation: false })
    });
    let textures = [64, 500, 2048].map(|side| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: Some("picture"),
            size: extent([side, side, 1]),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
    });
    match device.generate_allocator_report() {
        Some(report) => {
            println!("memory {} of {}", report.total_allocated_bytes, report.total_reserved_bytes);
            let mut pieces = report.allocations.iter().map(|piece| format!("{} {}", piece.name, piece.size)).collect::<Vec<_>>();
            pieces.sort();
            println!("pieces {}", pieces.join(", "));
        }
        None => println!("memory unknown"),
    }
    drop((buffers, textures));
}

fn offers(card: &Card, surface: &wgpu::Surface<'_>) {
    let offered = surface.get_capabilities(&card.adapter);
    let word = |format: &wgpu::TextureFormat| serde_json::to_string(format).unwrap().replace(['"', '-'], "");
    println!("window formats {}", offered.formats.iter().map(word).collect::<Vec<_>>().join(" "));
    println!("window presents {}", offered.present_modes.iter().map(|mode| format!("{mode:?}")).collect::<Vec<_>>().join(" "));
    println!("window usages {}", offered.usages.bits() & 0x1f);
    println!("window format {}", egui_wgpu::preferred_framebuffer_format(&offered.formats).map_or("none".to_owned(), |format| word(&format)));
}

#[cfg(windows)]
fn configuration(card: &Card, surface: &wgpu::Surface<'_>, width: u32, height: u32) -> wgpu::SurfaceConfiguration {
    let format = egui_wgpu::preferred_framebuffer_format(&surface.get_capabilities(&card.adapter).formats).unwrap();
    let mut asked = surface.get_default_config(&card.adapter, width, height).unwrap();
    asked.format = format;
    asked.present_mode = wgpu::PresentMode::Fifo;
    asked
}

#[cfg(windows)]
fn next_word(surface: &wgpu::Surface<'_>) -> &'static str {
    match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(_) => "success",
        wgpu::CurrentSurfaceTexture::Suboptimal(_) => "suboptimal",
        wgpu::CurrentSurfaceTexture::Timeout => "timeout",
        wgpu::CurrentSurfaceTexture::Occluded => "occluded",
        wgpu::CurrentSurfaceTexture::Outdated => "outdated",
        wgpu::CurrentSurfaceTexture::Lost => "lost",
        wgpu::CurrentSurfaceTexture::Validation => "validation",
    }
}

#[cfg(windows)]
fn show(card: &Card, picture: wgpu::SurfaceTexture, red: f64) {
    show_in(card, picture, wgpu::Color { r: red, g: 0.2, b: 0.3, a: 1.0 });
}

#[cfg(windows)]
fn show_in(card: &Card, picture: wgpu::SurfaceTexture, color: wgpu::Color) {
    let view = picture.texture.create_view(&Default::default());
    let mut encoder = card.device.create_command_encoder(&Default::default());
    let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(color), store: wgpu::StoreOp::Store };
    let attachment = wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops };
    drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor { color_attachments: &[Some(attachment)], ..Default::default() }));
    card.queue.submit([encoder.finish()]);
    card.queue.present(picture);
}

#[cfg(windows)]
fn resized(card: &Card, surface: &wgpu::Surface<'_>) {
    surface.configure(&card.device, &configuration(card, surface, 320, 200));
    for red in [0.1, 0.5, 0.9] {
        if let wgpu::CurrentSurfaceTexture::Success(picture) | wgpu::CurrentSurfaceTexture::Suboptimal(picture) = surface.get_current_texture() {
            show(card, picture, red);
        }
    }
    window::resize(500, 300);
    let first = next_word(surface);
    surface.configure(&card.device, &configuration(card, surface, 500, 300));
    println!("window after a resize: {first}, then {}", next_word(surface));
}

#[cfg(windows)]
fn broken(card: &Card, surface: &wgpu::Surface<'_>) {
    let asked = configuration(card, surface, 320, 200);
    surface.configure(&card.device, &asked);
    if let wgpu::CurrentSurfaceTexture::Success(picture) | wgpu::CurrentSurfaceTexture::Suboptimal(picture) = surface.get_current_texture() {
        window::close();
        show(card, picture, 0.0);
    }
    let mut shown_word = || match surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(picture) => {
            show(card, picture, 0.0);
            "success"
        }
        wgpu::CurrentSurfaceTexture::Suboptimal(picture) => {
            show(card, picture, 0.0);
            "suboptimal"
        }
        _ => next_word(surface),
    };
    println!("the next pictures of a window that is gone: {}, {}", shown_word(), shown_word());
    let scope = card.device.push_error_scope(wgpu::ErrorFilter::Validation);
    surface.configure(&card.device, &asked);
    match pollster::block_on(scope.pop()) {
        Some(error) => println!("{}", graphics_log::told(&error.to_string())),
        None => println!("it was set up all the same"),
    }
}

#[cfg(windows)]
fn seen(card: &Card, surface: &wgpu::Surface<'_>) {
    surface.configure(&card.device, &configuration(card, surface, 320, 200));
    let paint = |red: f64, green: f64| {
        if let wgpu::CurrentSurfaceTexture::Success(picture) | wgpu::CurrentSurfaceTexture::Suboptimal(picture) = surface.get_current_texture() {
            show_in(card, picture, wgpu::Color { r: red, g: green, b: 0.0, a: 1.0 });
        }
    };
    let soon = |wanted: &str| {
        for _ in 0..100 {
            if window::middle() == wanted {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        window::middle()
    };
    paint(0.8, 0.0);
    let red = soon("cc0000");
    std::thread::sleep(std::time::Duration::from_millis(500));
    let still = window::middle();
    paint(0.0, 0.8);
    println!("seen {red}, half a second later {still}, and then {}", soon("00cc00"));
}

fn choose(plans: &Path) -> Answer<()> {
    let sheet: plan::Sheet = serde_json::from_slice(&fs::read(plans)?)?;
    for choice in &sheet.choices {
        let candidates = choice
            .candidates
            .iter()
            .map(|one| AdapterCandidate {
                name: one.name.clone(),
                device_type: one.kind,
                backend: one.backend,
                compute: one.compute,
                textures: one.textures,
                presents: one.presents,
            })
            .collect::<Vec<_>>();
        match gpu_contract::choose_adapter(&candidates, choice.power) {
            Ok(at) => println!("{at}"),
            Err(why) => println!("{why}"),
        }
    }
    Ok(())
}

#[cfg(windows)]
mod window;

fn main() -> Answer<()> {
    let words = std::env::args().skip(1).collect::<Vec<_>>();
    let path = |at: usize| Path::new(&words[at]);
    if words[0] == "choose" {
        return choose(path(1));
    }
    if words[0] == "cost" {
        return cost::cost(path(1));
    }
    if words[0] == "spirv" {
        return spirv(path(1), path(2), words[3] == "points");
    }
    #[cfg(windows)]
    if words[0] == "window" || words[0] == "broken" || words[0] == "seen" {
        graphics_log::listen();
        let make = |instance: &wgpu::Instance| if words[0] == "seen" { window::far_out(instance) } else { window::hidden(instance) };
        match open(Some(&make)) {
            Ok((card, surface)) if words[0] == "seen" => seen(&card, surface.as_ref().unwrap()),
            Ok((card, surface)) if words[0] == "broken" => broken(&card, surface.as_ref().unwrap()),
            Ok((card, surface)) => {
                println!("name {}", card.adapter.get_info().name);
                offers(&card, surface.as_ref().unwrap());
                resized(&card, surface.as_ref().unwrap());
            }
            Err(why) => println!("{why}"),
        }
        return Ok(());
    }
    let card = match open(None) {
        Ok((card, _)) => card,
        Err(why) => {
            println!("{why}");
            return Ok(());
        }
    };
    match words[0].as_str() {
        "card" => told(&card),
        "cases" => cases(&card, path(1), path(2))?,
        "cache" => cache(&card, path(1), path(2))?,
        "frame" => frame::draw(&card, path(1), path(2))?,
        "memory" => memory(&card),
        word => return Err(format!("no command {word}").into()),
    }
    Ok(())
}

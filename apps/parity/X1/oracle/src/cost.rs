use crate::{Answer, Card, plan};
use std::{borrow::Cow, fs, path::Path};
use wgpu::util::StagingBelt;

const LATER: usize = 200;
const SIDE: u32 = 64;
const PLACES: u32 = 64;
const BELT_CHUNK: u64 = 1 << 20;
const DRAWN: &str = "struct Place { at: vec4<f32> }
@group(0) @binding(0) var<uniform> place: Place;
@vertex fn corners(@location(0) at: vec2<f32>) -> @builtin(position) vec4<f32> { return vec4<f32>(at * 0.1 + place.at.xy, 0.0, 1.0); }
@fragment fn paint() -> @location(0) vec4<f32> { return vec4<f32>(1.0, 0.5, 0.25, 1.0); }
";

#[cfg(windows)]
pub fn worked() -> u64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn QueryThreadCycleTime(thread: isize, cycles: *mut u64) -> i32;
    }
    let mut out = 0;
    unsafe { QueryThreadCycleTime(-2, &mut out) };
    out
}

#[cfg(not(windows))]
pub fn worked() -> u64 {
    unsafe extern "C" {
        fn clock_gettime(kind: i32, out: *mut [i64; 2]) -> i32;
    }
    let mut out = [0i64; 2];
    unsafe { clock_gettime(3, &mut out) };
    out[0] as u64 * 1_000_000_000 + out[1] as u64
}

fn rounds(name: &str, count: usize, mut round: impl FnMut() -> (u64, wgpu::SubmissionIndex), device: &wgpu::Device, answer: impl FnOnce() -> u64) {
    let mut spent = Vec::new();
    for _ in 0..=count {
        let (one, sent) = round();
        spent.push(one);
        device.poll(wgpu::PollType::Wait { submission_index: Some(sent), timeout: None }).unwrap();
    }
    tell(name, spent, answer());
}

fn tell(name: &str, mut spent: Vec<u64>, answer: u64) {
    let first = spent.remove(0);
    spent.sort_unstable();
    println!("cost {name} {first} {} - {answer}", spent[spent.len() / 2]);
}

fn read(card: &Card, buffer: &wgpu::Buffer) -> u64 {
    crate::read(card, buffer).iter().map(|&byte| u64::from(byte)).sum()
}

fn frames(card: &Card) {
    let device = &card.device;
    let entry = wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::VERTEX,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: std::num::NonZeroU64::new(16) },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[entry] });
    let shapes = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&layout)], immediate_size: 0 });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(DRAWN)) });
    let attributes = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x2, offset: 0, shader_location: 0 }];
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&shapes),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("corners"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 8, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes })],
        },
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
        cache: None,
    });
    let buffer = |size, usage| device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: usage | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
    let places = buffer(u64::from(PLACES) * 256, wgpu::BufferUsages::UNIFORM);
    let mut bytes = vec![0; PLACES as usize * 256];
    for place in 0..PLACES as usize {
        bytes[place * 256..place * 256 + 4].copy_from_slice(&(place as f32 / 40.0 - 0.8).to_le_bytes());
    }
    card.queue.write_buffer(&places, 0, &bytes);
    let corners = buffer(24, wgpu::BufferUsages::VERTEX);
    let shape: Vec<u8> = [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0].iter().flat_map(|number| number.to_le_bytes()).collect();
    card.queue.write_buffer(&corners, 0, &shape);
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &places, offset: 0, size: std::num::NonZeroU64::new(16) }) }],
    });
    let picture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = picture.create_view(&Default::default());
    for draws in [0, 100, 1000, 6000] {
        let round = || {
            let from = worked();
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let ops = wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT), store: wgpu::StoreOp::Store };
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops })],
                    ..Default::default()
                });
                for at in 0..draws {
                    if at % 16 == 0 {
                        pass.set_pipeline(&pipeline);
                    }
                    pass.set_bind_group(0, &group, &[at % PLACES * 256]);
                    pass.set_vertex_buffer(0, corners.slice(..));
                    pass.draw(0..3, 0..1);
                }
            }
            let sent = card.queue.submit([encoder.finish()]);
            (worked() - from, sent)
        };
        rounds(&format!("draws-{draws}"), LATER, round, device, || {
            let size = u64::from(SIDE * SIDE * 4);
            let held = device.create_buffer(&wgpu::BufferDescriptor { label: None, size, usage: wgpu::BufferUsages::COPY_SRC | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            let mut encoder = device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                picture.as_image_copy(),
                wgpu::TexelCopyBufferInfo { buffer: &held, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE * 4), rows_per_image: Some(SIDE) } },
                wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 },
            );
            card.queue.submit([encoder.finish()]);
            read(card, &held)
        });
    }
}

fn uploads(card: &Card) {
    let device = &card.device;
    for size in [4096usize, 256 << 10, 4 << 20, 32 << 20] {
        let bytes: Vec<u8> = (0..size).map(|at| (at * 7 % 251) as u8).collect();
        let to = device.create_buffer(&wgpu::BufferDescriptor { label: None, size: size as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::COPY_SRC, mapped_at_creation: false });
        let mut belt = StagingBelt::new(device.clone(), BELT_CHUNK);
        let round = || {
            let from = worked();
            let mut encoder = device.create_command_encoder(&Default::default());
            for (at, piece) in (0..).step_by(BELT_CHUNK as usize).zip(bytes.chunks(BELT_CHUNK as usize)) {
                belt.write_buffer(&mut encoder, &to, at, wgpu::BufferSize::new(piece.len() as u64).unwrap()).copy_from_slice(piece);
            }
            belt.finish_and_recall_on_submit(&mut encoder);
            let sent = card.queue.submit([encoder.finish()]);
            (worked() - from, sent)
        };
        rounds(&format!("upload-{size}"), LATER, round, device, || read(card, &to));
    }
}

fn objects(card: &Card) {
    let device = &card.device;
    let entry = wgpu::BindGroupLayoutEntry {
        binding: 0,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &[entry] });
    let texels = vec![9u8; (SIDE * SIDE * 4) as usize];
    let size = wgpu::Extent3d { width: SIDE, height: SIDE, depth_or_array_layers: 1 };
    let round = || {
        let from = worked();
        let mut held = Vec::new();
        for _ in 0..100 {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            card.queue.write_texture(texture.as_image_copy(), &texels, wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIDE * 4), rows_per_image: Some(SIDE) }, size);
            let view = texture.create_view(&Default::default());
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
            });
            held.push((group, view, texture));
        }
        let sent = card.queue.submit([device.create_command_encoder(&Default::default()).finish()]);
        drop(held);
        (worked() - from, sent)
    };
    rounds("objects-100", LATER, round, device, || 100);
}

fn pipelines(card: &Card, sheet: &plan::Sheet) {
    let keeps = card.device.features().contains(wgpu::Features::PIPELINE_CACHE);
    let make = |data: Option<&[u8]>| unsafe { card.device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor { label: None, data, fallback: true }) };
    let mut held = keeps.then(|| make(None));
    let mut spent = Vec::new();
    for _ in 0..11 {
        let from = worked();
        crate::cached(card, sheet, held.as_ref());
        spent.push(worked() - from);
    }
    tell("pipelines", spent, sheet.kept.len() as u64);
    let mut spent = Vec::new();
    while keeps && spent.len() <= LATER {
        let from = worked();
        let saved = held.as_ref().unwrap().get_data().unwrap();
        held = Some(make(Some(&saved)));
        spent.push(worked() - from);
    }
    if keeps {
        tell("store", spent, 1);
    }
}

#[cfg(windows)]
fn window(card: &Card, surface: &wgpu::Surface<'_>) {
    surface.configure(&card.device, &crate::configuration(card, surface, 320, 200));
    let mut spent = Vec::new();
    for _ in 0..121 {
        let from = worked();
        if let wgpu::CurrentSurfaceTexture::Success(picture) | wgpu::CurrentSurfaceTexture::Suboptimal(picture) = surface.get_current_texture() {
            crate::show_in(card, picture, wgpu::Color::TRANSPARENT);
            spent.push(worked() - from);
        }
    }
    tell("window", spent, 120);
}

pub fn cost(plans: &Path) -> Answer<()> {
    let sheet: plan::Sheet = serde_json::from_slice(&fs::read(plans)?)?;
    let from = worked();
    let (card, _) = crate::open(None)?;
    let spent = worked() - from;
    println!("cost open {spent} {spent} - 1");
    frames(&card);
    uploads(&card);
    objects(&card);
    pipelines(&card, &sheet);
    #[cfg(windows)]
    {
        drop(card);
        let make = |instance: &wgpu::Instance| crate::window::hidden(instance);
        let (card, surface) = crate::open(Some(&make))?;
        window(&card, surface.as_ref().unwrap());
    }
    Ok(())
}

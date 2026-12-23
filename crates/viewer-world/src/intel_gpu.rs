use std::io;

use wgpu;

const INTEL_WGSL: &str = r#"
struct IntelParams {
    map_width: u32,
    map_height: u32,
    grid_width: u32,
    grid_height: u32,
    packed_ids: u32,
    provinces: u32,
    fog_drawn: u32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> p: IntelParams;
@group(0) @binding(1) var<storage, read> ids: array<u32>;
@group(0) @binding(2) var<storage, read> is_land: array<u32>;
@group(0) @binding(3) var<storage, read> vis: array<u32>;
@group(0) @binding(4) var out_tex: texture_storage_2d<rgba8unorm, write>;

fn prov_at(x: u32, y: u32) -> u32 {
    let at = y * p.map_width + x;
    if p.packed_ids != 0u {
        return (ids[at >> 1u] >> ((at & 1u) * 16u)) & 65535u;
    }
    return ids[at];
}

fn land_bit(prov: u32) -> bool {
    if prov >= p.provinces {
        return false;
    }
    return ((is_land[prov >> 5u] >> (prov & 31u)) & 1u) != 0u;
}

fn vis_byte(prov: u32) -> u32 {
    if prov >= p.provinces {
        return 255u;
    }
    return (vis[prov >> 2u] >> ((prov & 3u) * 8u)) & 255u;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= p.grid_width || gid.y >= p.grid_height {
        return;
    }
    if p.fog_drawn == 0u {
        textureStore(out_tex, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(0.0, 0.0, 0.0, 0.0));
        return;
    }
    var sum: u32 = 36u * 255u;
    let base_x = gid.x * 6u;
    let base_z = gid.y * 6u;
    for (var sz: u32 = 0u; sz < 6u; sz = sz + 1u) {
        let row = p.map_height - 1u - (base_z + sz);
        for (var sx: u32 = 0u; sx < 6u; sx = sx + 1u) {
            let prov = prov_at(base_x + sx, row);
            if land_bit(prov) {
                sum = sum - (255u - vis_byte(prov));
            }
        }
    }
    let out_byte = 255u - (sum / 36u);
    textureStore(out_tex, vec2<i32>(i32(gid.x), i32(gid.y)), vec4<f32>(0.0, 0.0, 0.0, f32(out_byte) / 255.0));
}
"#;

pub(crate) struct IntelGpu {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    params_buf: wgpu::Buffer,
    vis_buf: wgpu::Buffer,
    map_width: u32,
    map_height: u32,
    grid_width: u32,
    grid_height: u32,
    packed_ids: bool,
    provinces: usize,
    last_bytes: Vec<u8>,
    last_drawn: Option<bool>,
    padded: Vec<u8>,
}

pub(crate) fn params_bytes(words: [u32; 8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (dst, word) in out.chunks_exact_mut(4).zip(words) {
        dst.copy_from_slice(&word.to_le_bytes());
    }
    out
}

impl IntelGpu {
    pub fn new(
        device: &wgpu::Device,
        ids: &wgpu::Buffer,
        map_width: u32,
        map_height: u32,
        packed_ids: bool,
        provinces: usize,
        land_provinces: &[u32],
        out_texture: &wgpu::Texture,
    ) -> io::Result<Self> {
        let grid_width = out_texture.width();
        let grid_height = out_texture.height();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("intel fog compute"),
            source: wgpu::ShaderSource::Wgsl(INTEL_WGSL.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("intel fog compute layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("intel fog pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("intel fog compute pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let land_words = provinces.div_ceil(32).max(1);
        let mut is_land = vec![0u32; land_words];
        for &prov in land_provinces {
            let idx = prov as usize;
            if idx < provinces {
                is_land[idx >> 5] |= 1u32 << (idx & 31);
            }
        }
        let mut is_land_bytes = Vec::with_capacity(land_words * 4);
        for word in is_land {
            is_land_bytes.extend_from_slice(&word.to_le_bytes());
        }
        let is_land_buf = shader_pipeline::gpu::stats::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("intel is_land bitset"),
                contents: &is_land_bytes,
                usage: wgpu::BufferUsages::STORAGE,
            },
        );
        let vis_bytes = provinces.next_multiple_of(4).max(4);
        let vis_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("intel province visibility"),
            size: vis_bytes as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let init_params = params_bytes([
            map_width,
            map_height,
            grid_width,
            grid_height,
            u32::from(packed_ids),
            provinces as u32,
            0,
            0,
        ]);
        let params_buf = shader_pipeline::gpu::stats::create_buffer_init(
            device,
            &wgpu::util::BufferInitDescriptor {
                label: Some("intel fog params"),
                contents: &init_params,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            },
        );
        let out_view = out_texture.create_view(&wgpu::TextureViewDescriptor {
            usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
            ..Default::default()
        });
        let group = shader_pipeline::gpu::stats::create_bind_group(
            device,
            &wgpu::BindGroupDescriptor {
                label: Some("intel fog bind group"),
                layout: &layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: ids.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: is_land_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: vis_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(&out_view),
                    },
                ],
            },
        );
        Ok(Self {
            pipeline,
            group,
            params_buf,
            vis_buf,
            map_width,
            map_height,
            grid_width,
            grid_height,
            packed_ids,
            provinces,
            last_bytes: Vec::new(),
            last_drawn: None,
            padded: vec![u8::MAX; vis_bytes],
        })
    }

    pub fn provinces(&self) -> usize {
        self.provinces
    }

    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        province_bytes: &[u8],
        fog_drawn: bool,
    ) {
        if self.last_drawn == Some(fog_drawn) && (!fog_drawn || self.last_bytes.as_slice() == province_bytes) {
            return;
        }
        let params = params_bytes([
            self.map_width,
            self.map_height,
            self.grid_width,
            self.grid_height,
            u32::from(self.packed_ids),
            self.provinces as u32,
            u32::from(fog_drawn),
            0,
        ]);
        queue.write_buffer(&self.params_buf, 0, &params);
        if fog_drawn {
            let copy_len = province_bytes.len().min(self.provinces);
            self.padded[..copy_len].copy_from_slice(&province_bytes[..copy_len]);
            for slot in &mut self.padded[copy_len..] {
                *slot = u8::MAX;
            }
            queue.write_buffer(&self.vis_buf, 0, &self.padded);
            self.last_bytes.clear();
            self.last_bytes.extend_from_slice(province_bytes);
        } else {
            self.last_bytes.clear();
        }
        self.last_drawn = Some(fog_drawn);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("intel fog compute"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("intel fog pass"),
                timestamp_writes: None,
            });
            shader_pipeline::gpu::stats::pipeline();
            pass.set_pipeline(&self.pipeline);
            shader_pipeline::gpu::stats::bind();
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups(self.grid_width.div_ceil(8), self.grid_height.div_ceil(8), 1);
        }
        queue.submit([encoder.finish()]);
    }
}

use std::io;

use map_snow::{Refresh, SnowCells};
use viewer_runtime::presentation::Continuity;
use wgpu;
use wgpu::util::DeviceExt;

const SNOW_WGSL: &str = r#"
struct SnowParams {
    grid_width: u32,
    grid_height: u32,
    provinces: u32,
    packed_entries: u32,
    same_prev: u32,
    curr_has_edges: u32,
    prev_has_edges: u32,
    pad: u32,
}

@group(0) @binding(0) var<uniform> p: SnowParams;
@group(0) @binding(1) var<storage, read> offsets: array<u32>;
@group(0) @binding(2) var<storage, read> entries: array<u32>;
@group(0) @binding(3) var<storage, read> perm: array<u32>;
@group(0) @binding(4) var<storage, read> curr_prov: array<u32>;
@group(0) @binding(5) var<storage, read> prev_prov: array<u32>;
@group(0) @binding(6) var<storage, read> curr_edges: array<u32>;
@group(0) @binding(7) var<storage, read> prev_edges: array<u32>;
@group(0) @binding(8) var out_tex: texture_storage_2d<rgba8unorm, write>;

fn perm_byte(cell: u32) -> u32 {
    return (perm[cell >> 2u] >> ((cell & 3u) * 8u)) & 255u;
}

fn eval_cell(cell: u32, use_curr: bool) -> vec2<u32> {
    let start = offsets[cell];
    let end = offsets[cell + 1u];
    var snow_sum: u32 = perm_byte(cell) * 255u;
    var mud_sum: u32 = 0u;
    for (var i: u32 = start; i < end; i = i + 1u) {
        var prov: u32 = 0u;
        var snow_px: u32 = 0u;
        var total_px: u32 = 0u;
        if p.packed_entries != 0u {
            let word = entries[i];
            prov = word & 65535u;
            snow_px = (word >> 16u) & 255u;
            total_px = (word >> 24u) & 255u;
        } else {
            let base = i * 2u;
            prov = entries[base];
            let counts = entries[base + 1u];
            snow_px = counts & 255u;
            total_px = (counts >> 8u) & 255u;
        }
        var dm: u32 = 0u;
        if prov < p.provinces {
            if use_curr {
                dm = curr_prov[prov];
            } else {
                dm = prev_prov[prov];
            }
        }
        snow_sum = snow_sum + snow_px * (dm & 255u);
        mud_sum = mud_sum + total_px * ((dm >> 8u) & 255u);
    }
    return vec2<u32>((snow_sum >> 4u) & 255u, (mud_sum >> 4u) & 255u);
}

fn eval_edge(edge_idx: u32, use_curr: bool) -> vec2<u32> {
    if use_curr {
        if p.curr_has_edges == 0u {
            return vec2<u32>(0u, 0u);
        }
        let dm = curr_edges[edge_idx];
        return vec2<u32>(dm & 255u, (dm >> 8u) & 255u);
    } else {
        if p.prev_has_edges == 0u {
            return vec2<u32>(0u, 0u);
        }
        let dm = prev_edges[edge_idx];
        return vec2<u32>(dm & 255u, (dm >> 8u) & 255u);
    }
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) gid: vec3<u32>) {
    if gid.x >= p.grid_width || gid.y >= p.grid_height {
        return;
    }
    let is_boundary = (gid.x == p.grid_width - 1u) || (gid.y == p.grid_height - 1u);
    var curr_sm: vec2<u32>;
    var prev_sm: vec2<u32>;
    if is_boundary {
        var edge_idx: u32;
        if gid.y < p.grid_height - 1u {
            edge_idx = gid.y;
        } else {
            edge_idx = (p.grid_height - 1u) + gid.x;
        }
        curr_sm = eval_edge(edge_idx, true);
        if p.same_prev != 0u {
            prev_sm = curr_sm;
        } else {
            prev_sm = eval_edge(edge_idx, false);
        }
    } else {
        let cell = gid.y * p.grid_width + gid.x;
        curr_sm = eval_cell(cell, true);
        if p.same_prev != 0u {
            prev_sm = curr_sm;
        } else {
            prev_sm = eval_cell(cell, false);
        }
    }
    let out = vec4<f32>(
        f32(prev_sm.y) / 255.0,
        f32(curr_sm.x) / 255.0,
        f32(prev_sm.x) / 255.0,
        f32(curr_sm.y) / 255.0,
    );
    textureStore(out_tex, vec2<i32>(i32(gid.x), i32(gid.y)), out);
}
"#;

#[derive(Clone)]
struct PendingState {
    provinces_lut: Vec<u32>,
    edges: Option<Vec<u32>>,
}

pub struct SnowGpu {
    pipeline: wgpu::ComputePipeline,
    group: wgpu::BindGroup,
    params_buf: wgpu::Buffer,
    curr_prov_buf: wgpu::Buffer,
    prev_prov_buf: wgpu::Buffer,
    curr_edges_buf: wgpu::Buffer,
    prev_edges_buf: wgpu::Buffer,
    grid_width: u32,
    grid_height: u32,
    provinces: usize,
    edge_count: usize,
    packed_entries: bool,
    initialized: bool,
    curr_prov: Vec<u32>,
    curr_edges: Option<Vec<u32>>,
    pending: Option<PendingState>,
    refresh: Option<Refresh>,
    last_time: Option<f32>,
    last_refresh: f64,
    fade: f32,
    transitioning: bool,
}

fn params_bytes(words: [u32; 8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (dst, word) in out.chunks_exact_mut(4).zip(words) {
        dst.copy_from_slice(&word.to_le_bytes());
    }
    out
}

fn bgl_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    }
}

impl SnowGpu {
    pub fn new(
        device: &wgpu::Device,
        cells: &SnowCells,
        out_texture: &wgpu::Texture,
    ) -> io::Result<Self> {
        let [grid_width, grid_height] = cells.dimensions();
        if [out_texture.width(), out_texture.height()] != [grid_width, grid_height] {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "snow compute grid mismatch"));
        }
        let provinces = cells.provinces().max(1);
        let edge_count = (grid_width as usize)
            .saturating_add(grid_height as usize)
            .saturating_sub(1)
            .max(1);
        let packed_entries = cells.largest() <= u32::from(u16::MAX);
        let entries_words: Vec<u32> = if packed_entries {
            cells
                .entries()
                .iter()
                .map(|&(prov, snow, mud)| (prov & 0xFFFF) | (u32::from(snow) << 16) | (u32::from(mud) << 24))
                .collect()
        } else {
            let mut out = Vec::with_capacity(cells.entries().len() * 2);
            for &(prov, snow, mud) in cells.entries() {
                out.push(prov);
                out.push(u32::from(snow) | (u32::from(mud) << 8));
            }
            out
        };
        let perm = cells.perm();
        let mut perm_words = vec![0u32; perm.len().div_ceil(4).max(1)];
        for (i, &b) in perm.iter().enumerate() {
            perm_words[i >> 2] |= u32::from(b) << ((i & 3) * 8);
        }
        let offsets = cells.offsets();
        let offsets_slice: &[u32] = if offsets.is_empty() { &[0] } else { offsets };
        let entries_slice: &[u32] = if entries_words.is_empty() { &[0] } else { &entries_words };

        let offsets_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute offsets"),
            contents: bytemuck::cast_slice(offsets_slice),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let entries_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute entries"),
            contents: bytemuck::cast_slice(entries_slice),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let perm_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute perm"),
            contents: bytemuck::cast_slice(&perm_words),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let zero_provs = vec![0u32; provinces];
        let zero_edges = vec![0u32; edge_count];
        let curr_prov_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute curr prov"),
            contents: bytemuck::cast_slice(&zero_provs),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let prev_prov_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute prev prov"),
            contents: bytemuck::cast_slice(&zero_provs),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let curr_edges_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute curr edges"),
            contents: bytemuck::cast_slice(&zero_edges),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let prev_edges_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute prev edges"),
            contents: bytemuck::cast_slice(&zero_edges),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("snow compute params"),
            contents: &params_bytes([grid_width, grid_height, provinces as u32, u32::from(packed_entries), 1, 0, 0, 0]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("snow mud compute"),
            source: wgpu::ShaderSource::Wgsl(SNOW_WGSL.into()),
        });
        let ro_storage = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("snow mud compute layout"),
            entries: &[
                bgl_entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                bgl_entry(1, ro_storage),
                bgl_entry(2, ro_storage),
                bgl_entry(3, ro_storage),
                bgl_entry(4, ro_storage),
                bgl_entry(5, ro_storage),
                bgl_entry(6, ro_storage),
                bgl_entry(7, ro_storage),
                bgl_entry(
                    8,
                    wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("snow mud compute pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("snow mud compute pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let out_view = out_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("snow mud compute group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: params_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: offsets_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: entries_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: perm_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: curr_prov_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: prev_prov_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: curr_edges_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: prev_edges_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 8, resource: wgpu::BindingResource::TextureView(&out_view) },
            ],
        });
        Ok(Self {
            pipeline,
            group,
            params_buf,
            curr_prov_buf,
            prev_prov_buf,
            curr_edges_buf,
            prev_edges_buf,
            grid_width,
            grid_height,
            provinces,
            edge_count,
            packed_entries,
            initialized: false,
            curr_prov: Vec::new(),
            curr_edges: None,
            pending: None,
            refresh: None,
            last_time: None,
            last_refresh: 0.0,
            fade: 0.0,
            transitioning: false,
        })
    }

    pub fn matches(&self, cells: &SnowCells) -> bool {
        [self.grid_width, self.grid_height] == cells.dimensions() && self.provinces == cells.provinces().max(1)
    }

    fn dispatch(&self, device: &wgpu::Device, queue: &wgpu::Queue, same_prev: bool, curr_has_edges: bool, prev_has_edges: bool) {
        let params = params_bytes([
            self.grid_width,
            self.grid_height,
            self.provinces as u32,
            u32::from(self.packed_entries),
            u32::from(same_prev),
            u32::from(curr_has_edges),
            u32::from(prev_has_edges),
            0,
        ]);
        queue.write_buffer(&self.params_buf, 0, &params);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("snow mud compute pass"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("snow mud compute"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.dispatch_workgroups(self.grid_width.div_ceil(8), self.grid_height.div_ceil(8), 1);
        }
        queue.submit(std::iter::once(encoder.finish()));
    }

    pub fn install(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        provinces_lut: &[u32],
        edges: Option<&[u32]>,
        refresh: Option<Refresh>,
        continuity: Continuity,
    ) -> bool {
        let reset = continuity == Continuity::Reset || !self.initialized;
        let same_data = !reset
            && self.refresh == refresh
            && self.pending.is_none()
            && self.curr_prov.as_slice() == provinces_lut
            && self.curr_edges.as_deref() == edges;
        if same_data {
            return false;
        }
        self.refresh = refresh;
        if reset || refresh.is_none() {
            let take = provinces_lut.len().min(self.provinces);
            if take > 0 {
                queue.write_buffer(&self.curr_prov_buf, 0, bytemuck::cast_slice(&provinces_lut[..take]));
            }
            let curr_has_edges = if let Some(edge_slice) = edges {
                let etake = edge_slice.len().min(self.edge_count);
                if etake > 0 {
                    queue.write_buffer(&self.curr_edges_buf, 0, bytemuck::cast_slice(&edge_slice[..etake]));
                }
                true
            } else {
                false
            };
            self.dispatch(device, queue, true, curr_has_edges, curr_has_edges);
            self.curr_prov.clear();
            self.curr_prov.extend_from_slice(provinces_lut);
            self.curr_edges = edges.map(|e| e.to_vec());
            self.pending = None;
            self.initialized = true;
            self.fade = 0.0;
            self.transitioning = false;
            if reset {
                self.last_time = None;
                self.last_refresh = 0.0;
            }
            return true;
        }
        self.pending = Some(PendingState {
            provinces_lut: provinces_lut.to_vec(),
            edges: edges.map(|e| e.to_vec()),
        });
        false
    }

    pub fn advance(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, now: f32, render_delta: f32) -> bool {
        let dt = if self.last_time.is_some() { render_delta } else { 0.0 };
        let last_refresh = if self.last_time.is_none() { f64::from(now) } else { self.last_refresh };
        let refreshed = self.pending.is_some()
            && self.refresh.is_some_and(|refresh| {
                f64::from(refresh.interval as f32 / 100_000.0) <= f64::from(now) - last_refresh
            });
        self.last_refresh = last_refresh;
        self.last_time = Some(now);
        if refreshed && let Some(next) = self.pending.take() {
            self.last_refresh = f64::from(now);
            let prev_take = self.curr_prov.len().min(self.provinces);
            if prev_take > 0 {
                queue.write_buffer(&self.prev_prov_buf, 0, bytemuck::cast_slice(&self.curr_prov[..prev_take]));
            }
            let prev_has_edges = if let Some(prev_e) = &self.curr_edges {
                let etake = prev_e.len().min(self.edge_count);
                if etake > 0 {
                    queue.write_buffer(&self.prev_edges_buf, 0, bytemuck::cast_slice(&prev_e[..etake]));
                }
                true
            } else {
                false
            };
            let curr_take = next.provinces_lut.len().min(self.provinces);
            if curr_take > 0 {
                queue.write_buffer(&self.curr_prov_buf, 0, bytemuck::cast_slice(&next.provinces_lut[..curr_take]));
            }
            let curr_has_edges = if let Some(curr_e) = &next.edges {
                let etake = curr_e.len().min(self.edge_count);
                if etake > 0 {
                    queue.write_buffer(&self.curr_edges_buf, 0, bytemuck::cast_slice(&curr_e[..etake]));
                }
                true
            } else {
                false
            };
            self.dispatch(device, queue, false, curr_has_edges, prev_has_edges);
            self.curr_prov = next.provinces_lut;
            self.curr_edges = next.edges;
            self.fade = 0.0;
            self.transitioning = true;
        }
        self.fade = (self.fade + dt).clamp(0.0, 1.0);
        if self.fade >= 1.0 {
            self.transitioning = false;
        }
        refreshed
    }

    pub fn changing(&self) -> bool {
        (self.pending.is_some() && self.refresh.is_some()) || self.transitioning
    }

    pub fn fade(&self) -> f32 {
        self.fade
    }
}

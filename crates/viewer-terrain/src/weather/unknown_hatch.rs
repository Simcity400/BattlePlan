use crate::terrain_shader::{SIDE, Stand};
use bytemuck::{Pod, Zeroable};
use wgpu;
use std::io;
use viewer_gpu::gpu_contract::{DEPTH_FORMAT, SCENE_FORMAT, Targets, scoped};
use viewer_gpu::province_map::{HEIGHT_SCALE, WATER_HEIGHT};

pub(crate) const SHADER: &str = include_str!("unknown_hatch.wgsl");

const CELL: u32 = map_display_data::SNOW_MUD_BLOCK;
const PULL: f32 = 0.05;
const TILE: u32 = SIDE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Ground,
    Water,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    tiles: Vec<u32>,
    columns: u32,
    grid: [u32; 2],
    covered: usize,
}

impl Coverage {
    pub fn new(unknown: &[u8], grid: [u32; 2]) -> Self {
        let per_tile = TILE / CELL;
        let columns = grid[0].div_ceil(per_tile);
        let mut tiles = vec![0; columns as usize * grid[1].div_ceil(per_tile) as usize];
        let cells = grid[0] as usize * grid[1] as usize;
        for (cell, _) in unknown
            .iter()
            .take(cells)
            .enumerate()
            .filter(|(_, flag)| **flag != 0)
        {
            let [x, z] = [cell as u32 % grid[0], cell as u32 / grid[0]];
            tiles[((z / per_tile) * columns + x / per_tile) as usize] += 1;
        }
        let covered = tiles.iter().filter(|&&count| count != 0).count();
        Self { tiles, columns, grid, covered }
    }

    pub fn counts(&self, grid: [u32; 2]) -> bool {
        self.grid == grid
    }

    pub fn covered(&self) -> bool {
        self.covered != 0
    }

    pub fn patch(&mut self, cell: u32, unknown: bool) {
        let per_tile = TILE / CELL;
        let [x, z] = [cell % self.grid[0], cell / self.grid[0]];
        let Some(count) = self
            .tiles
            .get_mut(((z / per_tile) * self.columns + x / per_tile) as usize)
        else {
            return;
        };
        if unknown {
            *count += 1;
            self.covered += usize::from(*count == 1);
        } else {
            *count -= 1;
            self.covered -= usize::from(*count == 0);
        }
    }

    pub fn instances(&self, drawn: &[Stand]) -> Vec<Instance> {
        let rows = self.tiles.len() as u32 / self.columns.max(1);
        drawn
            .iter()
            .filter(|block| {
                let [x, z] = block.origin.map(|origin| origin / TILE);
                let span = (SIDE * block.step).div_ceil(TILE);
                (z..(z + span).min(rows)).any(|row| {
                    (x..(x + span).min(self.columns))
                        .any(|column| self.tiles[(row * self.columns + column) as usize] != 0)
                })
            })
            .map(|block| {
                let snap = block
                    .snap
                    .iter()
                    .enumerate()
                    .fold(0, |bits, (edge, &set)| bits | (u32::from(set) << edge));
                [block.origin[0], block.origin[1], block.step, snap, block.base]
            })
            .collect()
    }
}

pub type Instance = [u32; 5];

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct HatchParams {
    pub view_projection: [[f32; 4]; 4],
    pub look: [f32; 4],
    pub map: [u32; 4],
    pub surface: [f32; 4],
}

impl HatchParams {
    pub fn new(
        view_projection: [[f32; 4]; 4],
        look: [f32; 3],
        map: [u32; 2],
        grid: [u32; 2],
        surface: Surface,
    ) -> Self {
        Self {
            view_projection,
            look: [look[0], look[1], look[2], PULL],
            map: [map[0], map[1], grid[0], grid[1]],
            surface: [
                match surface {
                    Surface::Ground => 0.0,
                    Surface::Water => 1.0,
                },
                WATER_HEIGHT,
                HEIGHT_SCALE,
                CELL as f32,
            ],
        }
    }
}

pub struct UnknownHatch {
    pipeline: wgpu::RenderPipeline,
    indices: wgpu::Buffer,
    count: u32,
    samples: u32,
    ring: std::cell::RefCell<Ring>,
}

const PARAMS_STRIDE: u64 = 256;

#[derive(Default)]
struct Ring {
    slot: usize,
    params: Option<(wgpu::Buffer, usize)>,
    blocks: Option<(wgpu::Buffer, u64)>,
    used: u64,
    groups: Vec<wgpu::BindGroup>,
    views: Option<(wgpu::TextureView, wgpu::TextureView)>,
    streams: Vec<(wgpu::Buffer, wgpu::BindGroup, bool)>,
}

impl UnknownHatch {
    pub fn new(device: &wgpu::Device, samples: u32) -> Result<Self, String> {
        let triangles = crate::terrain_shader::indices([SIDE, SIDE]);
        let (pipeline, indices) = scoped(
            device,
            || "unknown snow and mud hatch pipeline".to_owned(),
            || {
                let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("unknown snow/mud hatch"),
                    source: wgpu::ShaderSource::Wgsl(SHADER.into()),
                });
                let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("unknown snow/mud hatch"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &shader,
                        entry_point: Some("hatch_vertex"),
                        compilation_options: Default::default(),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: size_of::<Instance>() as u64,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &wgpu::vertex_attr_array![0 => Uint32x4, 1 => Uint32],
                        })],
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &shader,
                        entry_point: Some("hatch_pixel"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState {
                            format: SCENE_FORMAT,
                            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::COLOR,
                        })],
                    }),
                    primitive: wgpu::PrimitiveState {
                        cull_mode: None,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: DEPTH_FORMAT,
                        depth_write_enabled: Some(false),
                        depth_compare: Some(wgpu::CompareFunction::LessEqual),
                        stencil: Default::default(),
                        bias: Default::default(),
                    }),
                    multisample: wgpu::MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    multiview_mask: None,
                    cache: None,
                });
                let indices = shader_pipeline::gpu::stats::create_buffer_init(
                    device,
                    &wgpu::util::BufferInitDescriptor {
                        label: Some("unknown snow/mud hatch triangles"),
                        contents: bytemuck::cast_slice(&triangles),
                        usage: wgpu::BufferUsages::INDEX,
                    },
                );
                Ok((pipeline, indices))
            },
        )
        .map_err(|error| error.to_string())?;
        Ok(Self {
            pipeline,
            indices,
            count: triangles.len() as u32,
            samples,
            ring: Default::default(),
        })
    }

    pub fn samples(&self) -> u32 {
        self.samples
    }

    pub fn begin_frame(&self) {
        let mut ring = self.ring.borrow_mut();
        ring.slot = 0;
        ring.used = 0;
        ring.streams.retain_mut(|(.., drawn)| std::mem::take(drawn));
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "the device, the targets, the pass's textures, its blocks and its parameters"
    )]
    pub fn draw(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        heights: &wgpu::TextureView,
        unknown: &wgpu::TextureView,
        streams: &[(wgpu::Buffer, Vec<Instance>)],
        params: &HatchParams,
    ) -> io::Result<()> {
        if streams.iter().all(|(_, blocks)| blocks.is_empty()) {
            return Ok(());
        }
        let mut ring = self.ring.borrow_mut();
        let ring = &mut *ring;
        let slot = ring.slot;
        let bytes: Vec<u8> = streams
            .iter()
            .flat_map(|(_, blocks)| bytemuck::cast_slice::<Instance, u8>(blocks))
            .copied()
            .collect();
        let length = bytes.len() as u64;
        scoped(
            device,
            || "unknown snow and mud hatch bindings".to_owned(),
            || {
                if ring.params.as_ref().is_none_or(|(_, slots)| *slots <= slot) {
                    let slots = (slot + 1).next_power_of_two().max(4);
                    ring.params = Some((
                        device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("unknown snow/mud hatch parameters"),
                            size: slots as u64 * PARAMS_STRIDE,
                            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        }),
                        slots,
                    ));
                    ring.groups.clear();
                }
                if ring
                    .blocks
                    .as_ref()
                    .is_none_or(|(_, size)| ring.used + length > *size)
                {
                    let size = (ring.used + length).next_power_of_two().max(1 << 16);
                    ring.blocks = Some((
                        device.create_buffer(&wgpu::BufferDescriptor {
                            label: Some("unknown snow/mud hatch blocks"),
                            size,
                            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                            mapped_at_creation: false,
                        }),
                        size,
                    ));
                    ring.used = 0;
                }
                if ring
                    .views
                    .as_ref()
                    .is_none_or(|(had_heights, had_unknown)| {
                        had_heights != heights || had_unknown != unknown
                    })
                {
                    ring.views = Some((heights.clone(), unknown.clone()));
                    ring.groups.clear();
                }
                let (params_buffer, _) = ring.params.as_ref().expect("made above");
                while ring.groups.len() <= slot {
                    let at = ring.groups.len() as u64 * PARAMS_STRIDE;
                    ring.groups
                        .push(shader_pipeline::gpu::stats::create_bind_group(
                            device,
                            &wgpu::BindGroupDescriptor {
                                label: Some("unknown snow/mud hatch"),
                                layout: &self.pipeline.get_bind_group_layout(0),
                                entries: &[
                                    wgpu::BindGroupEntry {
                                        binding: 0,
                                        resource: wgpu::BindingResource::Buffer(
                                            wgpu::BufferBinding {
                                                buffer: params_buffer,
                                                offset: at,
                                                size: std::num::NonZeroU64::new(
                                                    size_of::<HatchParams>() as u64,
                                                ),
                                            },
                                        ),
                                    },
                                    wgpu::BindGroupEntry {
                                        binding: 1,
                                        resource: wgpu::BindingResource::TextureView(heights),
                                    },
                                    wgpu::BindGroupEntry {
                                        binding: 2,
                                        resource: wgpu::BindingResource::TextureView(unknown),
                                    },
                                ],
                            },
                        ));
                }
                for (buffer, _) in streams {
                    match ring.streams.iter_mut().find(|(held, ..)| held == buffer) {
                        Some((.., drawn)) => *drawn = true,
                        None => ring.streams.push((
                            buffer.clone(),
                            shader_pipeline::gpu::stats::create_bind_group(
                                device,
                                &wgpu::BindGroupDescriptor {
                                    label: Some("unknown snow/mud hatch terrain heights"),
                                    layout: &self.pipeline.get_bind_group_layout(1),
                                    entries: &[wgpu::BindGroupEntry {
                                        binding: 0,
                                        resource: buffer.as_entire_binding(),
                                    }],
                                },
                            ),
                            true,
                        )),
                    }
                }
                Ok(())
            },
        )?;
        let (params_buffer, _) = ring.params.as_ref().expect("made above");
        let (blocks_buffer, _) = ring.blocks.as_ref().expect("made above");
        let first = ring.used;
        shader_pipeline::gpu::stats::write_buffer(
            queue,
            params_buffer,
            slot as u64 * PARAMS_STRIDE,
            bytemuck::bytes_of(params),
        );
        shader_pipeline::gpu::stats::write_buffer(queue, blocks_buffer, first, &bytes);
        ring.used += length;
        ring.slot += 1;
        let mut pass = viewer_gpu::shader_scene::world_pass(encoder, targets, "unknown snow/mud hatch");
        let pass = &mut pass;
        shader_pipeline::gpu::stats::pipeline();
        pass.set_pipeline(&self.pipeline);
        shader_pipeline::gpu::stats::bind();
        pass.set_bind_group(0, &ring.groups[slot], &[]);
        shader_pipeline::gpu::stats::state();
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        let mut at = first;
        for (buffer, blocks) in streams.iter().filter(|(_, blocks)| !blocks.is_empty()) {
            let (_, group, _) = ring
                .streams
                .iter()
                .find(|(held, ..)| held == buffer)
                .expect("bound above");
            let end = at + size_of_val(blocks.as_slice()) as u64;
            shader_pipeline::gpu::stats::bind();
            pass.set_bind_group(1, group, &[]);
            shader_pipeline::gpu::stats::state();
            pass.set_vertex_buffer(0, blocks_buffer.slice(at..end));
            shader_pipeline::gpu::stats::draw();
            pass.draw_indexed(0..self.count, 0, 0..blocks.len() as u32);
            at = end;
        }
        Ok(())
    }
}

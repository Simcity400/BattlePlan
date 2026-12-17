use super::{PacketUpload, gpu};
use wgpu;
use std::{ops::Range, sync::Arc};

struct CopySpan {
    source: Range<usize>,
    target: usize,
}

struct Copies {
    source_stride: usize,
    stride: usize,
    spans: Vec<CopySpan>,
}

impl Copies {
    fn new(layout: &gpu::VertexLayout, prefix: u64) -> Option<(gpu::VertexLayout, Self)> {
        let mut packed = layout.clone();
        let mut stride = 0_u64;
        let mut spans: Vec<CopySpan> = Vec::new();
        for (input, output) in layout.attributes.iter().zip(&mut packed.attributes) {
            let end = input.offset.checked_add(input.format.size())?;
            if end > prefix {
                return None;
            }
            output.offset = stride;
            let source = usize::try_from(input.offset).ok()?..usize::try_from(end).ok()?;
            let target = usize::try_from(stride).ok()?;
            if let Some(last) = spans.last_mut().filter(|last| {
                last.source.end == source.start && last.target + last.source.len() == target
            }) {
                last.source.end = source.end;
            } else {
                spans.push(CopySpan { source, target });
            }
            stride = stride.checked_add(input.format.size())?.checked_add(3)? & !3;
        }
        packed.stride = stride;
        Some((
            packed,
            Self {
                source_stride: usize::try_from(layout.stride).ok()?,
                stride: usize::try_from(stride).ok()?,
                spans,
            },
        ))
    }

    fn pack(&self, source: &[u8], count: usize, bytes: &mut Vec<u8>) -> Option<()> {
        let size = self.stride.checked_mul(count)?;
        bytes.clear();
        bytes.try_reserve_exact(size).ok()?;
        bytes.resize(size, 0);
        if self.stride == 0 {
            return Some(());
        }
        if source.len() < self.source_stride.checked_mul(count)? {
            return None;
        }
        for (input, output) in source
            .chunks_exact(self.source_stride)
            .take(count)
            .zip(bytes.chunks_exact_mut(self.stride))
        {
            for span in &self.spans {
                output[span.target..span.target + span.source.len()]
                    .copy_from_slice(&input[span.source.clone()]);
            }
        }
        Some(())
    }
}

pub(super) struct Plan {
    native: [gpu::VertexLayout; 2],
    layouts: [gpu::VertexLayout; 2],
    quad: Copies,
    instances: Copies,
}

impl Plan {
    pub(super) fn new(layouts: &[gpu::VertexLayout]) -> Option<Arc<Self>> {
        if layouts.len() != 2
            || layouts[0].stride != 8
            || layouts[0].step != wgpu::VertexStepMode::Vertex
            || layouts[1].stride != 48
            || layouts[1].step != wgpu::VertexStepMode::Instance
        {
            return None;
        }
        let (quad_layout, quad) = Copies::new(&layouts[0], 8)?;
        let (instance_layout, instances) = Copies::new(&layouts[1], 36)?;
        Some(Arc::new(Self {
            native: [layouts[0].clone(), layouts[1].clone()],
            layouts: [quad_layout, instance_layout],
            quad,
            instances,
        }))
    }
}

struct Quad {
    plan: Arc<Plan>,
    vertices: gpu::Slice,
}

struct Actor {
    plan: Arc<Plan>,
    vertices: [gpu::Slice; 2],
}

pub(super) enum Attempt<'a> {
    Unproved,
    Handled(Option<PacketUpload<'a>>),
}

#[derive(Default)]
pub(super) struct Uploads {
    quads: Vec<Quad>,
    actors: Vec<Actor>,
    bytes: Vec<u8>,
}

impl Uploads {
    pub(super) fn clear_view(&mut self) {
        self.actors.clear();
        self.quads.clear();
        self.bytes.clear();
    }

    pub(super) fn packet_direct<'a>(
        &'a mut self,
        arena: &gpu::Arena,
        plan: &Arc<Plan>,
        quad: &[u8],
        instances: &[viewer_scene_base::particle_shader::Instance],
    ) -> Attempt<'a> {
        if quad.len() != 4 * 8 {
            return Attempt::Unproved;
        }
        let q = if let Some(at) = self.quads.iter().position(|entry| {
            Arc::ptr_eq(&entry.plan, plan) || entry.plan.native[0] == plan.native[0]
        }) {
            at
        } else {
            if plan.quad.pack(quad, 4, &mut self.bytes).is_none() {
                return Attempt::Handled(None);
            }
            let Ok(vertices) = arena.vertices(&self.bytes) else {
                return Attempt::Handled(None);
            };
            self.quads.push(Quad {
                plan: Arc::clone(plan),
                vertices,
            });
            self.quads.len() - 1
        };
        let raw: &[u8] = bytemuck::cast_slice(instances);
        if plan
            .instances
            .pack(raw, instances.len(), &mut self.bytes)
            .is_none()
        {
            return Attempt::Handled(None);
        }
        let Ok(vertices) = arena.vertices(&self.bytes) else {
            return Attempt::Handled(None);
        };
        let quad_entry = &self.quads[q];
        self.actors.clear();
        self.actors.push(Actor {
            plan: Arc::clone(plan),
            vertices: [quad_entry.vertices.clone(), vertices],
        });
        let entry = &self.actors[0];
        let stride = entry.plan.layouts[1].stride;
        let Some(byte_length) = (instances.len() as u64).checked_mul(stride) else {
            return Attempt::Handled(None);
        };
        Attempt::Handled(Some(PacketUpload {
            layouts: &entry.plan.layouts,
            vertices: [
                entry.vertices[0].clone(),
                gpu::Slice {
                    buffer: entry.vertices[1].buffer.clone(),
                    offset: entry.vertices[1].offset,
                    size: byte_length.max(4),
                },
            ],
        }))
    }
}

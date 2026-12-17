use shader_pipeline::gpu::stats::CountedPasses as _;
#[path = "native/packing.rs"]
mod packing;

use super::{Emitter, Simulation};
use wgpu;
use content_reader_mesh::{mesh::Transform, particles::RenderDescriptor};
use content_reader_gui::pdxshader::program::Stage;
use shader_pipeline::{binding, gpu, library::Effect};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
};
use viewer_scene_base::{particle_shader::{self, Instance, Packet}, shader_scene::Partial};
use viewer_gpu::gpu_contract::{self, Targets};

pub struct Inputs<'a> {
    pub frame: &'a [u8],
    pub grid: &'a [u8],
    pub textures: [&'a wgpu::TextureView; 10],
    pub retained: &'a mut viewer_scene_base::shader_scene::State,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ViewMask {
    All,
    Some(Vec<bool>),
}

impl ViewMask {
    pub(super) fn contains(&self, view: usize) -> bool {
        match self {
            Self::All => true,
            Self::Some(views) => views.get(view).copied().unwrap_or(false),
        }
    }
}

pub(super) struct DrawPacket {
    page: usize,
    registration: usize,
    pub actor: [usize; 4],
    pub views: ViewMask,
    pub(super) descriptor: RenderDescriptor,
    constants: Packet,
    pub instances: Vec<Instance>,
}

fn matrix(transform: Transform) -> [[f32; 4]; 4] {
    let [a, b, c] = transform.basis;
    let t = transform.translation;
    [
        [a[0], a[1], a[2], 0.],
        [b[0], b[1], b[2], 0.],
        [c[0], c[1], c[2], 0.],
        [t[0], t[1], t[2], 1.],
    ]
}

impl DrawPacket {
    fn new(e: &Emitter, authored: f32, mut world: Transform, time: f32) -> Self {
        let scale = authored
            * if e.system_local_space {
                particle_shader::world_scale(world.basis)
            } else {
                1.
            };
        if e.local_space {
            for column in &mut world.basis {
                let length =
                    (column[0] * column[0] + column[1] * column[1] + column[2] * column[2]).sqrt();
                if length != 0. {
                    let reciprocal = 1. / length;
                    for value in column {
                        *value *= reciprocal;
                    }
                }
            }
        } else {
            world = Transform::IDENTITY;
        }
        Self {
            page: e.page,
            registration: e.registration,
            actor: [0; 4],
            views: ViewMask::All,
            descriptor: e.render.clone(),
            constants: Packet {
                world: matrix(world),
                scale: [scale, if e.system_local_space { scale } else { 1. }],
                tiles: e.render.tiles,
                time,
            },
            instances: Vec::new(),
        }
    }

    pub fn weather(e: &Emitter, sim: &Simulation, anchor: [f32; 3], alpha: f32) -> Self {
        let mut out = Self::new(
            e,
            e.scale,
            Transform {
                translation: anchor,
                ..Transform::IDENTITY
            },
            sim.age,
        );
        out.instances.reserve(sim.particles.len());
        for p in &sim.particles {
            let position = if e.local_space {
                p.position
            } else {
                std::array::from_fn(|i| p.position[i] + anchor[i] - sim.anchor[i])
            };
            let mut color = std::array::from_fn(|i| {
                e.color[i]
                    .animate_particle(p.color[i], p.age, p.life, sim.update_age)
                    .clamp(0., 255.)
                    .trunc() as u8
            });
            color[3] = (f32::from(color[3]) * alpha).round() as u8;
            out.instances.push(Instance {
                position_size: [
                    position[0],
                    position[1],
                    position[2],
                    e.size
                        .animate_particle(p.size, p.age, p.life, sim.update_age)
                        .max(0.),
                ],
                rotation: p.rotation,
                tile: p.tile,
                color,
                tail: [0; 12],
            });
        }
        out
    }

    pub fn entity(e: &Emitter, scale: f32, event: &viewer_models::entity_animation::Event) -> Self {
        Self::new(e, scale, event.transform, event.age - e.start.base)
    }
}

#[derive(Default)]
pub struct EntitySimulations(
    BTreeMap<String, BTreeMap<(viewer_models::entity_animation::EventKey, usize), EntityRuntime>>,
);

struct EntityRuntime {
    simulation: Simulation,
    seen: Option<usize>,
}

impl EntitySimulations {
    pub fn clear(&mut self) {
        self.0.clear();
    }

    pub fn prepare(
        &mut self,
        entities: &BTreeMap<String, (f32, Vec<Emitter>)>,
        events: &[viewer_models::entity_animation::Event],
    ) -> io::Result<()> {
        let reset_span = viewer_runtime::profiling::span("entity_reset");
        for runtimes in self.0.values_mut() {
            for runtime in runtimes.values_mut() {
                runtime.seen = None;
            }
        }
        drop(reset_span);
        let register_span = viewer_runtime::profiling::span("entity_register");
        let mut failure = None;
        'events: for (at, event) in events.iter().enumerate() {
            let Some(name) = &event.definition.particle else {
                continue;
            };
            let Some((_, emitters)) = entities.get(name) else {
                continue;
            };
            if emitters.is_empty() {
                continue;
            }
            if !self.0.contains_key(name) {
                self.0.insert(name.clone(), BTreeMap::new());
            }
            #[expect(clippy::mutable_key_type, reason = "asset keys cache display data outside equality and ordering")]
            let runtimes = self.0.get_mut(name).expect("registered particle name");
            for (ordinal, emitter) in emitters.iter().enumerate() {
                let runtime = runtimes
                    .entry((event.key.clone(), ordinal))
                    .or_insert_with(|| EntityRuntime {
                        simulation: Simulation::cold(
                            emitter,
                            u64::from(event.seed) ^ ((ordinal as u64) << 32),
                            event.transform.translation,
                            event.age,
                        ),
                        seen: None,
                    });
                if runtime.seen.is_some() {
                    failure = Some(io::Error::other(format!(
                        "Map shader particles: 1 refused actor {name}: duplicate presentation identity {:?}",
                        event.key
                    )));
                    break 'events;
                }
                runtime.seen = Some(at);
            }
        }
        drop(register_span);
        let advance_span = viewer_runtime::profiling::span("entity_advance");
        {
            for (name, runtimes) in self.0.iter_mut() {
                let Some((scale, emitters)) = entities.get(name) else {
                    continue;
                };
                let mut seen = Vec::new();
                let mut members = Vec::new();
                for ((_, ordinal), runtime) in runtimes.iter_mut() {
                    let Some(at) = runtime.seen else {
                        continue;
                    };
                    let emitter = &emitters[*ordinal];
                    seen.push(at);
                    members.push(super::Member {
                        sim: &mut runtime.simulation,
                        emitter,
                        space: Some(super::motion::Space::new(
                            emitter.local_space,
                            emitter.system_local_space,
                            *scale,
                            events[at].transform,
                        )),
                    });
                }
                let mut start = 0;
                while start < members.len() {
                    let at = seen[start];
                    let end = start + seen[start..].iter().take_while(|&&other| other == at).count();
                    let event = &events[at];
                    super::advance_event_system(&mut members[start..end], event.age, event.emission_end);
                    start = end;
                }
            }
        }
        drop(advance_span);
        if viewer_runtime::view_record::on() {
            use viewer_runtime::view_record::add;
            let [mut runtimes, mut particles, mut advanced, mut advanced_particles] = [0; 4];
            for held in self.0.values() {
                runtimes += held.len() as u64;
                for runtime in held.values() {
                    let held = runtime.simulation.particles.len() as u64;
                    particles += held;
                    if runtime.seen.is_some() {
                        advanced += 1;
                        advanced_particles += held;
                    }
                }
            }
            add("entity effects", "events", events.len() as u64);
            add(
                "entity effects",
                "events_hidden",
                events.iter().filter(|event| event.hidden).count() as u64,
            );
            add("entity effects", "runtimes", runtimes);
            add("entity effects", "particles", particles);
            add("entity effects", "advanced", advanced);
            add("entity effects", "advanced_particles", advanced_particles);
        }
        if let Some(error) = failure {
            return Err(error);
        }
        let _retire_span = viewer_runtime::profiling::span("entity_retire");
        let alive = |runtime: &EntityRuntime| {
            runtime.seen.is_some()
                && (runtime.simulation.emitting || !runtime.simulation.particles.is_empty())
        };
        self.0.retain(|_, runtimes| {
            #[expect(clippy::mutable_key_type, reason = "asset keys cache display data outside equality and ordering")]
            let held: std::collections::BTreeSet<_> = runtimes
                .iter()
                .filter(|(_, runtime)| alive(runtime))
                .map(|((key, _), _)| key.clone())
                .collect();
            runtimes.retain(|(key, _), runtime| runtime.seen.is_some() && held.contains(key));
            !runtimes.is_empty()
        });
        Ok(())
    }


    pub(super) fn sort(&mut self, eye: super::sort::Eye) {
        for runtime in self.0.values_mut().flat_map(BTreeMap::values_mut) {
            runtime.simulation.sort(eye);
        }
    }

    pub fn living(&self, event: &viewer_models::entity_animation::Event) -> bool {
        let Some(name) = &event.definition.particle else {
            return false;
        };
        self.0.get(name).is_some_and(|runtimes| {
            runtimes
                .range((event.key.clone(), 0)..=(event.key.clone(), usize::MAX))
                .any(|(_, runtime)| !runtime.simulation.particles.is_empty())
        })
    }

    pub(super) fn packets(
        &self,
        entities: &BTreeMap<String, (f32, Vec<Emitter>)>,
        events: &[viewer_models::entity_animation::Event],
        packets: &mut Vec<DrawPacket>,
    ) {
        let tasks: Vec<_> = events
            .iter()
            .enumerate()
            .filter_map(|(actor, event)| {
                if event.hidden {
                    return None;
                }
                let name = event.definition.particle.as_ref()?;
                let (scale, emitters) = entities.get(name)?;
                #[expect(clippy::mutable_key_type, reason = "asset keys cache display data outside equality and ordering")]
                let runtimes = self.0.get(name)?;
                Some((actor, event, *scale, emitters, runtimes))
            })
            .collect();
        for (actor, event, scale, emitters, runtimes) in tasks {
            for (ordinal, emitter) in emitters.iter().enumerate() {
                let Some(runtime) = runtimes.get(&(event.key.clone(), ordinal)) else {
                    continue;
                };
                let sim = &runtime.simulation;
                let mut packet = DrawPacket::entity(emitter, scale, event);
                packet.actor = [1, actor, 0, 0];
                packet.constants.time = sim.age;
                packet.instances.reserve(sim.particles.len());
                for particle in &sim.particles {
                    let position = particle.position;
                    packet.instances.push(Instance {
                        position_size: [
                            position[0],
                            position[1],
                            position[2],
                            emitter
                                .size
                                .animate_particle(
                                    particle.size,
                                    particle.age,
                                    particle.life,
                                    sim.update_age,
                                )
                                .max(0.),
                        ],
                        rotation: particle.rotation,
                        tile: particle.tile,
                        color: std::array::from_fn(|i| {
                            emitter.color[i]
                                .animate_particle(
                                    particle.color[i],
                                    particle.age,
                                    particle.life,
                                    sim.update_age,
                                )
                                .clamp(0., 255.)
                                .trunc() as u8
                        }),
                        tail: [0; 12],
                    });
                }
                packets.push(packet);
            }
        }
    }
}

fn order_key(packet: &DrawPacket) -> (usize, [usize; 4], bool) {
    (packet.registration, packet.actor, packet.descriptor.trail)
}

pub(super) fn order(packets: &mut [DrawPacket]) {
    packets.sort_by_key(order_key);
}

const TRAIL_STRIDE: usize = 56 * 28;

pub(super) const MAX_PARTICLES: usize = i32::MAX as usize / TRAIL_STRIDE;

fn allocation_size(capacity: usize, stride: usize) -> io::Result<u64> {
    capacity
        .checked_mul(stride)
        .filter(|n| *n <= i32::MAX as usize)
        .map(|n| n as u64)
        .ok_or_else(|| io::Error::other("particle native vertex allocation overflow"))
}

fn allocation(size: u64) -> Arc<Mutex<Partial>> {
    Arc::new(Mutex::new(Partial {
        bytes: Vec::new(),
        size,
        known: Vec::new(),
    }))
}

struct InstanceRing {
    allocation: Arc<Mutex<Partial>>,
    size: u64,
    cursor: u64,
}

impl InstanceRing {
    fn new(size: u64) -> Self {
        Self {
            allocation: allocation(size),
            size,
            cursor: 0,
        }
    }

    fn append<'a>(
        &mut self,
        instances: impl Iterator<Item = &'a Instance> + Clone,
    ) -> io::Result<u64> {
        self.append_counted(instances.clone(), instances.count())
    }

    fn append_counted<'a>(
        &mut self,
        instances: impl Iterator<Item = &'a Instance>,
        count: usize,
    ) -> io::Result<u64> {
        let length = (count as u64)
            .checked_mul(48)
            .ok_or_else(|| io::Error::other("particle upload overflow"))?;
        if length > self.size {
            return Err(io::Error::other("particle upload exceeds native ring"));
        }
        if self.cursor + length >= self.size {
            self.cursor = 0;
        }
        let offset = self.cursor;
        if offset == 0 {
            self.allocation = allocation(self.size);
        }
        let mut allocation = self
            .allocation
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        allocation.bytes.truncate(offset as usize);
        allocation.bytes.reserve(length as usize);
        allocation.known.reserve(count);
        for instance in instances {
            let at = allocation.bytes.len() as u64;
            allocation
                .bytes
                .extend_from_slice(bytemuck::bytes_of(instance));
            allocation.known.push(at..at + 36);
        }
        self.cursor += length;
        Ok(offset)
    }
}

struct DrawConstants {
    scale: [f32; 4],
    object: [u8; 96],
}

impl DrawConstants {
    fn new(packet: &Packet) -> Self {
        let mut object = [0; 96];
        object[..64].copy_from_slice(bytemuck::bytes_of(&packet.world));
        let atlas = [
            0_f32,
            0.,
            packet.tiles[0] as f32,
            packet.tiles[1] as f32,
            packet.time,
        ];
        object[64..84].copy_from_slice(bytemuck::bytes_of(&atlas));
        Self {
            scale: [packet.scale[0], packet.scale[1], 0., 0.],
            object,
        }
    }
}

fn same_packet_bindings(a: &DrawPacket, b: &DrawPacket, reads_time: bool) -> bool {
    a.page == b.page
        && bytemuck::bytes_of(&a.constants.world) == bytemuck::bytes_of(&b.constants.world)
        && bytemuck::bytes_of(&a.constants.scale) == bytemuck::bytes_of(&b.constants.scale)
        && a.constants.tiles == b.constants.tiles
        && (!reads_time || a.constants.time.to_bits() == b.constants.time.to_bits())
}

fn reads_object_time(compiled: &shader_pipeline::Compiled) -> bool {
    let reads_in = |buffers: &[shader_pipeline::Buffer], slot: u32| {
        buffers
            .iter()
            .any(|b| b.binding == slot && b.reads.iter().any(|r| r.start < 84 && r.end > 80))
    };
    reads_in(&compiled.vertex.buffers, binding(3, Stage::Vertex))
        || reads_in(&compiled.pixel.buffers, binding(3, Stage::Pixel))
}

struct QuadUpload {
    native: gpu::VertexLayout,
    layout: gpu::VertexLayout,
    vertices: gpu::Slice,
}

struct ActorUpload {
    native: Vec<gpu::VertexLayout>,
    layouts: [gpu::VertexLayout; 2],
    vertices: [gpu::Slice; 2],
}

struct PacketUpload<'a> {
    layouts: &'a [gpu::VertexLayout],
    vertices: [gpu::Slice; 2],
}

#[derive(Default)]
struct OrdinaryUploads {
    quads: Vec<QuadUpload>,
    actors: Vec<ActorUpload>,
    start: u64,
    count: u64,
}

impl OrdinaryUploads {
    fn begin(&mut self, start: u64, end: u64) {
        self.actors.clear();
        self.start = start;
        self.count = (end - start) / 48;
    }

    fn packet<'a>(
        &'a mut self,
        arena: &gpu::Arena,
        layouts: &[gpu::VertexLayout],
        ring: &InstanceRing,
        quad: &[u8],
        offset: u64,
        count: u32,
    ) -> Option<PacketUpload<'a>> {
        use shader_pipeline::vertices::{NativeBuffer, pack_native};
        if layouts.len() != 2
            || layouts[0].stride != 8
            || layouts[0].step != wgpu::VertexStepMode::Vertex
            || layouts[1].stride != 48
            || layouts[1].step != wgpu::VertexStepMode::Instance
        {
            return None;
        }
        let actor_count = u32::try_from(self.count).ok()?;
        let at = if let Some(at) = self.actors.iter().position(|p| p.native == layouts) {
            at
        } else {
            let q = if let Some(at) = self.quads.iter().position(|p| p.native == layouts[0]) {
                at
            } else {
                let known = 0..quad.len() as u64;
                let buffers = BTreeMap::from([(
                    0,
                    Some(NativeBuffer {
                        bytes: quad,
                        size: quad.len() as u64,
                        offset: 0,
                        known: std::slice::from_ref(&known),
                    }),
                )]);
                let mut packed = pack_native(&layouts[..1], &buffers, 4, 1).ok()?;
                let bytes = packed.bytes.pop()?;
                let vertices = arena.vertices(&bytes).ok()?;
                self.quads.push(QuadUpload {
                    native: layouts[0].clone(),
                    layout: packed.layouts.pop()?,
                    vertices,
                });
                self.quads.len() - 1
            };
            let allocation = ring.allocation.lock().unwrap_or_else(|e| e.into_inner());
            let buffers = BTreeMap::from([(
                0,
                Some(NativeBuffer {
                    bytes: &allocation.bytes,
                    size: allocation.size,
                    offset: self.start,
                    known: &allocation.known,
                }),
            )]);
            let mut packed = pack_native(&layouts[1..], &buffers, 4, actor_count).ok()?;
            let bytes = packed.bytes.pop()?;
            let vertices = arena.vertices(&bytes).ok()?;
            let quad = &self.quads[q];
            self.actors.push(ActorUpload {
                native: layouts.to_vec(),
                layouts: [quad.layout.clone(), packed.layouts.pop()?],
                vertices: [quad.vertices.clone(), vertices],
            });
            self.actors.len() - 1
        };
        let upload = &self.actors[at];
        let first = (offset - self.start) / 48;
        let stride = upload.layouts[1].stride;
        let byte_offset = first.checked_mul(stride)?;
        let byte_length = u64::from(count).checked_mul(stride)?;
        Some(PacketUpload {
            layouts: &upload.layouts,
            vertices: [
                upload.vertices[0].clone(),
                gpu::Slice {
                    buffer: upload.vertices[1].buffer.clone(),
                    offset: upload.vertices[1].offset + byte_offset,
                    size: byte_length.max(4),
                },
            ],
        })
    }
}

#[derive(Default)]
struct Applied {
    scale: Option<[u8; 16]>,
    object: Option<[u8; 96]>,
    quad: bool,
    program: Option<usize>,
    texture: Option<(usize, usize)>,
}

impl Applied {
    fn scale(&mut self, state: &mut viewer_scene_base::shader_scene::State, bytes: &[u8]) -> bool {
        if self
            .scale
            .as_ref()
            .is_some_and(|bound| bound.as_slice() == bytes)
        {
            return true;
        }
        for stage in [Stage::Vertex, Stage::Pixel] {
            state.stream.bind_partial_constants(
                2,
                stage,
                Some(bytes),
                std::slice::from_ref(&(0..8)),
            );
        }
        self.scale = Some(bytes.try_into().expect("particle scale allocation"));
        false
    }

    fn object(&mut self, state: &mut viewer_scene_base::shader_scene::State, bytes: &[u8]) -> bool {
        if self
            .object
            .as_ref()
            .is_some_and(|bound| bound.as_slice() == bytes)
        {
            return true;
        }
        state.stream.bind_partial_constants(
            3,
            Stage::Vertex,
            Some(bytes),
            std::slice::from_ref(&(0..84)),
        );
        self.object = Some(bytes.try_into().expect("particle object allocation"));
        false
    }

    fn quad(&mut self, state: &mut viewer_scene_base::shader_scene::State, bytes: &Arc<[u8]>) -> bool {
        if self.quad {
            return true;
        }
        state.bind_vertex(0, 8, bytes.clone());
        self.quad = true;
        false
    }
}

#[derive(Default)]
struct Techniques {
    names: BTreeMap<String, [Option<usize>; 4]>,
    programs: Vec<NamedProgram>,
}

struct NamedProgram {
    name: String,
    trail: bool,
    program: Option<Program>,
    cache: shader_pipeline::stream::NativePassCache,
}

impl Techniques {
    fn get(&mut self, effect: &Arc<Effect>, descriptor: &RenderDescriptor) -> io::Result<usize> {
        let flags = usize::from(descriptor.trail) * 2 + usize::from(descriptor.billboard);
        if let Some(index) = self
            .names
            .get(&descriptor.shader)
            .and_then(|names| names[flags])
        {
            return Ok(index);
        }
        let name = descriptor.technique();
        let index = if let Some(index) = self
            .programs
            .iter()
            .position(|p| p.name == name && p.trail == descriptor.trail)
        {
            index
        } else {
            let program = Program::new(effect, &name, descriptor.trail)?;
            self.programs.push(NamedProgram {
                name,
                trail: descriptor.trail,
                program,
                cache: Default::default(),
            });
            self.programs.len() - 1
        };
        self.names.entry(descriptor.shader.clone()).or_default()[flags] = Some(index);
        Ok(index)
    }
}

struct PreviousDraw {
    packet: usize,
    cached: usize,
    trail: bool,
    pass: shader_pipeline::stream::PassSubmission,
}

pub(super) struct Renderer {
    effect: Arc<Effect>,
    pages: Vec<wgpu::TextureView>,
    samples: u32,
    indices: wgpu::Buffer,
    quad: Arc<[u8]>,
    retained: viewer_scene_base::shader_scene::State,
    max_particles: usize,
    techniques: Techniques,
    packing: packing::Uploads,
}

struct Program {
    packing: Option<Arc<packing::Plan>>,
    selection: shader_pipeline::library::Selection,
    layouts: Vec<gpu::VertexLayout>,
    state: gpu::State,
    raster: content_reader_gui::pdxshader::RasterizerState,
    batchable: bool,
    reads_time: bool,
}

impl Program {
    fn new(effect: &Arc<Effect>, name: &str, trail: bool) -> io::Result<Option<Self>> {
        shader_pipeline::library::with_recorded(effect, |effect| {
            let Some(selection) = effect.select(name).map_err(io::Error::other)? else {
                return Ok(None);
            };
            let compiled = effect.compiled(selection.index).map_err(io::Error::other)?;
            let technique = &effect.source.techniques[selection.index];
            let layouts = particle_shader::layouts(&compiled.vertex.inputs, trail)?;
            let packing = (!trail).then(|| packing::Plan::new(&layouts)).flatten();
            let recorded_reads_instance = selection.recorded().is_some_and(|fallback| {
                fallback
                    .effect
                    .compiled(fallback.index)
                    .map_or(true, |c| gpu::vertex_reads_instance_index(&c.vertex.wgsl))
            });
            let batchable = !gpu::vertex_reads_instance_index(&compiled.vertex.wgsl)
                && !recorded_reads_instance;
            let recorded_reads_time = selection.recorded().is_some_and(|fallback| {
                fallback
                    .effect
                    .compiled(fallback.index)
                    .map_or(true, |c| reads_object_time(&c))
            });
            let reads_time = reads_object_time(&compiled) || recorded_reads_time;
            let state = gpu::State::authored(&effect.source, technique).map_err(io::Error::other)?;
            Ok(Some(Self {
                packing,
                layouts,
                state,
                raster: effect.source.rasterizer(technique),
                selection,
                batchable,
                reads_time,
            }))
        })
    }
}

fn adjacent_batch_end(
    ordered: &[&DrawPacket],
    cached_ids: &[usize],
    index: usize,
    cached: usize,
    reads_time: bool,
    max_particles: usize,
) -> usize {
    let packet = ordered[index];
    let mut end = index + 1;
    let mut cursor = index + 1;
    let mut total = packet.instances.len();
    while cursor < ordered.len() {
        let next = ordered[cursor];
        if next.instances.is_empty() {
            cursor += 1;
            continue;
        }
        if next.descriptor.trail
            || cached_ids[cursor] != cached
            || !same_packet_bindings(packet, next, reads_time)
            || total.saturating_add(next.instances.len()) > max_particles
        {
            break;
        }
        total += next.instances.len();
        cursor += 1;
        end = cursor;
    }
    end
}

impl Renderer {
    pub fn new(
        device: &wgpu::Device,
        effect: Arc<Effect>,
        pages: Vec<wgpu::TextureView>,
        samples: u32,
        max_particles: usize,
    ) -> Self {
        let buffer = |label, contents, usage| {
            shader_pipeline::gpu::stats::create_buffer_init(
                &device,
                &wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                },
            )
        };
        Self {
            effect,
            pages,
            samples,
            max_particles,
            retained: Default::default(),
            techniques: Techniques::default(),
            packing: packing::Uploads::default(),
            quad: bytemuck::cast_slice(&particle_shader::QUAD).into(),
            indices: buffer(
                "native particle indices",
                bytemuck::cast_slice(&particle_shader::INDICES),
                wgpu::BufferUsages::INDEX,
            ),
        }
    }

    pub(super) fn warm(&mut self, device: &wgpu::Device, emitters: &[&Emitter]) {
        let mut stream = shader_pipeline::stream::Stream::default();
        stream.cache = std::mem::take(&mut self.retained.stream.cache);
        let mut seen = std::collections::BTreeSet::new();
        let (mut prepared, mut recorded, mut refused, mut retained) = (0, 0, 0, 0);
        for emitter in emitters {
            let name = emitter.render.technique();
            if !seen.insert((name.clone(), emitter.render.trail)) {
                continue;
            }
            let result = (|| -> io::Result<Option<shader_pipeline::stream::WarmPass>> {
                let index = self.techniques.get(&self.effect, &emitter.render)?;
                let Some(program) = &self.techniques.programs[index].program else {
                    return Ok(None);
                };
                stream.begin_frame();
                stream.select_program(&program.selection, &program.layouts);
                stream.bind_blend(program.state.blend, program.state.write_mask);
                stream.bind_rasterizer(program.raster.clone());
                for (key, sampler) in viewer_scene_base::mesh_shader::map_samplers() {
                    if key % 2 == 1 && (4..14).contains(&(key / 2)) {
                        stream.bind_texture(key / 2, Stage::Pixel, None, Some(&sampler));
                    }
                }
                stream.bind_texture(
                    0,
                    Stage::Pixel,
                    None,
                    program.state.samplers.get(&binding(0, Stage::Pixel)),
                );
                let buffers = (0..program.layouts.len())
                    .map(|slot| (slot as u32, None))
                    .collect();
                let layouts =
                    shader_pipeline::vertices::pack_native(&program.layouts, &buffers, 0, 0)
                        .map_err(io::Error::other)?
                        .layouts;
                let topology = if emitter.render.trail {
                    wgpu::PrimitiveTopology::TriangleStrip
                } else {
                    wgpu::PrimitiveTopology::TriangleList
                };
                stream
                    .warm_pass(device, &particle_pass(self.samples, topology), layouts)
                    .map(Some)
                    .map_err(io::Error::other)
            })();
            match result {
                Ok(Some(shader_pipeline::stream::WarmPass::Selected)) => prepared += 1,
                Ok(Some(shader_pipeline::stream::WarmPass::Recorded(why))) => {
                    prepared += 1;
                    recorded += 1;
                    eprintln!(
                        "particle warm-up {name:?}: recorded pipeline prepared after replacement refusal: {why}"
                    );
                }
                Ok(None) => {
                    retained += 1;
                    eprintln!(
                        "particle warm-up {name:?}: missing technique retains runtime program"
                    );
                }
                Err(why) => {
                    refused += 1;
                    eprintln!("particle warm-up {name:?} refused: {why}");
                }
            }
        }
        self.retained.stream.cache = stream.cache;
        eprintln!(
            "particle warm-up: {prepared} prepared ({recorded} recorded), {retained} retained, {refused} refused"
        );
    }

    #[expect(clippy::too_many_arguments, reason = "the arena, encoder and targets, plus the projection, eye, view, inputs and packets of one draw")]
    pub fn draw(
        &mut self,
        arena: &gpu::Arena,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        projection: [[f32; 4]; 4],
        eye: [f32; 3],
        view: usize,
        inputs: Inputs<'_>,
        packets: &[DrawPacket],
    ) -> io::Result<()> {
        let _profile = viewer_runtime::profiling::thread_span("weather_prepare_lower");
        let mut planned_uploads = std::mem::take(&mut self.packing);
        planned_uploads.clear_view();
        let mut applied = Applied::default();
        self.retained.inherit(inputs.retained);
        let ordered: Vec<_> = packets
            .iter()
            .filter(|packet| packet.views.contains(view))
            .collect();
        if viewer_runtime::view_record::on() {
            use viewer_runtime::view_record::add;
            let [mut empty, mut instances, mut trails] = [0; 3];
            for packet in &ordered {
                empty += u64::from(packet.instances.is_empty());
                instances += packet.instances.len() as u64;
                trails += u64::from(packet.descriptor.trail);
            }
            add("weather draw", "views", 1);
            add("weather draw", "packets", ordered.len() as u64);
            add("weather draw", "packets_empty", empty);
            add("weather draw", "instances", instances);
            add("weather draw", "trails", trails);
        }
        let depth = particle_depth();
        {
            let stream = &mut self.retained.stream;
            for stage in [Stage::Vertex, Stage::Pixel] {
                stream.bind_partial_constants(0, stage, Some(inputs.frame), &[0..348, 352..408]);
                stream.bind_constants(1, stage, Some(bytemuck::bytes_of(&projection)));
            }
            stream.bind_constants(2, Stage::Pixel, Some(inputs.grid));
            stream.bind_depth_stencil(depth);
            let map_samplers = viewer_scene_base::mesh_shader::map_samplers();
            for (slot, texture) in inputs.textures.iter().enumerate() {
                let slot = slot as u32 + 4;
                stream.bind_texture(
                    slot,
                    Stage::Pixel,
                    Some((*texture).clone()),
                    map_samplers.get(&binding(slot, Stage::Pixel)),
                );
            }
        }
        let quad = &self.quad;
        if ordered.iter().all(|packet| packet.instances.is_empty()) {
            if let Some(last) = ordered.last() {
                let scale = [last.constants.scale[0], last.constants.scale[1], 0., 0.];
                applied.scale(&mut self.retained, bytemuck::bytes_of(&scale));
                applied.quad(&mut self.retained, quad);
            }
            inputs.retained.inherit(&self.retained);
            planned_uploads.clear_view();
            self.packing = planned_uploads;
            return Ok(());
        }
        let mut cached_ids = Vec::with_capacity(ordered.len());
        for packet in &ordered {
            if packet.instances.is_empty() {
                cached_ids.push(0);
            } else {
                let _profile = viewer_runtime::profiling::thread_span("weather_technique");
                cached_ids.push(self.techniques.get(&self.effect, &packet.descriptor)?);
            }
        }
        let tracing = false;
        let mut pass = encoder.counted_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("compiled particles"),
            color_attachments: &[Some(targets.scene_attachment(wgpu::LoadOp::Load))],
            depth_stencil_attachment: Some(targets.depth_attachment(wgpu::LoadOp::Load)),
            ..Default::default()
        });
        let trail_size = allocation_size(self.max_particles, TRAIL_STRIDE)?;
        let [list, strip] = [
            particle_pass(self.samples, wgpu::PrimitiveTopology::TriangleList),
            particle_pass(self.samples, wgpu::PrimitiveTopology::TriangleStrip),
        ];
        let mut previous: Option<PreviousDraw> = None;
        let mut bound: Vec<Option<gpu::Slice>> = Vec::new();
        let mut drawn = 0u64;
        let mut uploads = OrdinaryUploads::default();
        shader_pipeline::gpu::stats::state();
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        let mut ring = InstanceRing::new(allocation_size(self.max_particles, 48)?);
        let mut actor = None;
        let mut ordinary_offset = 0;
        let mut merged_instances: Vec<Instance> = Vec::new();
        let mut index = 0;
        while index < ordered.len() {
            let packet = ordered[index];
            let key_actor = (packet.registration, packet.actor);
            if actor != Some(key_actor) {
                actor = Some(key_actor);
                let scale = [packet.constants.scale[0], packet.constants.scale[1], 0., 0.];
                applied.scale(&mut self.retained, bytemuck::bytes_of(&scale));
                applied.quad(&mut self.retained, quad);
                let instances = ordered[index..]
                    .iter()
                    .take_while(|p| (p.registration, p.actor) == key_actor && !p.descriptor.trail)
                    .flat_map(|p| &p.instances);
                ordinary_offset = ring.append(instances)?;
                uploads.begin(ordinary_offset, ring.cursor);
            }
            if packet.instances.is_empty() {
                index += 1;
                continue;
            }
            let trail = if packet.descriptor.trail {
                let vertices = particle_shader::trail::vertices(
                    &packet.instances,
                    eye,
                    packet.constants.scale[1],
                    packet.descriptor.billboard,
                )?;
                if vertices.is_empty() {
                    index += 1;
                    continue;
                }
                Some(vertices)
            } else {
                None
            };
            drawn += 1;
            let cached = cached_ids[index];
            let named = &mut self.techniques.programs[cached];
            let (name, program, native_cache) = (
                named.name.as_str(),
                &named.program,
                named.program.as_ref().map(|_| &mut named.cache),
            );
            let mut end = if !tracing
                && trail.is_none()
                && let Some(program) = program
                    .as_ref()
                    .filter(|p| p.batchable && p.packing.is_some())
            {
                adjacent_batch_end(
                    &ordered,
                    &cached_ids,
                    index,
                    cached,
                    program.reads_time,
                    self.max_particles,
                )
            } else {
                index + 1
            };
            let direct_merged = if end > index + 1 {
                merged_instances.clear();
                for p in &ordered[index..end] {
                    if !p.instances.is_empty() {
                        merged_instances.extend_from_slice(&p.instances);
                    }
                }
                let plan = program
                    .as_ref()
                    .and_then(|p| p.packing.as_ref())
                    .expect("checked above");
                match planned_uploads.packet_direct(arena, plan, quad, &merged_instances) {
                    packing::Attempt::Handled(Some(upload)) => Some(upload),
                    packing::Attempt::Handled(None) | packing::Attempt::Unproved => {
                        end = index + 1;
                        None
                    }
                }
            } else {
                None
            };
            let rep = ordered[end - 1];
            let constants = DrawConstants::new(&rep.constants);
            let scale = bytemuck::bytes_of(&constants.scale);
            let object = constants.object.as_slice();
            if applied.program != Some(cached) {
                let stream = &mut self.retained.stream;
                match program.as_ref() {
                    Some(program) => {
                        stream.select_program(&program.selection, &program.layouts);
                        stream.bind_blend(program.state.blend, program.state.write_mask);
                        stream.bind_rasterizer(program.raster.clone());
                    }
                    None => {
                        stream.bind_program(None, Vec::new());
                        stream.bind_blend(None, wgpu::ColorWrites::ALL);
                        stream.bind_rasterizer(Default::default());
                    }
                }
                applied.program = Some(cached);
            }
            applied.scale(&mut self.retained, scale);
            applied.object(&mut self.retained, object);
            let texture = Some((packet.page, cached));
            if applied.texture != texture {
                self.retained.stream.bind_texture(
                    0,
                    Stage::Pixel,
                    Some(self.pages[packet.page].clone()),
                    program
                        .as_ref()
                        .and_then(|program| program.state.samplers.get(&binding(0, Stage::Pixel))),
                );
                applied.texture = texture;
            }
            let mut packet_offset = ordinary_offset;
            if let Some(vertices) = &trail {
                let upload: &[u8] = bytemuck::cast_slice(vertices);
                if upload.len() as u64 > trail_size {
                    return Err(io::Error::other(
                        "particle upload exceeds native vertex allocation",
                    ));
                }
                let written = Partial {
                    bytes: upload.to_vec(),
                    size: trail_size,
                    known: std::iter::once(0..upload.len() as u64).collect(),
                };
                self.retained
                    .bind_partial_vertex(0, 28, Arc::new(Mutex::new(written)), 0);
                applied.quad = false;
            } else {
                applied.quad(&mut self.retained, quad);
                ordinary_offset += (packet.instances.len() * 48) as u64;
                for k in (index + 1)..end {
                    let next = ordered[k];
                    let next_actor = (next.registration, next.actor);
                    if actor != Some(next_actor) {
                        actor = Some(next_actor);
                        let instances = ordered[k..]
                            .iter()
                            .take_while(|p| {
                                (p.registration, p.actor) == next_actor && !p.descriptor.trail
                            })
                            .flat_map(|p| &p.instances);
                        ordinary_offset = ring.append(instances)?;
                        uploads.begin(ordinary_offset, ring.cursor);
                    }
                    if !next.instances.is_empty() {
                        packet_offset = ordinary_offset;
                        ordinary_offset += (next.instances.len() * 48) as u64;
                    }
                }
                self.retained
                    .bind_partial_vertex(1, 48, ring.allocation.clone(), packet_offset);
            }
            let count =
                u32::try_from(trail.as_ref().map_or(4, Vec::len)).map_err(io::Error::other)?;
            let instances = if trail.is_some() {
                1
            } else if end > index + 1 {
                u32::try_from(merged_instances.len()).map_err(io::Error::other)?
            } else {
                u32::try_from(packet.instances.len()).map_err(io::Error::other)?
            };
            let upload = if let Some(upload) = direct_merged {
                Some(upload)
            } else if trail.is_none() {
                program.as_ref().and_then(|program| {
                    let attempt = program
                        .packing
                        .as_ref()
                        .map_or(packing::Attempt::Unproved, |plan| {
                            planned_uploads.packet_direct(arena, plan, quad, &packet.instances)
                        });
                    match attempt {
                        packing::Attempt::Handled(upload) => {
                            upload
                        }
                        packing::Attempt::Unproved => uploads.packet(
                            arena,
                            &program.layouts,
                            &ring,
                            quad,
                            packet_offset,
                            instances,
                        ),
                    }
                })
            } else {
                None
            };
            let preceding = previous
                .as_ref()
                .filter(|last| {
                    program.is_some()
                        && last.cached == cached
                        && last.trail == trail.is_some()
                        && same_packet_bindings(rep, ordered[last.packet], true)
                })
                .map(|last| &last.pass);
            let template = if trail.is_some() { &strip } else { &list };
            let profile = viewer_runtime::profiling::thread_span("weather_native_draw_setup");
            let submission = self.retained.prepare_with_cache(
                arena,
                format_args!("particle {name}"),
                template,
                count,
                instances,
                upload
                    .as_ref()
                    .map(|p| shader_pipeline::stream::NativePrepared {
                        layouts: p.layouts,
                        vertices: &p.vertices,
                    }),
                preceding,
                native_cache,
            )?;
            drop(profile);
            let pipeline = &submission.pass.pipeline;
            let same = previous
                .as_ref()
                .filter(|last| Arc::ptr_eq(&last.pass.pipeline, pipeline))
                .map(|last| &last.pass.bindings);
            if same.is_none() {
                shader_pipeline::gpu::stats::pipeline();
                pass.set_pipeline(&pipeline.pipeline);
                pass.set_stencil_reference(submission.pass.stencil_reference.unwrap_or(0));
                shader_pipeline::gpu::stats::state();
                pass.set_blend_constant(wgpu::Color::WHITE);
            }
            submission.pass.bindings.bind_after(&mut pass, same);
            for (slot, buffer) in submission.vertices.iter().enumerate() {
                let held = bound.get(slot).and_then(Option::as_ref);
                if held.is_some_and(|held: &gpu::Slice| {
                    held.buffer == buffer.buffer
                        && held.offset == buffer.offset
                        && held.size == buffer.size
                }) {
                    continue;
                }
                shader_pipeline::gpu::stats::state();
                pass.set_vertex_buffer(slot as u32, buffer.slice());
                if bound.len() <= slot {
                    bound.resize(slot + 1, None);
                }
                bound[slot] = Some(buffer.clone());
            }
            if trail.is_some() {
                shader_pipeline::gpu::stats::draw();
                pass.draw(0..count, 0..instances);
            } else {
                shader_pipeline::gpu::stats::draw();
                pass.draw_indexed(0..6, 0, 0..instances);
            }
            previous = Some(PreviousDraw {
                packet: end - 1,
                cached,
                trail: trail.is_some(),
                pass: submission.pass,
            });
            index = end;
        }
        inputs.retained.inherit(&self.retained);
        planned_uploads.clear_view();
        self.packing = planned_uploads;
        viewer_runtime::view_record::add("weather draw", "packets_drawn", drawn);
        Ok(())
    }
}

fn particle_depth() -> content_reader_gui::pdxshader::DepthStencilState {
    content_reader_gui::pdxshader::DepthStencilState {
        depth_enable: true,
        depth_write_mask: 0,
        depth_function: 3,
        stencil_enable: false,
        ..Default::default()
    }
}

fn particle_pass(samples: u32, topology: wgpu::PrimitiveTopology) -> gpu::Pass {
    let depth = particle_depth();
    gpu::Pass {
        vertices: Vec::new(),
        primitive: wgpu::PrimitiveState {
            topology,
            ..Default::default()
        },
        depth_stencil: Some(
            gpu::depth_stencil(&depth, &Default::default(), gpu_contract::DEPTH_FORMAT).0,
        ),
        multisample: wgpu::MultisampleState {
            count: samples,
            ..Default::default()
        },
        targets: vec![Some(wgpu::ColorTargetState {
            format: gpu_contract::SCENE_FORMAT,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })],
        instanced: 0,
        stream: None,
        vertex_color_tint: None,
    }
}

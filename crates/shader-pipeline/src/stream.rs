
use super::{
    binding, gpu,
    library::Selection,
    vertices::{Declaration, Vertices},
};
use content_reader_layers::content::diagnostics::{self, Diagnostics};
use content_reader_gui::pdxshader::{Address, DepthStencilState, RasterizerState, program::{Filter, Sampler, Stage}};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

type TextureMap = BTreeMap<u32, Option<gpu::TextureBinding>>;

fn same_snapshot<T: PartialEq + ?Sized>(a: &Arc<T>, b: &Arc<T>) -> bool {
    Arc::ptr_eq(a, b) || **a == **b
}

pub enum WarmPass {
    Selected,
    Recorded(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alpha {
    Authored,
    Cover,
    Accumulate,
}

const OVER: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::One,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};

#[derive(Clone)]
pub struct Binds {
    program: Option<(Selection, Layout)>,
    vertex_strides: Arc<BTreeMap<u32, u64>>,
    state: gpu::State,
    sampler_keys: Arc<BTreeMap<u32, [u32; 10]>>,
    depth_stencil: Option<DepthStencilState>,
    rasterizer: Option<RasterizerState>,
    constants: BTreeMap<u32, Vec<u8>>,
    known_constants: BTreeMap<u32, Vec<std::ops::Range<u32>>>,
    textures: TextureMap,
    texture_snapshot: Option<Arc<TextureMap>>,
}

pub struct Stream {
    program: Option<(Selection, Layout)>,
    vertex_strides: Arc<BTreeMap<u32, u64>>,
    state: gpu::State,
    sampler_keys: Arc<BTreeMap<u32, [u32; 10]>>,
    depth_stencil: Option<DepthStencilState>,
    rasterizer: Option<RasterizerState>,
    constants: BTreeMap<u32, Vec<u8>>,
    known_constants: BTreeMap<u32, Vec<std::ops::Range<u32>>>,
    textures: TextureMap,
    texture_snapshot: Option<Arc<TextureMap>>,
    null_textures: BTreeMap<super::TextureKind, gpu::TextureBinding>,
    last_pass: Option<ResolvedPass>,
    pub cache: gpu::Cache,
    pub refused: BTreeMap<String, u64>,
    builds: Option<Builds>,
    waits: u32,
}

type Target = (wgpu::TextureFormat, u32, wgpu::PrimitiveTopology);

struct Build {
    gui: bool,
    selection: Selection,
    state: gpu::State,
    target: Target,
    made: Option<(gpu::Cached, Diagnostics)>,
}

impl Build {
    fn is(&self, gui: bool, selection: &Selection, state: &gpu::State, target: Target) -> bool {
        if self.gui != gui
            || self.selection.effect.id != selection.effect.id
            || self.selection.index != selection.index
            || self.target != target
        {
            return false;
        }
        let compiled = selection
            .effect
            .compiled_now(selection.index)
            .and_then(Result::ok);
        gpu::same_packed(&self.state, state, compiled.as_deref())
    }
}

#[derive(Clone, Default)]
pub struct Builds(Arc<Mutex<Vec<Build>>>);

fn lock(builds: &Mutex<Vec<Build>>) -> std::sync::MutexGuard<'_, Vec<Build>> {
    builds.lock().unwrap_or_else(|error| error.into_inner())
}

impl Builds {
    fn take_or_start(
        &self,
        gui: bool,
        device: &wgpu::Device,
        selection: &Selection,
        state: &gpu::State,
        target: Target,
    ) -> Option<(gpu::Cached, Diagnostics)> {
        let mut builds = lock(&self.0);
        if let Some(at) = builds
            .iter()
            .position(|build| build.is(gui, selection, state, target))
        {
            return match builds[at].made {
                Some(_) => builds.swap_remove(at).made,
                None => None,
            };
        }
        builds.push(Build {
            gui,
            selection: selection.clone(),
            state: state.clone(),
            target,
            made: None,
        });
        drop(builds);
        let build = {
            let (shared, device, selection, state) = (
                Arc::clone(&self.0),
                device.clone(),
                selection.clone(),
                state.clone(),
            );
            let building = gpu::Building::start();
            move || {
                let _building = building;
                let (format, samples, topology) = target;
                let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let mut cache = gpu::Cache::default();
                    cache.gui = gui;
                    cache.build_packed(&device, &selection, &state, format, samples, topology)
                }))
                .unwrap_or_else(|_| {
                    (
                        Err("a GUI pipeline build panicked".into()),
                        Diagnostics::default(),
                    )
                });
                if let Some(build) = lock(&shared)
                    .iter_mut()
                    .find(|build| build.is(gui, &selection, &state, target))
                {
                    build.made = Some(made);
                }
            }
        };
        match std::thread::Builder::new()
            .name("GUI pipeline builds".into())
            .spawn(job_priority::carry(build))
        {
            Ok(_) => None,
            Err(error) => {
                lock(&self.0).retain(|build| !build.is(gui, selection, state, target));
                Some((
                    Err(format!(
                        "GUI pipeline builds could not start a thread: {error}"
                    )),
                    Diagnostics::default(),
                ))
            }
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Layout {
    Packed(Declaration),
    Native(Arc<[gpu::VertexLayout]>),
}

impl Layout {
    fn matches(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Native(a), Self::Native(b)) => same_snapshot(a, b),
            _ => self == other,
        }
    }
}

struct PassInputs {
    effect: uuid::Uuid,
    technique: usize,
    layout: Layout,
    strides: Arc<BTreeMap<u32, u64>>,
    blend: Option<wgpu::BlendState>,
    write_mask: wgpu::ColorWrites,
    samplers: Arc<BTreeMap<u32, [u32; 10]>>,
    depth: Option<DepthStencilState>,
    raster: Option<[u32; 8]>,
    template: gpu::Pass,
    vertices: Option<Vec<gpu::VertexLayout>>,
}

fn raster_key(state: &RasterizerState) -> [u32; 8] {
    [
        state.fill_mode,
        state.cull_mode,
        u32::from(state.front_ccw),
        state.depth_bias as u32,
        state.depth_bias_clamp.to_bits(),
        state.slope_scaled_depth_bias.to_bits(),
        u32::from(state.scissor),
        u32::from(state.multisample),
    ]
}

impl PassInputs {
    fn new(stream: &Stream, template: &gpu::Pass, vertices: Option<&[gpu::VertexLayout]>) -> Self {
        let (selection, layout) = stream.program.as_ref().expect("selected pass");
        Self {
            effect: selection.effect.id,
            technique: selection.index,
            layout: layout.clone(),
            strides: stream.vertex_strides.clone(),
            blend: stream.state.blend,
            write_mask: stream.state.write_mask,
            samplers: stream.sampler_keys.clone(),
            depth: stream.depth_stencil.clone(),
            raster: stream.rasterizer.as_ref().map(raster_key),
            template: template.clone(),
            vertices: vertices.map(<[_]>::to_vec),
        }
    }

    fn matches(
        &self,
        stream: &Stream,
        template: &gpu::Pass,
        vertices: Option<&[gpu::VertexLayout]>,
    ) -> bool {
        let Some((selection, layout)) = &stream.program else {
            return false;
        };
        self.effect == selection.effect.id
            && self.technique == selection.index
            && self.layout.matches(layout)
            && same_snapshot(&self.strides, &stream.vertex_strides)
            && self.blend == stream.state.blend
            && self.write_mask == stream.state.write_mask
            && same_snapshot(&self.samplers, &stream.sampler_keys)
            && self.depth == stream.depth_stencil
            && self.raster == stream.rasterizer.as_ref().map(raster_key)
            && self.template == *template
            && self.vertices.as_deref() == vertices
    }
}

type PipelineResolution = (Arc<gpu::Pipeline>, Selection, Option<u32>, Option<bool>);

struct ResolvedPass {
    inputs: PassInputs,
    pipeline: Arc<gpu::Pipeline>,
    selection: Selection,
    stencil_reference: Option<u32>,
    scissor_enabled: Option<bool>,
    diagnostics: Diagnostics,
}

impl Default for Stream {
    fn default() -> Self {
        Self {
            program: None,
            vertex_strides: Arc::default(),
            state: gpu::State {
                samplers: BTreeMap::new(),
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            },
            sampler_keys: Arc::default(),
            depth_stencil: None,
            rasterizer: None,
            constants: BTreeMap::new(),
            known_constants: BTreeMap::new(),
            textures: BTreeMap::new(),
            texture_snapshot: None,
            null_textures: BTreeMap::new(),
            last_pass: None,
            cache: gpu::Cache::default(),
            refused: BTreeMap::new(),
            builds: None,
            waits: 0,
        }
    }
}

pub struct Submission {
    pub pipeline: Arc<gpu::Pipeline>,
    pub draw: gpu::Draw,
}

pub struct PassSubmission {
    pub pipeline: Arc<gpu::Pipeline>,
    pub bindings: gpu::Bindings,
    pub stencil_reference: Option<u32>,
    pub scissor_enabled: Option<bool>,
}

pub struct NativePrepared<'a> {
    pub layouts: &'a [gpu::VertexLayout],
    pub vertices: &'a [gpu::Slice],
}

struct NativeBindings {
    textures: Arc<TextureMap>,
    program: gpu::BindingProgram,
    used: u64,
}

impl NativeBindings {
    fn matches(&self, stream: &Stream) -> bool {
        stream
            .texture_snapshot
            .as_ref()
            .is_some_and(|snapshot| Arc::ptr_eq(snapshot, &self.textures))
            || *self.textures == stream.textures
    }
}

#[derive(Default)]
pub struct NativePassCache {
    resolved: Option<ResolvedPass>,
    bindings: Vec<NativeBindings>,
    frame: u64,
    pending: Option<NativeBindings>,
}

impl NativePassCache {
}

pub struct NativeSubmission {
    pub pass: PassSubmission,
    pub vertices: Vec<gpu::Slice>,
}

impl Stream {
    pub fn gui() -> Self {
        let mut stream = Self::default();
        stream.cache.gui = true;
        stream
    }




    pub fn binds(&self) -> Binds {
        Binds {
            program: self.program.clone(),
            vertex_strides: self.vertex_strides.clone(),
            state: self.state.clone(),
            sampler_keys: self.sampler_keys.clone(),
            depth_stencil: self.depth_stencil.clone(),
            rasterizer: self.rasterizer.clone(),
            constants: self.constants.clone(),
            known_constants: self.known_constants.clone(),
            textures: self.textures.clone(),
            texture_snapshot: self.texture_snapshot.clone(),
        }
    }

    pub fn restore(&mut self, binds: &Binds) {
        self.program.clone_from(&binds.program);
        self.vertex_strides.clone_from(&binds.vertex_strides);
        self.state.clone_from(&binds.state);
        self.sampler_keys.clone_from(&binds.sampler_keys);
        self.depth_stencil.clone_from(&binds.depth_stencil);
        self.rasterizer.clone_from(&binds.rasterizer);
        self.constants.clone_from(&binds.constants);
        self.known_constants.clone_from(&binds.known_constants);
        self.textures.clone_from(&binds.textures);
        self.texture_snapshot.clone_from(&binds.texture_snapshot);
    }

    pub fn inherit_bindings(&mut self, caller: &Self) {
        self.program = caller.program.clone();
        self.vertex_strides = caller.vertex_strides.clone();
        self.state = caller.state.clone();
        self.sampler_keys = caller.sampler_keys.clone();
        self.depth_stencil = caller.depth_stencil.clone();
        self.rasterizer = caller.rasterizer.clone();
        self.constants = caller.constants.clone();
        self.known_constants = caller.known_constants.clone();
        self.textures = caller.textures.clone();
        self.texture_snapshot = caller.texture_snapshot.clone();
    }

    pub fn bind_blend(&mut self, blend: Option<wgpu::BlendState>, write_mask: wgpu::ColorWrites) {
        self.state.blend = blend;
        self.state.write_mask = write_mask;
    }

    pub fn blend(&self) -> (Option<wgpu::BlendState>, wgpu::ColorWrites) {
        (self.state.blend, self.state.write_mask)
    }

    pub fn apply_alpha(&mut self, alpha: Alpha) {
        match alpha {
            Alpha::Authored => {}
            Alpha::Cover => {
                let blend = self.state.blend.get_or_insert(wgpu::BlendState::REPLACE);
                blend.alpha = OVER;
            }
            Alpha::Accumulate => {
                if let Some(blend) = &mut self.state.blend {
                    blend.alpha = OVER;
                }
                self.state.write_mask = wgpu::ColorWrites::ALL;
            }
        }
    }

    pub fn bind_program(&mut self, selection: Option<Selection>, vertices: Vec<gpu::VertexLayout>) {
        if let Some(selection) = selection {
            self.program = Some((selection, Layout::Native(vertices.into())));
        }
    }

    pub fn select_program(&mut self, selection: &Selection, vertices: &[gpu::VertexLayout]) {
        if self.program.as_ref().is_some_and(|(bound, layout)| {
            bound.effect.id == selection.effect.id
                && bound.index == selection.index
                && matches!(layout, Layout::Native(bound) if bound.as_ref() == vertices)
        }) {
            return;
        }
        self.bind_program(Some(selection.clone()), vertices.to_vec());
    }

    pub fn bind_vertex_stride(&mut self, slot: u32, stride: u64) {
        if self.vertex_strides.get(&slot) != Some(&stride) {
            Arc::make_mut(&mut self.vertex_strides).insert(slot, stride);
        }
    }

    pub fn vertex_layouts(&self) -> Result<Vec<gpu::VertexLayout>, String> {
        let (_, layout) = self.program.as_ref().ok_or(
            "null technique needs the preceding native program, which has not been supplied",
        )?;
        let Layout::Native(vertices) = layout else {
            return Err("packed vertex decoding requires prepare".into());
        };
        let mut vertices = vertices.to_vec();
        for (slot, vertex) in vertices.iter_mut().enumerate() {
            if let Some(stride) = self.vertex_strides.get(&(slot as u32)) {
                vertex.stride = *stride;
            }
        }
        Ok(vertices)
    }

    pub fn bind_depth_stencil(&mut self, state: DepthStencilState) {
        self.depth_stencil = Some(state);
    }

    pub fn bind_rasterizer(&mut self, state: RasterizerState) {
        self.rasterizer = Some(state);
    }

    pub fn begin_frame(&mut self) {
        *self = Self {
            cache: std::mem::take(&mut self.cache),
            null_textures: std::mem::take(&mut self.null_textures),
            builds: self.builds.take(),
            ..Default::default()
        };
    }

    pub fn warm_pass(
        &mut self,
        device: &wgpu::Device,
        template: &gpu::Pass,
        vertices: Vec<gpu::VertexLayout>,
    ) -> Result<WarmPass, String> {
        let selection = &self
            .program
            .as_ref()
            .ok_or("no selected warm-up program")?
            .0;
        let (mut pass, _, _) = self.pass_state(template);
        pass.vertices = vertices;
        match self.cache.get_pass(device, selection, &self.state, &pass) {
            Ok(_) => Ok(WarmPass::Selected),
            Err(why) => {
                let recorded = selection.recorded().ok_or_else(|| why.clone())?;
                self.cache
                    .get_pass(device, &recorded, &self.state, &pass)
                    .map(|_| WarmPass::Recorded(why))
            }
        }
    }

    pub fn invalidate_bindings(&mut self) {
        self.program = None;
        self.vertex_strides = Arc::default();
        self.depth_stencil = None;
        self.rasterizer = None;
        self.state.samplers.clear();
        self.sampler_keys = Arc::default();
        self.constants.clear();
        self.known_constants.clear();
        self.textures.clear();
        self.texture_snapshot = None;
    }

    pub fn bind_effect(
        &mut self,
        selection: Option<Selection>,
        declaration: Declaration,
    ) -> Result<(), String> {
        let Some(selection) = selection else {
            self.bind_blend(None, wgpu::ColorWrites::ALL);
            return Ok(());
        };
        let blend = |selection: &Selection| {
            gpu::blend(
                &selection.effect.source,
                &selection.effect.source.techniques[selection.index],
            )
        };
        let (selection, blend) = match blend(&selection) {
            Ok(state) => (selection, Ok(state)),
            Err(error) => match selection.fall_back(&error) {
                Some(recorded) => {
                    let state = blend(&recorded);
                    (recorded, state)
                }
                None => (selection, Err(error)),
            },
        };
        self.program = Some((selection, Layout::Packed(declaration)));
        let (blend, mask) = blend?;
        self.bind_blend(blend, mask);
        Ok(())
    }

    pub fn forget_program(&mut self) {
        self.program = None;
    }

    pub fn bind_constants(&mut self, slot: u32, stage: Stage, bytes: Option<&[u8]>) {
        if let Some(bytes) = bytes {
            self.write_constants(binding(slot, stage), bytes);
            self.known_constants.remove(&binding(slot, stage));
        }
    }

    fn write_constants(&mut self, key: u32, bytes: &[u8]) {
        let retained = self.constants.entry(key).or_default();
        retained.clear();
        retained.extend_from_slice(bytes);
    }

    pub fn bind_partial_constants(
        &mut self,
        slot: u32,
        stage: Stage,
        bytes: Option<&[u8]>,
        known: &[std::ops::Range<u32>],
    ) {
        if let Some(bytes) = bytes {
            self.write_constants(binding(slot, stage), bytes);
            let retained = self
                .known_constants
                .entry(binding(slot, stage))
                .or_default();
            retained.clear();
            retained.extend_from_slice(known);
        }
    }

    fn check_constants(&self, pipeline: &gpu::Pipeline) -> Result<(), String> {
        for (binding, known) in &self.known_constants {
            let physical = u32::try_from(self.constants[binding].len())
                .map_err(|_| "native constant allocation exceeds u32")?;
            pipeline.check_initialized(*binding, physical, known)?;
        }
        Ok(())
    }

    fn set_sampler(&mut self, key: u32, sampler: Sampler) {
        let bits = gpu::sampler_key(&sampler);
        if self.sampler_keys.get(&key) != Some(&bits) {
            Arc::make_mut(&mut self.sampler_keys).insert(key, bits);
        }
        self.state.samplers.insert(key, sampler);
    }

    pub fn bind_texture(
        &mut self,
        slot: u32,
        stage: Stage,
        texture: Option<wgpu::TextureView>,
        sampler: Option<&Sampler>,
    ) {
        self.bind_formatted_texture(slot, stage, texture.map(Into::into), sampler);
    }

    pub fn bind_formatted_texture(
        &mut self,
        slot: u32,
        stage: Stage,
        texture: Option<gpu::TextureBinding>,
        sampler: Option<&Sampler>,
    ) {
        let slot = sampler.map_or(slot, |sampler| sampler.index);
        let key = binding(slot, stage);
        if self.textures.get(&key) != Some(&texture) {
            self.textures.insert(key, texture);
            self.texture_snapshot = None;
        }
        if let Some(sampler) = sampler {
            if self.state.samplers.get(&key) != Some(sampler) {
                self.set_sampler(key, sampler.clone());
            }
        } else if stage == Stage::Vertex {
            self.set_sampler(
                key,
                Sampler {
                    name: "D3D11 null sampler".into(),
                    index: slot,
                    cube: false,
                    mag: Filter::Linear,
                    min: Filter::Linear,
                    mip: Filter::Linear,
                    u: Address::Clamp,
                    v: Address::Clamp,
                    w: Address::Clamp,
                    lod_bias: 0.,
                    min_lod: i32::MIN,
                    max_lod: i32::MAX,
                },
            );
        }
    }

    pub fn forget_texture(&mut self, slot: u32, stage: Stage, sampler: Option<&Sampler>) {
        self.bind_texture(slot, stage, None, sampler);
        let slot = sampler.map_or(slot, |sampler| sampler.index);
        if self.textures.remove(&binding(slot, stage)).is_some() {
            self.texture_snapshot = None;
        }
    }

    pub fn defer_builds(&mut self, builds: Option<Builds>) {
        self.builds = builds;
    }

    pub fn take_waiting(&mut self) -> bool {
        std::mem::take(&mut self.waits) != 0
    }

    fn packed(
        &mut self,
        device: &wgpu::Device,
        selection: &Selection,
        (format, samples, topology): Target,
    ) -> Option<gpu::Cached> {
        if let Some(found) =
            self.cache
                .find_packed(selection, &self.state, (format, samples, topology))
        {
            return Some(found);
        }
        if let Some(builds) = &self.builds
            && !self
                .cache
                .ready(device, selection, &self.state, format, samples, topology)
        {
            let made = builds.take_or_start(
                self.cache.gui,
                device,
                selection,
                &self.state,
                (format, samples, topology),
            )?;
            self.cache
                .adopt_packed(selection, &self.state, (format, samples, topology), made);
        }
        Some(
            self.cache
                .get(device, selection, &self.state, format, samples, topology),
        )
    }

    pub fn warm(
        &mut self,
        device: &wgpu::Device,
        selection: &Selection,
        (default_blend, alpha): (bool, Alpha),
        (format, samples, topology): Target,
    ) {
        let blend = |selection: &Selection| {
            let source = &selection.effect.source;
            gpu::blend(source, &source.techniques[selection.index])
        };
        let (selection, (blend, mask)) = match blend(selection) {
            Ok(state) => (selection.clone(), state),
            Err(_) => match selection.recorded() {
                Some(recorded) => match blend(&recorded) {
                    Ok(state) => (recorded, state),
                    Err(_) => return,
                },
                None => return,
            },
        };
        let source = &selection.effect.source;
        let kept = self.blend();
        self.invalidate_bindings();
        if default_blend {
            self.bind_blend(None, wgpu::ColorWrites::ALL);
        } else {
            self.bind_blend(blend, mask);
        }
        self.apply_alpha(alpha);
        for sampler in source.common.samplers.iter().chain(&source.pixel.samplers) {
            self.bind_texture(sampler.index, Stage::Pixel, None, Some(sampler));
        }
        for sampler in &source.vertex.samplers {
            self.bind_texture(sampler.index, Stage::Vertex, None, Some(sampler));
        }
        if self
            .cache
            .get(device, &selection, &self.state, format, samples, topology)
            .is_err()
            && let Some(recorded) = selection.recorded()
        {
            drop(
                self.cache
                    .get(device, &recorded, &self.state, format, samples, topology),
            );
        }
        self.invalidate_bindings();
        self.bind_blend(kept.0, kept.1);
    }

    fn wait(&mut self) -> String {
        self.waits += 1;
        "its pipeline is being built".into()
    }

    pub fn prepare(
        &mut self,
        arena: &gpu::Arena,
        label: &str,
        bytes: &[u8],
        stride: usize,
        count: usize,
        topology: wgpu::PrimitiveTopology,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Result<Submission, String> {
        let waits = self.waits;
        let result = self
            .prepare_inner(arena, bytes, stride, count, topology, format, samples)
            .map_err(|reason| format!("native draw {label:?}: {reason}"));
        if let Err(reason) = &result
            && self.waits == waits
        {
            self.refuse(arena, label, reason);
        }
        result
    }

    fn prepare_inner(
        &mut self,
        arena: &gpu::Arena,
        bytes: &[u8],
        stride: usize,
        count: usize,
        topology: wgpu::PrimitiveTopology,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Result<Submission, String> {
        match self.prepare_packet_inner(arena, bytes, stride, count, topology, format, samples)? {
            gpu::batch::Packet::Native { pipeline, draw } => Ok(Submission { pipeline, draw }),
            gpu::batch::Packet::Batched(_) => {
                Err("GUI batch packet requires its sprite pass".into())
            }
        }
    }

    pub fn prepare_packet(
        &mut self,
        arena: &gpu::Arena,
        label: &str,
        bytes: &[u8],
        stride: usize,
        count: usize,
        topology: wgpu::PrimitiveTopology,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Result<gpu::batch::Packet, String> {
        let waits = self.waits;
        let result = self
            .prepare_packet_inner(arena, bytes, stride, count, topology, format, samples)
            .map_err(|reason| format!("native draw {label:?}: {reason}"));
        if let Err(reason) = &result
            && self.waits == waits
        {
            self.refuse(arena, label, reason);
        }
        result
    }

    fn prepare_packet_inner(
        &mut self,
        arena: &gpu::Arena,
        bytes: &[u8],
        stride: usize,
        count: usize,
        topology: wgpu::PrimitiveTopology,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Result<gpu::batch::Packet, String> {
        let (mut selection, declaration) = self.program.clone().ok_or(
            "null technique needs the preceding native program, which has not been supplied",
        )?;
        let Layout::Packed(declaration) = declaration else {
            return Err("native vertex buffers require prepare_pass".into());
        };
        let device = arena.device();
        let target = (format, samples, topology);
        let pipeline = match self.packed(device, &selection, target) {
            None => return Err(self.wait()),
            Some(Ok(pipeline)) => pipeline,
            Some(Err(error)) => {
                let recorded = selection.fall_back(&error).ok_or(error)?;
                let Some(pipeline) = self.packed(device, &recorded, target) else {
                    return Err(self.wait());
                };
                selection = recorded;
                pipeline?
            }
        };
        let compiled = selection.effect.compiled(selection.index)?;
        let kinds = || {
            compiled
                .vertex
                .textures
                .iter()
                .chain(&compiled.pixel.textures)
        };
        self.null_textures(arena.device(), &selection, kinds())?;
        self.check_constants(&pipeline)?;
        let bound = |binding| match self.textures.get(&binding)? {
            Some(view) => Some(pipeline.sampled_texture(binding, view)),
            None => {
                let (_, kind) = kinds().find(|(key, _)| *key == binding)?;
                self.null_textures.get(kind).map(|bound| &bound.view)
            }
        };
        if self.builds.is_some() && pipeline.start_variant(device, bound) {
            return Err(self.wait());
        }
        let draw = pipeline
            .packet(
                arena,
                |binding| self.constants.get(&binding).map(Vec::as_slice),
                |binding| match self.textures.get(&binding)? {
                    Some(view) => Some(view),
                    None => {
                        let (_, kind) = kinds().find(|(key, _)| *key == binding)?;
                        self.null_textures.get(kind)
                    }
                },
                &Vertices {
                    declaration,
                    bytes,
                    stride,
                    count,
                },
            )
            .map_err(|reason| format!("effect {:?}: {reason}", selection.effect.source.effect))?;
        Ok(draw)
    }

    pub fn prepare_pass(
        &mut self,
        arena: &gpu::Arena,
        label: &str,
        template: &gpu::Pass,
    ) -> Result<PassSubmission, String> {
        let result = self
            .prepare_pass_inner(arena, template, None, None)
            .map(|(pass, _)| pass)
            .map_err(|reason| format!("native draw {label:?}: {reason}"));
        if let Err(reason) = &result {
            self.refuse(arena, label, reason);
        }
        result
    }

    pub fn prepare_packed_pass(
        &mut self,
        arena: &gpu::Arena,
        label: &str,
        template: &gpu::Pass,
        bytes: &[u8],
        stride: usize,
        count: usize,
    ) -> Result<NativeSubmission, String> {
        let result = (|| {
            let Some((_, Layout::Packed(declaration))) = &self.program else {
                return Err(match self.program {
                    None => "null technique needs the preceding native program, which has not been supplied",
                    Some(_) => "native vertex buffers require prepare_native_pass",
                }
                .into());
            };
            let declaration = *declaration;
            let (pass, drawn) = self.prepare_pass_inner(arena, template, None, None)?;
            let compiled = drawn.effect.compiled(drawn.index)?;
            let packed = Vertices {
                declaration,
                bytes,
                stride,
                count,
            }
            .pack(&compiled.vertex.inputs)?;
            let vertices = vec![arena.vertices(bytemuck::cast_slice(&packed))?];
            Ok(NativeSubmission { pass, vertices })
        })()
        .map_err(|reason: String| format!("native draw {label:?}: {reason}"));
        if let Err(reason) = &result {
            self.refuse(arena, label, reason);
        }
        result
    }

    pub fn prepare_native_pass(
        &mut self,
        arena: &gpu::Arena,
        label: impl std::fmt::Display,
        template: &gpu::Pass,
        buffers: &BTreeMap<u32, Option<super::vertices::NativeBuffer<'_>>>,
        vertices: u32,
        instances: u32,
    ) -> Result<NativeSubmission, String> {
        self.prepare_native_pass_with(
            arena, label, template, buffers, vertices, instances, None, None,
        )
    }

    pub fn prepare_native_pass_with(
        &mut self,
        arena: &gpu::Arena,
        label: impl std::fmt::Display,
        template: &gpu::Pass,
        buffers: &BTreeMap<u32, Option<super::vertices::NativeBuffer<'_>>>,
        vertices: u32,
        instances: u32,
        prepared: Option<NativePrepared<'_>>,
        previous: Option<&PassSubmission>,
    ) -> Result<NativeSubmission, String> {
        self.prepare_native_pass_with_cache(
            arena, label, template, buffers, vertices, instances, prepared, previous, None,
        )
    }

    pub fn prepare_native_pass_with_cache(
        &mut self,
        arena: &gpu::Arena,
        label: impl std::fmt::Display,
        template: &gpu::Pass,
        buffers: &BTreeMap<u32, Option<super::vertices::NativeBuffer<'_>>>,
        vertices: u32,
        instances: u32,
        prepared: Option<NativePrepared<'_>>,
        previous: Option<&PassSubmission>,
        mut cache: Option<&mut NativePassCache>,
    ) -> Result<NativeSubmission, String> {
        let result: Result<NativeSubmission, String> = (|| {
            let packed = if prepared.is_none() {
                Some(super::vertices::pack_native(
                    &self.vertex_layouts()?,
                    buffers,
                    vertices,
                    instances,
                )?)
            } else {
                None
            };
            let layouts = prepared
                .as_ref()
                .map(|p| p.layouts)
                .or_else(|| packed.as_ref().map(|p| p.layouts.as_slice()));
            let (pass, _) = if let Some(cache) = cache.as_deref_mut() {
                self.prepare_cached_pass_inner(arena, template, layouts, previous, cache)?
            } else {
                self.prepare_pass_inner(arena, template, layouts, previous)?
            };
            let vertices = if let Some(prepared) = prepared {
                prepared.vertices.to_vec()
            } else {
                packed
                    .as_ref()
                    .expect("packed native vertices")
                    .bytes
                    .iter()
                    .map(|bytes| arena.vertices(bytes))
                    .collect::<Result<_, _>>()?
            };
            Ok(NativeSubmission { pass, vertices })
        })();
        if let Some(cache) = cache {
            if let Some(pending) = cache.pending.take()
                && result.is_ok()
            {
                cache.bindings.push(pending);
            }
        }
        match result {
            Ok(submission) => Ok(submission),
            Err(reason) => {
                let label = label.to_string();
                let reason = format!("native draw {label:?}: {reason}");
                self.refuse(arena, &label, &reason);
                Err(reason)
            }
        }
    }

    fn refuse(&mut self, arena: &gpu::Arena, label: &str, reason: &str) {
        *self.refused.entry(reason.to_owned()).or_default() += 1;
        arena.refuse(&match &self.program {
            Some((selection, _)) => format!(
                "native draw {label:?}: effect {:?} technique {:?}",
                selection.effect.source.effect,
                selection.effect.source.techniques[selection.index].name
            ),
            None => format!("native draw {label:?}: no program"),
        });
    }

    fn prepare_pass_inner(
        &mut self,
        arena: &gpu::Arena,
        template: &gpu::Pass,
        vertices: Option<&[gpu::VertexLayout]>,
        previous: Option<&PassSubmission>,
    ) -> Result<(PassSubmission, Selection), String> {
        let resolved = self.resolve_pass(arena, template, vertices)?;
        self.bind_resolved_pass(arena, resolved, previous, None)
    }

    fn prepare_cached_pass_inner(
        &mut self,
        arena: &gpu::Arena,
        template: &gpu::Pass,
        vertices: Option<&[gpu::VertexLayout]>,
        previous: Option<&PassSubmission>,
        cache: &mut NativePassCache,
    ) -> Result<(PassSubmission, Selection), String> {
        let resolved = if let Some(cached) = &cache.resolved
            && cached.inputs.matches(self, template, vertices)
        {
            cached.diagnostics.credit();
            (
                cached.pipeline.clone(),
                cached.selection.clone(),
                cached.stencil_reference,
                cached.scissor_enabled,
            )
        } else {
            cache.resolved = None;
            cache.bindings.clear();
            let (resolved, diagnostics) =
                diagnostics::capture(|| self.resolve_pass(arena, template, vertices));
            diagnostics.credit();
            let resolved = resolved?;
            let (pipeline, selection, stencil_reference, scissor_enabled) = &resolved;
            if self.program.as_ref().is_some_and(|(requested, _)| {
                requested.effect.id == selection.effect.id && requested.index == selection.index
            }) {
                cache.resolved = Some(ResolvedPass {
                    inputs: PassInputs::new(self, template, vertices),
                    pipeline: pipeline.clone(),
                    selection: selection.clone(),
                    stencil_reference: *stencil_reference,
                    scissor_enabled: *scissor_enabled,
                    diagnostics,
                });
            }
            resolved
        };
        let successful = cache.resolved.is_some();
        self.bind_resolved_pass(arena, resolved, previous, successful.then_some(cache))
    }

    fn bind_resolved_pass(
        &mut self,
        arena: &gpu::Arena,
        resolved: PipelineResolution,
        previous: Option<&PassSubmission>,
        cache: Option<&mut NativePassCache>,
    ) -> Result<(PassSubmission, Selection), String> {
        let (pipeline, selection, stencil_reference, scissor_enabled) = resolved;
        if let Some(previous) =
            previous.filter(|previous| Arc::ptr_eq(&previous.pipeline, &pipeline))
        {
            return Ok((
                PassSubmission {
                    pipeline,
                    bindings: previous.bindings.clone(),
                    stencil_reference,
                    scissor_enabled,
                },
                selection,
            ));
        }
        let compiled = selection.effect.compiled(selection.index)?;
        let kinds = || {
            compiled
                .vertex
                .textures
                .iter()
                .chain(&compiled.pixel.textures)
        };
        self.null_textures(arena.device(), &selection, kinds())?;
        self.check_constants(&pipeline)?;
        let constants = |binding| self.constants.get(&binding).map(Vec::as_slice);
        let textures = |binding| match self.textures.get(&binding)? {
            Some(view) => Some(pipeline.sampled_texture(binding, view)),
            None => {
                let (_, kind) = kinds().find(|(key, _)| *key == binding)?;
                self.null_textures.get(kind).map(|bound| &bound.view)
            }
        };
        let bindings = if let Some(cache) = cache {
            let frame = arena.frame();
            if cache.frame != frame {
                cache.frame = frame;
                cache.bindings.retain(|entry| entry.used + 1 >= frame);
            }
            if let Some(entry) = cache
                .bindings
                .iter_mut()
                .rev()
                .find(|entry| entry.matches(self))
            {
                entry.used = frame;
                self.texture_snapshot = Some(entry.textures.clone());
                entry.program.bind_with(arena, constants)
            } else {
                pipeline
                    .bind_program_with(arena, constants, textures)
                    .map(|(bindings, program)| {
                        let snapshot = self
                            .texture_snapshot
                            .get_or_insert_with(|| Arc::new(self.textures.clone()))
                            .clone();
                        cache.pending = Some(NativeBindings {
                            textures: snapshot,
                            program,
                            used: frame,
                        });
                        bindings
                    })
            }
        } else {
            pipeline.bind_with(arena, constants, textures)
        }
        .map_err(|reason| format!("effect {:?}: {reason}", selection.effect.source.effect))?;
        Ok((
            PassSubmission {
                pipeline,
                bindings,
                stencil_reference,
                scissor_enabled,
            },
            selection,
        ))
    }

    fn resolve_pass(
        &mut self,
        arena: &gpu::Arena,
        template: &gpu::Pass,
        vertices: Option<&[gpu::VertexLayout]>,
    ) -> Result<PipelineResolution, String> {
        let (result, diagnostics) =
            diagnostics::capture(|| self.resolve_pass_uncached(arena, template, vertices));
        diagnostics.credit();
        let same = self
            .last_pass
            .as_ref()
            .is_some_and(|cached| cached.inputs.matches(self, template, vertices));
        if same {
            self.last_pass.as_mut().expect("matched above").diagnostics = diagnostics;
        }
        result
    }

    fn resolve_pass_uncached(
        &mut self,
        arena: &gpu::Arena,
        template: &gpu::Pass,
        vertices: Option<&[gpu::VertexLayout]>,
    ) -> Result<PipelineResolution, String> {
        if let Some(cached) = &self.last_pass
            && cached.inputs.matches(self, template, vertices)
        {
            cached.diagnostics.credit();
            return Ok((
                cached.pipeline.clone(),
                cached.selection.clone(),
                cached.stencil_reference,
                cached.scissor_enabled,
            ));
        }
        let (selection, layout) = self.program.as_ref().ok_or(
            "null technique needs the preceding native program, which has not been supplied",
        )?;
        let packed = matches!(layout, Layout::Packed(_));
        let mut selection = selection.clone();
        let (mut pass, stencil_reference, scissor_enabled) = self.pass_state(template);
        let layouts = |stream: &Self, selection: &Selection| match &vertices {
            Some(vertices) => Ok(vertices.to_vec()),
            None if packed => {
                let compiled = selection.effect.compiled(selection.index)?;
                let format = template
                    .targets
                    .iter()
                    .flatten()
                    .next()
                    .ok_or("packed native pass has no colour attachment")?
                    .format;
                Ok(
                    gpu::Pass::packed(&compiled, &stream.state, format, template.multisample.count)
                        .vertices,
                )
            }
            None => stream.vertex_layouts(),
        };
        pass.vertices = layouts(self, &selection)?;
        let pipeline = match self
            .cache
            .get_pass(arena.device(), &selection, &self.state, &pass)
        {
            Ok(pipeline) => pipeline,
            Err(error) => {
                let recorded = selection.fall_back(&error).ok_or(error)?;
                pass.vertices = layouts(self, &recorded)?;
                let pipeline =
                    self.cache
                        .get_pass(arena.device(), &recorded, &self.state, &pass)?;
                selection = recorded;
                pipeline
            }
        };
        if self.program.as_ref().is_some_and(|(requested, _)| {
            requested.effect.id == selection.effect.id && requested.index == selection.index
        }) {
            self.last_pass = Some(ResolvedPass {
                inputs: PassInputs::new(self, template, vertices),
                pipeline: pipeline.clone(),
                selection: selection.clone(),
                stencil_reference,
                scissor_enabled,
                diagnostics: Diagnostics::default(),
            });
        }
        Ok((pipeline, selection, stencil_reference, scissor_enabled))
    }

    fn pass_state(&self, template: &gpu::Pass) -> (gpu::Pass, Option<u32>, Option<bool>) {
        let mut pass = template.clone();
        for target in pass.targets.iter_mut().flatten() {
            target.blend = self.state.blend;
            target.write_mask = self.state.write_mask;
        }
        let mut scissor = None;
        if let Some(raster) = &self.rasterizer {
            let (mut primitive, enabled) = gpu::primitive(raster, pass.primitive.topology);
            primitive.strip_index_format = pass.primitive.strip_index_format;
            pass.primitive = primitive;
            scissor = Some(enabled);
        }
        let mut reference = None;
        if let Some(depth) = &mut pass.depth_stencil {
            if let Some(raster) = &self.rasterizer {
                depth.bias =
                    gpu::depth_stencil(&DepthStencilState::default(), raster, depth.format)
                        .0
                        .bias;
            }
            if let Some(state) = &self.depth_stencil {
                let bias = depth.bias;
                let (mut lowered, value) =
                    gpu::depth_stencil(state, &RasterizerState::default(), depth.format);
                lowered.bias = bias;
                *depth = lowered;
                reference = Some(value);
            }
        }
        (pass, reference, scissor)
    }

    fn null_textures<'a>(
        &mut self,
        device: &wgpu::Device,
        selection: &Selection,
        kinds: impl Iterator<Item = &'a (u32, super::TextureKind)>,
    ) -> Result<(), String> {
        for &(key, cube) in kinds {
            match self.textures.get(&key) {
                Some(Some(_)) => {}
                Some(None) => {
                    self.null_textures
                        .entry(cube)
                        .or_insert_with(|| gpu::null_texture(device, cube).into());
                }
                None => {
                    return Err(format!(
                        "effect {:?}: native texture binding {key} has not been supplied",
                        selection.effect.source.effect
                    ));
                }
            }
        }
        Ok(())
    }
}

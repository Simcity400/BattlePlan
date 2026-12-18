use viewer_gpu::gpu_contract::Targets;
use std::{collections::{BTreeMap, BTreeSet}, io, sync::Arc};

use wgpu;
use content_reader_map::map::{MapData, ProvinceKind};
use replay_data::rows::tables;

use super::{
    border_pass::{BorderAssets, BorderVertices, HIDDEN_SOURCE, draw_indices, joined, land_class},
    borders::{BorderClass, BorderMeshes},
};
use map_display_data::landscape::Regions;
use viewer_gpu::{gpu_contract::{DEPTH_FORMAT, buffer, invalid}, textures::ColorSpace};
use viewer_foundation::tables::rows;

pub const TRANSPARENCY: f32 = 1.0;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Zone {
    states: BTreeSet<u32>,
    flag: Vec<bool>,
    land: Vec<bool>,
}

impl Zone {
    pub fn new(map: &MapData, regions: &Regions, states: &BTreeSet<u32>) -> Self {
        let mut flag = vec![false; regions.state_of.len()];
        let mut land = vec![false; regions.state_of.len()];
        if !states.is_empty() {
            for (province, state) in regions.state_of.iter().enumerate() {
                flag[province] = states.contains(state);
            }
            for (&id, definition) in &map.definitions {
                if let Some(slot) = land.get_mut(id as usize) {
                    *slot = !matches!(definition.kind, ProvinceKind::Sea | ProvinceKind::Lake);
                }
            }
        }
        Self {
            states: states.clone(),
            flag,
            land,
        }
    }

    pub fn splits(&self, a: u32, b: u32) -> bool {
        self.land(a) && self.land(b) && self.demilitarized(a) != self.demilitarized(b)
    }

    fn demilitarized(&self, province: u32) -> bool {
        self.flag.get(province as usize).copied().unwrap_or(false)
    }

    fn land(&self, province: u32) -> bool {
        self.land.get(province as usize).copied().unwrap_or(false)
    }

    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }

    pub fn states(&self) -> &BTreeSet<u32> {
        &self.states
    }
}

pub fn recorded_states(frame: &replay_frame::frame::DecodedFrame) -> io::Result<BTreeSet<u32>> {
    let flags = rows::<tables::StateFlags>(frame)?;
    let states = rows::<tables::States>(frame)?;
    if !flags.is_complete() || !states.is_complete() {
        return Ok(BTreeSet::new());
    }
    let existing: BTreeSet<u32> = states.rows().iter().map(|state| state.id).collect();
    Ok(flags
        .rows()
        .iter()
        .filter(|flag| flag.demilitarized != 0)
        .map(|flag| flag.state)
        .filter(|state| existing.contains(state))
        .collect())
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ZonePlan {
    runs: Vec<PlannedRun>,
    edges: usize,
}

#[derive(Clone, Debug, PartialEq)]
struct PlannedRun {
    class: BorderClass,
    source: usize,
    chunk: usize,
    indices: Arc<[u16]>,
    fine: u32,
}

impl ZonePlan {
    pub fn new(meshes: &BorderMeshes, regions: &Regions, zone: &Zone) -> Self {
        if zone.is_empty() {
            return Self::default();
        }
        Self::matching(meshes, regions, |a, b| zone.splits(a, b))
    }

    pub fn matching(
        meshes: &BorderMeshes,
        regions: &Regions,
        highlight: impl Fn(u32, u32) -> bool,
    ) -> Self {
        Self::select(meshes, regions, highlight, false)
    }

    pub fn custom_highlight(
        meshes: &BorderMeshes,
        regions: &Regions,
        highlight: impl Fn(u32, u32) -> bool,
    ) -> Self {
        Self::select(meshes, regions, highlight, true)
    }

    fn select(
        meshes: &BorderMeshes,
        regions: &Regions,
        highlight: impl Fn(u32, u32) -> bool,
        include_hidden: bool,
    ) -> Self {
        let draws = BorderClass::ALL
            .iter()
            .map(|&class| (class.bucket(), meshes.mesh(class), false))
            .chain(include_hidden.then_some((HIDDEN_SOURCE, &meshes.hidden, true)))
            .flat_map(|(source, mesh, hidden)| {
                mesh.draws.iter().map(move |draw| (source, mesh, hidden, draw))
            });
        Self::gather(draws, highlight, |a, b| land_class(regions, a, b))
    }

    pub fn of_draws(
        meshes: &BorderMeshes,
        mut draws: Vec<(BorderClass, u32)>,
        splits: impl Fn(u32, u32) -> bool,
        land: impl Fn(u32, u32) -> BorderClass,
    ) -> Self {
        draws.sort_unstable_by_key(|&(class, at)| (class.bucket(), at));
        draws.dedup();
        let draws = draws.into_iter().filter_map(|(class, at)| {
            let mesh = meshes.mesh(class);
            mesh.draws
                .get(at as usize)
                .map(|draw| (class.bucket(), mesh, false, draw))
        });
        Self::gather(draws, splits, land)
    }

    fn gather<'a>(
        draws: impl Iterator<Item = (usize, &'a super::borders::BorderMesh, bool, &'a super::borders::BorderDraw)>,
        highlight: impl Fn(u32, u32) -> bool,
        land: impl Fn(u32, u32) -> BorderClass,
    ) -> Self {
        let mut plan = Self::default();
        let mut per_key: BTreeMap<(usize, usize, usize), (Vec<u16>, Vec<u16>)> = BTreeMap::new();
        for (source, mesh, hidden, draw) in draws {
            if !highlight(draw.province_a, draw.province_b) {
                continue;
            }
            let chunk = draw.chunk as usize;
            if chunk >= mesh.chunk_count() {
                continue;
            }
            let class = match (mesh.class, hidden) {
                (_, true) => BorderClass::Province,
                (BorderClass::Province, false) => land(draw.province_a, draw.province_b),
                (other, false) => other,
            };
            let (fine, coarse) = per_key.entry((class.bucket(), source, chunk)).or_default();
            draw_indices(draw, fine, coarse);
            plan.edges += 1;
        }
        for ((bucket, source, chunk), (fine, coarse)) in per_key {
            if fine.is_empty() {
                continue;
            }
            let (fine, indices) = joined(fine, coarse);
            let indices: Arc<[u16]> = Arc::from(indices);
            plan.runs.push(PlannedRun {
                class: BorderClass::ALL[bucket],
                source,
                chunk,
                indices,
                fine,
            });
        }
        plan
    }
}

struct Run {
    class: BorderClass,
    source: usize,
    chunk: usize,
    indices: wgpu::Buffer,
    fine: u32,
    coarse: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ZoneEdges {
    Highlighted,
    Ordinary {
        camera_height: f32,
        fades: [[f32; 2]; 2],
        province_borders: bool,
    },
    Hidden,
}

impl ZoneEdges {
    fn apply<T>(
        self,
        class: BorderClass,
        alpha: &mut f32,
        selection: &mut [f32; 4],
        runs: &mut Vec<T>,
    ) {
        match self {
            Self::Highlighted => {}
            Self::Ordinary {
                camera_height,
                fades,
                province_borders,
            } => {
                *selection = [0.0; 4];
                *alpha = super::borders::class_alpha(class, camera_height, fades, province_borders);
                if *alpha <= 0.0 {
                    runs.clear();
                }
            }
            Self::Hidden => runs.clear(),
        }
    }
}

pub struct DemilitarizedPass {
    compiled: Result<super::border_shader::Border, String>,
    textures: Vec<wgpu::TextureView>,
    vertices: Arc<BorderVertices>,
    runs: Vec<Run>,
    edges: usize,
    color: [f32; 4],
    hover: Vec<Run>,
    hover_color: Option<[f32; 4]>,
    selection: Vec<Run>,
    selection_color: Option<[f32; 4]>,
}

impl DemilitarizedPass {
    pub fn texel_reads(&self) -> Option<&str> {
        self.compiled.as_ref().ok()?.texel_reads.as_deref()
    }

    pub fn new(
        device: &wgpu::Device,
        samples: u32,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        assets: &BorderAssets,
    ) -> io::Result<Self> {
        let textures = BorderClass::ALL
            .iter()
            .zip(&assets.classes)
            .map(|(class, texture)| {
                let label = format!("demilitarized border_{}", class.texture_name());
                Ok(texture.upload(device, queue, &label, ColorSpace::Srgb)?.view)
            })
            .collect::<io::Result<Vec<_>>>()?;
        Ok(Self {
            compiled: super::border_shader::Border::new(
                device,
                &assets.border_shader,
                samples,
                format,
                DEPTH_FORMAT,
            )
            .map_err(|error| error.to_string()),
            textures,
            vertices: Arc::default(),
            runs: Vec::new(),
            edges: 0,
            color: assets.demilitarized_color,
            hover: Vec::new(),
            hover_color: None,
            selection: Vec::new(),
            selection_color: None,
        })
    }

    pub fn set_vertices(&mut self, vertices: Arc<BorderVertices>) {
        self.vertices = vertices;
    }

    pub fn set_zone(
        &mut self,
        device: &wgpu::Device,
        meshes: &BorderMeshes,
        regions: &Regions,
        zone: &Zone,
    ) -> io::Result<()> {
        self.set_plan(device, &ZonePlan::new(meshes, regions, zone))
    }

    pub fn set_plan(&mut self, device: &wgpu::Device, plan: &ZonePlan) -> io::Result<()> {
        self.edges = plan.edges;
        Self::upload_plan(device, plan, &mut self.runs)
    }

    pub fn set_hover(
        &mut self,
        device: &wgpu::Device,
        plan: &ZonePlan,
        color: [f32; 4],
    ) -> io::Result<()> {
        Self::upload_plan(device, plan, &mut self.hover)?;
        self.hover_color = Some(color);
        Ok(())
    }

    pub fn clear_hover(&mut self) {
        self.hover.clear();
        self.hover_color = None;
    }

    pub fn set_selection(&mut self, device: &wgpu::Device, plan: Option<(&ZonePlan, [f32; 4])>) -> io::Result<()> {
        match plan {
            Some((plan, color)) => {
                Self::upload_plan(device, plan, &mut self.selection)?;
                self.selection_color = Some(color);
            }
            None => {
                self.selection.clear();
                self.selection_color = None;
            }
        }
        Ok(())
    }

    fn upload_plan(device: &wgpu::Device, plan: &ZonePlan, runs: &mut Vec<Run>) -> io::Result<()> {
        runs.clear();
        for run in &plan.runs {
            runs.push(Run {
                class: run.class,
                source: run.source,
                chunk: run.chunk,
                fine: run.fine,
                coarse: run.indices.len() as u32 - run.fine,
                indices: buffer(
                    device,
                    "highlighted indices",
                    wgpu::BufferUsages::INDEX,
                    bytemuck::cast_slice(&run.indices),
                )?,
            });
        }
        Ok(())
    }

    pub fn edge_count(&self) -> usize {
        self.edges
    }

    pub fn draw(
        &self,
        arena: &shader_pipeline::gpu::Arena,
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        inputs: super::border_shader::Inputs<'_>,
        edges: ZoneEdges,
        coarse: bool,
    ) -> io::Result<()> {
        let mut batches = Vec::new();
        for class in BorderClass::ALL {
            if let Some(color) = self.selection_color {
                batches.push(self.batch(class, &self.selection, color, coarse));
            }
            let mut zone = self.batch(class, &self.runs, self.color, coarse);
            edges.apply(class, &mut zone.alpha, &mut zone.selection, &mut zone.runs);
            batches.push(zone);
            if let Some(color) = self.hover_color {
                batches.push(self.batch(class, &self.hover, color, coarse));
            }
        }
        viewer_gpu::gpu_contract::compiled(&self.compiled)?
            .draw(arena, encoder, targets, inputs, &batches, true)
            .map(|_| ())
    }

    fn batch<'a>(
        &'a self,
        class: BorderClass,
        runs: &'a [Run],
        color: [f32; 4],
        coarse: bool,
    ) -> super::border_shader::Batch<'a> {
        let level = if coarse { &self.vertices.coarse } else { &self.vertices.fine };
        let runs = runs
            .iter()
            .filter(|run| run.class == class)
            .filter_map(|run| {
                let vertices = level.get(run.source)?.get(run.chunk)?;
                Some(super::border_shader::Run {
                    vertices,
                    indices: &run.indices,
                    index_format: wgpu::IndexFormat::Uint16,
                    range: viewer_scene_base::line_lod::drawn(run.fine, run.coarse, coarse),
                })
            })
            .collect::<Vec<_>>();
        super::border_shader::Batch {
            texture: &self.textures[class.bucket()],
            alpha: TRANSPARENCY,
            selection: color,
            runs,
        }
    }
}

pub fn parse_states(value: &str) -> io::Result<BTreeSet<u32>> {
    let mut states = BTreeSet::new();
    for field in value.split(',') {
        let field = field.trim();
        if field.is_empty() {
            continue;
        }
        let id = field.parse::<u32>().map_err(|_| {
            invalid(format!(
                "`{field}` is not a state id; --demilitarized takes a comma-separated list"
            ))
        })?;
        states.insert(id);
    }
    if states.is_empty() {
        return Err(invalid("--demilitarized needs at least one state id"));
    }
    Ok(states)
}

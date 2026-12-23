use std::cell::RefCell;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    io,
};
use viewer_gpu::gpu_contract::DEPTH_FORMAT;
use map_display_data::landscape::{Placements, WorldName};
use viewer_runtime::name_draw::next_generation;

use map_display_data::landscape::GroupLabels;
use wgpu;
use content_reader_layers::ResolvedLayers;
use content_reader_map::{adjacencies, map::{MapData, ProvinceKind}};
use content_reader_image::IndexedImage;
use content_reader_localisation::{localisation, localisation::Localisation};
use replay_data::rows::tables;
use replay_frame::frame::DecodedFrame;

use super::{
    name_shader::Vertex as NameVertex,
    names::{self, NameInput, PlacedName, ProvinceBounds, ProvinceMoments},
};
use viewer_gpu::{
    camera::{Camera, MapSize},
    gpu_contract::Targets,
    province_admission::{admits_box, side_planes},
    province_map::{ProvinceMap, WATER_HEIGHT, world_from_pixel},
};
use viewer_native_gui::{sprites::IconTextures, text};
use viewer_foundation::tables::core;

const HEIGHT_SCALE: f32 = 0.1;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct ProvinceGraph {
    ids: Vec<u32>,
    rows: Vec<usize>,
    flat: Vec<usize>,
    edges: usize,
    #[serde(skip)]
    ordinal_lut: std::sync::OnceLock<Vec<u32>>,
}

thread_local! {
    static COMP_SCRATCH: RefCell<(Vec<u64>, Vec<u64>, Vec<usize>, Vec<u32>)> = const { RefCell::new((Vec::new(), Vec::new(), Vec::new(), Vec::new())) };
}

fn mark(bits: &mut [u64], id: usize) {
    bits[id / 64] |= 1u64 << (id % 64);
}

fn marked(bits: &[u64], id: usize) -> bool {
    bits.get(id / 64)
        .is_some_and(|word| *word & (1u64 << (id % 64)) != 0)
}

impl ProvinceGraph {
    pub fn build(
        width: u32,
        height: u32,
        ids: &[u32],
        rows: &[adjacencies::Adjacency],
    ) -> io::Result<Self> {
        let (w, h) = (width as usize, height as usize);
        if w == 0 || h == 0 || ids.len() != w * h {
            return Err(invalid(format!(
                "province image is {width}x{height} but carries {} ids",
                ids.len()
            )));
        }
        let map = ProvinceMap { width, height, ids };
        let mut pairs: Vec<(u32, u32)> = Vec::new();
        let mut add = |a: u32, b: u32| {
            if a != b && a != 0 && b != 0 {
                let pair = (a.min(b), a.max(b));
                if pairs.last() != Some(&pair) {
                    pairs.push(pair);
                }
            }
        };
        let mut above: Vec<(usize, u32)> = Vec::new();
        let mut row: Vec<(usize, u32)> = Vec::new();
        for y in 0..h {
            std::mem::swap(&mut above, &mut row);
            row.clear();
            row.extend(map.row_runs(y).map(|(span, id)| (span.end, id)));
            let after = |runs: &[(usize, u32)], at: usize| runs.get(at + 1).unwrap_or(&runs[0]).1;
            for (at, &(_, id)) in row.iter().enumerate() {
                add(id, after(&row, at));
            }
            let (mut over, mut under) = (0, 0);
            while over < above.len() && under < row.len() {
                let ((over_end, over_id), (under_end, under_id)) = (above[over], row[under]);
                add(over_id, under_id);
                if over_end == under_end {
                    let four = [under_id, after(&row, under), over_id, after(&above, over)];
                    if !four.contains(&0) && (0..4).all(|a| (a + 1..4).all(|b| four[a] != four[b])) {
                        add(four[0], four[3]);
                    }
                }
                over += usize::from(over_end <= under_end);
                under += usize::from(under_end <= over_end);
            }
        }
        for row in rows.iter().filter(|row| row.from != row.to) {
            pairs.push((row.from.min(row.to), row.from.max(row.to)));
        }
        pairs.sort_unstable();
        pairs.dedup();
        let edges = pairs.len();
        let mut neighbours: HashMap<u32, Vec<u32>> = HashMap::new();
        for (a, b) in pairs {
            neighbours.entry(a).or_default().push(b);
            neighbours.entry(b).or_default().push(a);
        }
        for list in neighbours.values_mut() {
            list.sort_unstable();
        }
        let mut ids = engine_allocation::collect_vec(neighbours.keys().copied())?;
        ids.sort_unstable();
        let mut rows = engine_allocation::vec(ids.len() + 1)?;
        let mut flat = engine_allocation::vec(neighbours.values().map(Vec::len).sum())?;
        rows.push(0);
        for id in &ids {
            flat.extend(neighbours[id].iter().map(|next| {
                ids.binary_search(next)
                    .expect("every endpoint has an ordinal")
            }));
            rows.push(flat.len());
        }
        Ok(Self {
            ids,
            rows,
            flat,
            edges,
            ordinal_lut: std::sync::OnceLock::new(),
        })
    }

    fn ordinal_lut(&self) -> &[u32] {
        self.ordinal_lut.get_or_init(|| {
            let max_id = self.ids.last().copied().unwrap_or(0) as usize;
            if max_id > 1_000_000 {
                return Vec::new();
            }
            let mut lut = vec![u32::MAX; max_id + 1];
            for (ord, &id) in self.ids.iter().enumerate() {
                lut[id as usize] = ord as u32;
            }
            lut
        })
    }

    #[inline]
    fn ordinal_of(&self, lut: &[u32], id: u32) -> Option<usize> {
        let idx = id as usize;
        if idx < lut.len() {
            let ord = lut[idx];
            (ord != u32::MAX).then_some(ord as usize)
        } else {
            self.ids.binary_search(&id).ok()
        }
    }

    pub fn components(&self, members: &BTreeSet<u32>) -> Vec<Vec<u32>> {
        if members.is_empty() {
            return Vec::new();
        }
        let lut = self.ordinal_lut();
        let words = self.ids.len().div_ceil(64);
        COMP_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let (member, seen, stack, member_ords) = &mut *scratch;
            if member.len() < words {
                member.resize(words, 0);
            }
            if seen.len() < words {
                seen.resize(words, 0);
            }
            member_ords.clear();
            let mut out = Vec::new();
            for &id in members {
                if let Some(ordinal) = self.ordinal_of(lut, id) {
                    mark(member, ordinal);
                    member_ords.push(ordinal as u32);
                } else {
                    out.push(vec![id]);
                }
            }
            for &ord_u32 in member_ords.iter() {
                let ordinal = ord_u32 as usize;
                if marked(seen, ordinal) {
                    continue;
                }
                mark(seen, ordinal);
                let mut component = vec![self.ids[ordinal]];
                stack.clear();
                stack.push(ordinal);
                while let Some(province) = stack.pop() {
                    for &next in self.row(province) {
                        if marked(member, next) && !marked(seen, next) {
                            mark(seen, next);
                            component.push(self.ids[next]);
                            stack.push(next);
                        }
                    }
                }
                component.sort_unstable();
                out.push(component);
            }
            for &ord_u32 in member_ords.iter() {
                let w = (ord_u32 as usize) >> 6;
                member[w] = 0;
                seen[w] = 0;
            }
            out
        })
    }

    fn row(&self, ordinal: usize) -> &[usize] {
        &self.flat[self.rows[ordinal]..self.rows[ordinal + 1]]
    }

    pub fn edge_count(&self) -> usize {
        self.edges
    }
}

pub struct NameContent {
    id: u64,
    pub graph: ProvinceGraph,
    pub bounds: HashMap<u32, ProvinceBounds>,
    pub moments: Vec<ProvinceMoments>,
    pub bridged: HashSet<u32>,
    pub bridged_bits: Vec<u64>,
    pub localisation: Arc<Localisation>,
}

impl NameContent {
    pub fn projection_id(&self) -> u64 {
        self.id
    }
    pub fn load(layers: &ResolvedLayers, map: &MapData, language: &str) -> io::Result<Self> {
        Self::load_with_localisation(layers, map, || {
            localisation::read(layers, language).map(Arc::new)
        })
    }

    pub(crate) fn load_with_localisation(
        layers: &ResolvedLayers,
        map: &MapData,
        localisation: impl FnOnce() -> io::Result<Arc<Localisation>>,
    ) -> io::Result<Self> {
        let rows = adjacencies::read(layers)?;
        let graph = ProvinceGraph::build(map.width, map.height, &map.province_ids, &rows)?;
        let bounds = names::scan_province_bounds(&ProvinceMap {
            width: map.width,
            height: map.height,
            ids: &map.province_ids,
        });
        Ok(Self::from_parts(graph, bounds, map, localisation()?))
    }

    pub fn from_parts(
        graph: ProvinceGraph,
        bounds: HashMap<u32, ProvinceBounds>,
        map: &MapData,
        localisation: Arc<Localisation>,
    ) -> Self {
        let bridged: HashSet<u32> = map
            .definitions
            .values()
            .filter(|definition| definition.kind != ProvinceKind::Land)
            .map(|definition| definition.id)
            .collect();
        let bridged_bits = names::id_bitset(bridged.iter().copied()).unwrap_or_default();
        let moments = names::scan_province_moments(&ProvinceMap {
            width: map.width,
            height: map.height,
            ids: &map.province_ids,
        });
        Self {
            id: viewer_scene_base::next_projection_id(),
            graph,
            bounds,
            moments,
            bridged,
            bridged_bits,
            localisation,
        }
    }
}

pub struct PlacementInputs<'a> {
    pub map: &'a MapData,
    pub heightmap: &'a IndexedImage,
    pub content: &'a NameContent,
    pub font: &'a text::Font,
}

pub fn place(
    inputs: &PlacementInputs<'_>,
    frame: &DecodedFrame,
    groups: Option<&Result<GroupLabels, String>>,
) -> io::Result<Placements> {
    let areas = NameAreas::read(inputs.map, &inputs.content.localisation, frame, groups)?;
    Ok(place_areas(inputs, &areas, None))
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct NameAreas {
    countries: Vec<CountryArea>,
    warnings: Vec<String>,
    near: Option<Box<NameAreas>>,
}

#[derive(Clone, Debug, PartialEq)]
struct CountryArea {
    tag: String,
    text: Result<String, String>,
    members: BTreeSet<u32>,
    faction: bool,
    strategic: bool,
}

impl NameAreas {
    pub fn strategic(
        map: &MapData,
        regions: &BTreeMap<u32, content_reader_regions::regions::StrategicRegion>,
        name: impl Fn(&content_reader_regions::regions::StrategicRegion) -> Result<String, String>,
    ) -> Self {
        Self {
            countries: regions
                .values()
                .map(|region| CountryArea {
                    tag: format!("strategic region {}", region.id),
                    text: name(region),
                    members: region
                        .provinces
                        .iter()
                        .copied()
                        .filter(|id| map.definitions.contains_key(id))
                        .collect(),
                    faction: true,
                    strategic: true,
                })
                .collect(),
            ..Default::default()
        }
    }

    pub fn read(
        map: &MapData,
        localisation: &Localisation,
        frame: &DecodedFrame,
        groups: Option<&Result<GroupLabels, String>>,
    ) -> io::Result<Self> {
        let provinces = core::<tables::Provinces>(frame)?;
        let links = core::<tables::CountryLinks>(frame)?
            .iter()
            .map(|link| (link.id, link.canonical_slot))
            .collect::<BTreeMap<_, _>>();
        let countries = core::<tables::Countries>(frame)?
            .iter()
            .map(|country| (country.canonical_slot, country))
            .collect::<BTreeMap<_, _>>();
        let mut by_country: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for province in provinces {
            if !map.definitions.contains_key(&province.id) {
                continue;
            }
            if let Some(slot) = links
                .get(&province.controller)
                .filter(|_| province.controller > 0)
            {
                by_country.entry(*slot).or_default().insert(province.id);
            }
        }
        let names = replay_country_names::read(frame, localisation);
        let warnings = Vec::new();
        let groups = match groups {
            Some(Ok(labels)) => Some(labels),
            Some(Err(why)) => {
                return Ok(Self {
                    countries: Vec::new(),
                    warnings: vec![format!("The map mode's group names are refused: {why}")],
                    near: None,
                });
            }
            None => None,
        };
        let mut faction_areas: BTreeMap<u64, CountryArea> = BTreeMap::new();
        let mut areas = Vec::new();
        for (slot, members) in by_country {
            if let Some((faction, text)) = groups.and_then(|labels| labels.groups.get(&slot)) {
                faction_areas
                    .entry(*faction)
                    .or_insert_with(|| CountryArea {
                        tag: format!("group {faction}"),
                        text: text.clone(),
                        members: BTreeSet::new(),
                        faction: true,
                        strategic: false,
                    })
                    .members
                    .extend(members);
                continue;
            }
            if groups.is_some_and(|labels| !labels.others_named) {
                continue;
            }
            let Some(country) = countries.get(&slot) else {
                continue;
            };
            areas.push(CountryArea {
                tag: String::from_utf8_lossy(&country.tag).into_owned(),
                text: names.name(slot),
                members,
                faction: false,
                strategic: false,
            });
        }
        areas.extend(faction_areas.into_values());
        Ok(Self {
            countries: areas,
            warnings,
            near: None,
        })
    }

    pub fn states(
        map: &MapData,
        frame: &DecodedFrame,
        name: impl Fn(&replay_data::rows::StateRow) -> Result<String, String>,
    ) -> io::Result<Self> {
        let mut members: BTreeMap<u32, BTreeSet<u32>> = BTreeMap::new();
        for province in core::<tables::Provinces>(frame)? {
            if province.state != 0 && map.definitions.contains_key(&province.id) {
                members
                    .entry(province.state)
                    .or_default()
                    .insert(province.id);
            }
        }
        let countries = core::<tables::States>(frame)?
            .iter()
            .filter_map(|state| {
                Some(CountryArea {
                    tag: format!("state {}", state.id),
                    text: name(state),
                    members: members.remove(&state.id)?,
                    faction: true,
                    strategic: false,
                })
            })
            .collect();
        Ok(Self {
            countries,
            warnings: Vec::new(),
            near: None,
        })
    }

    pub fn with_near(self, near: NameAreas) -> Self {
        Self {
            near: Some(Box::new(near)),
            ..self
        }
    }
}

#[derive(Default)]
pub struct PlacedAreas {
    areas: Mutex<Areas>,
}

type AreaKey = (String, String, Vec<u32>, bool);

#[derive(Default)]
struct Areas {
    placed: HashMap<AreaKey, PlacedArea>,
    generation: u64,
}

struct PlacedArea {
    name: Option<WorldName>,
    used: u64,
}

impl PlacedAreas {
    fn lock(&self) -> MutexGuard<'_, Areas> {
        self.areas
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn begin(&self) -> u64 {
        let mut areas = self.lock();
        areas.generation += 1;
        areas.generation
    }

    fn end(&self, generation: u64) {
        self.lock().placed.retain(|_, area| area.used >= generation);
    }

    fn place(
        &self,
        generation: u64,
        key: AreaKey,
        build: impl FnOnce() -> Option<WorldName>,
    ) -> Option<WorldName> {
        if let Some(area) = self.lock().placed.get_mut(&key) {
            area.used = area.used.max(generation);
            return area.name.clone();
        }
        let name = build();
        self.lock().placed.insert(
            key,
            PlacedArea {
                name: name.clone(),
                used: generation,
            },
        );
        name
    }
}

pub fn place_areas(
    inputs: &PlacementInputs<'_>,
    areas: &NameAreas,
    placed: Option<&PlacedAreas>,
) -> Placements {
    let generation = placed.map(PlacedAreas::begin);
    let result = place_in(inputs, areas, placed, generation);
    if let (Some(placed), Some(generation)) = (placed, generation) {
        placed.end(generation);
    }
    result
}

fn place_in(
    inputs: &PlacementInputs<'_>,
    areas: &NameAreas,
    placed: Option<&PlacedAreas>,
    generation: Option<u64>,
) -> Placements {
    let mut result = Placements {
        generation: next_generation(),
        ..Placements::default()
    };
    let mut unplaced: Vec<String> = Vec::new();
    let mut unnamed: Vec<String> = Vec::new();
    result.warnings.extend(areas.warnings.iter().cloned());
    let mut unnamed_factions: Vec<String> = Vec::new();
    for CountryArea {
        tag,
        text,
        members,
        faction,
        strategic,
    } in &areas.countries
    {
        let text = match area_text(tag, text, *faction) {
            AreaText::Shown(text) => text,
            AreaText::Tag(tag, why) => {
                unnamed.push(why);
                tag
            }
            AreaText::Withheld(why) => {
                unnamed_factions.push(why);
                continue;
            }
        };
        for component in inputs.content.graph.components(members) {
            let name = match (placed, generation) {
                (Some(placed), Some(generation)) => placed.place(
                    generation,
                    (tag.clone(), text.to_owned(), component.clone(), *strategic),
                    || world_name(inputs, tag, text, &component, *strategic),
                ),
                _ => world_name(inputs, tag, text, &component, *strategic),
            };
            match name {
                Some(name) => result.country.push(name),
                None => unplaced.push(unplaced_line(tag, &component)),
            }
        }
    }
    result
        .warnings
        .extend(placement_warnings(&unnamed, &unnamed_factions, unplaced));
    if let Some(near) = &areas.near {
        let near = place_in(inputs, near, placed, generation);
        result.warnings.extend(near.warnings.iter().cloned());
        result.near = Some(std::sync::Arc::new(near));
    }
    result
}

pub enum AreaText<'a> {
    Shown(&'a str),
    Tag(&'a str, String),
    Withheld(String),
}

pub fn area_text<'a>(tag: &'a str, text: &'a Result<String, String>, faction: bool) -> AreaText<'a> {
    match text {
        Err(reason) if faction => AreaText::Withheld(format!("{tag}: {reason}")),
        Err(reason) => AreaText::Tag(tag, format!("{tag}: {reason}")),
        Ok(text) => match text::unsupported_control(text) {
            None => AreaText::Shown(text),
            Some(control) => AreaText::Tag(
                tag,
                format!("{tag}: its name holds {control}, which map text does not draw"),
            ),
        },
    }
}

pub fn unplaced_line(tag: &str, component: &[u32]) -> String {
    format!("{tag} ({} provinces)", component.len())
}

pub fn placement_warnings(
    unnamed: &[String],
    unnamed_factions: &[String],
    mut unplaced: Vec<String>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    if !unnamed.is_empty() {
        warnings.push(format!(
            "{} country names show their tag ({}{})",
            unnamed.len(),
            unnamed
                .iter()
                .take(8)
                .cloned()
                .collect::<Vec<_>>()
                .join("; "),
            if unnamed.len() > 8 { "; …" } else { "" }
        ));
    }
    if !unnamed_factions.is_empty() {
        warnings.push(format!(
            "{} group names are not drawn ({})",
            unnamed_factions.len(),
            unnamed_factions.join("; ")
        ));
    }
    if !unplaced.is_empty() {
        unplaced.sort();
        warnings.push(format!(
            "{} country areas carry no name because the engine's placement has no line to fit ({}{})",
            unplaced.len(),
            unplaced.iter().take(8).cloned().collect::<Vec<_>>().join(", "),
            if unplaced.len() > 8 { ", …" } else { "" }
        ));
    }
    warnings
}

pub fn place_component(
    inputs: &PlacementInputs<'_>,
    key: &str,
    text: &str,
    area: &[u32],
    strategic: bool,
) -> Option<WorldName> {
    world_name(inputs, key, text, area, strategic)
}

fn world_name(
    inputs: &PlacementInputs<'_>,
    key: &str,
    text: &str,
    area: &[u32],
    strategic: bool,
) -> Option<WorldName> {
    if text.is_empty() {
        return None;
    }
    let map = inputs.map;
    let moments = (!inputs.content.moments.is_empty()).then_some(inputs.content.moments.as_slice());
    let bridged_bits = (!inputs.content.bridged_bits.is_empty()).then_some(inputs.content.bridged_bits.as_slice());
    let placed: PlacedName = names::place_name_with_moments(
        &NameInput {
            text,
            provinces: ProvinceMap {
                width: map.width,
                height: map.height,
                ids: &map.province_ids,
            },
            area,
            bridged: &inputs.content.bridged,
            bounds: Some(&inputs.content.bounds),
        },
        inputs.font,
        moments,
        bridged_bits,
    )?;
    let mut corners = Vec::with_capacity(placed.glyphs.len() * 4);
    let mut uvs = Vec::with_capacity(placed.glyphs.len());
    let mut pages = Vec::with_capacity(placed.glyphs.len());
    let mut colors = Vec::with_capacity(placed.glyphs.len());
    for glyph in &placed.glyphs {
        pages.push(inputs.font.page_of(glyph.ch)?);
        let mut heights = glyph
            .corners
            .map(|p| height_at(inputs.heightmap, p[0], p[1]));
        let saddle = (heights[0] - heights[1] + heights[2] - heights[3]) * 0.25;
        heights[0] -= saddle;
        heights[1] += saddle;
        heights[2] -= saddle;
        heights[3] += saddle;
        for (corner, height) in glyph.corners.into_iter().zip(heights) {
            let (x, z) = world_from_pixel(map.height, corner[0], corner[1]);
            corners.push([x, height, z]);
        }
        uvs.push(glyph.uv);
        colors.push(glyph.color.unwrap_or([1.0; 4]));
    }
    if uvs.is_empty() {
        return None;
    }
    let (_, z_of_min_y) = world_from_pixel(map.height, 0.0, placed.aabb[1]);
    let (_, z_of_max_y) = world_from_pixel(map.height, 0.0, placed.aabb[3]);
    Some(WorldName {
        strategic_provinces: strategic.then(|| Arc::from(area)),
        key: key.to_owned(),
        text: text.to_owned(),
        pages,
        corners,
        uvs,
        colors,
        aabb: [placed.aabb[0], z_of_max_y, placed.aabb[2], z_of_min_y],
        wrapped: placed.aabb[2] >= MapSize::of(inputs.map).x(),
        font_size: placed.font_size,
        spaces: placed.spaces_inserted,
        alpha: 1.0,
    })
}

fn height_at(heightmap: &IndexedImage, x: f32, y: f32) -> f32 {
    if heightmap.width < 2 || heightmap.height < 2 {
        return WATER_HEIGHT;
    }
    let x = x - 0.5;
    let z = heightmap.height as f32 - 1.0 - y - 0.5;
    let column = (x as i32).clamp(0, heightmap.width as i32 - 2) as usize;
    let row = (z as i32).clamp(0, heightmap.height as i32 - 2) as usize;
    let sample = |dx, dz| {
        heightmap.indices
            [(heightmap.height as usize - 1 - row - dz) * heightmap.width as usize + column + dx]
            as f32
    };
    let fx = x - column as f32;
    let fz = z - row as f32;
    let low = sample(0, 0) + (sample(1, 0) - sample(0, 0)) * fx;
    let high = sample(0, 1) + (sample(1, 1) - sample(0, 1)) * fx;
    ((low + (high - low) * fz) * HEIGHT_SCALE).max(WATER_HEIGHT)
}

#[derive(Clone, Debug, PartialEq)]
struct StaticName {
    strategic_provinces: Option<Arc<[u32]>>,
    source: usize,
    page: usize,
    chunk: usize,
    vertices: std::ops::Range<u32>,
    wrapped: bool,
    bounds: [[f32; 3]; 2],
    alpha: f32,
}

fn static_names(
    placements: &Placements,
    max_vertices: u64,
) -> (Vec<Vec<NameVertex>>, Vec<StaticName>) {
    let mut chunks: Vec<Vec<NameVertex>> = vec![Vec::new()];
    let mut names = Vec::with_capacity(placements.country.len());
    for (source, name) in placements.country.iter().enumerate() {
        let count = name.uvs.len() as u64 * 6;
        let current = chunks.last().map_or(0, Vec::len) as u64;
        if current > 0 && current + count > max_vertices {
            chunks.push(Vec::new());
        }
        let chunk = chunks.len() - 1;
        let out = chunks.last_mut().expect("one chunk");
        name_glyphs(name, source, chunk, out, &mut names);
    }
    (chunks, names)
}

fn name_glyphs(
    name: &WorldName,
    source: usize,
    chunk: usize,
    out: &mut Vec<NameVertex>,
    names: &mut Vec<StaticName>,
) {
    let mut glyph = 0;
    while glyph < name.uvs.len() {
        let page = name.pages[glyph];
        let start = out.len() as u32;
        let mut bounds = [[f32::MAX; 3], [f32::MIN; 3]];
        while glyph < name.uvs.len() && name.pages[glyph] == page {
            let uv = name.uvs[glyph];
            let color = name.colors.get(glyph).copied().unwrap_or([1.0; 4]);
            let corner = |slot: usize, u: f32, v: f32| NameVertex {
                position: name.corners[glyph * 4 + slot],
                uv: [u, v],
                color,
            };
            let (u0, v0, u1, v1) = (uv[0], uv[1], uv[2], uv[3]);
            out.extend([
                corner(0, u0, v0),
                corner(1, u1, v0),
                corner(2, u1, v1),
                corner(0, u0, v0),
                corner(2, u1, v1),
                corner(3, u0, v1),
            ]);
            for position in &name.corners[glyph * 4..glyph * 4 + 4] {
                for axis in 0..3 {
                    bounds[0][axis] = bounds[0][axis].min(position[axis]);
                    bounds[1][axis] = bounds[1][axis].max(position[axis]);
                }
            }
            glyph += 1;
        }
        names.push(StaticName {
            strategic_provinces: name.strategic_provinces.clone(),
            source,
            page,
            chunk,
            vertices: start..out.len() as u32,
            wrapped: name.wrapped,
            bounds,
            alpha: name.alpha,
        });
    }
}

fn drawn_order(vertices: &[NameVertex], country_layer: bool) -> Vec<NameVertex> {
    let order = if country_layer {
        [5, 2, 0, 2, 1, 0]
    } else {
        [5, 2, 0, 1, 2, 0]
    };
    vertices
        .chunks_exact(6)
        .flat_map(|glyph| order.map(|index| glyph[index]))
        .collect()
}

#[derive(Default)]
struct KeyedSlot {
    vertices: Vec<NameVertex>,
    placed: Vec<StaticName>,
    gpu_chunk: Option<usize>,
    gpu_base: u32,
    gpu_len: u32,
    gpu_cap: u32,
    gpu_dirty: bool,
}

#[derive(Default)]
struct Keyed {
    begun: u64,
    generation: u64,
    keys: std::collections::BTreeMap<u64, usize>,
    slots: Vec<KeyedSlot>,
    free: Vec<usize>,
    merged: Vec<(wgpu::Buffer, usize)>,
    merged_len: usize,
    scratch: Vec<NameVertex>,
    merged_dirty: bool,
    dirty_slots: Vec<usize>,
    tail_vertices: u32,
    live_vertices: u32,
    dead_vertices: u32,
}

fn keyed_source(key: u64) -> usize {
    (key as usize) << 24
}

#[derive(Clone, Debug, PartialEq)]
struct NativeDraw {
    chunk: usize,
    page: usize,
    vertices: std::ops::Range<u32>,
    view: usize,
    alpha_offset: [f32; 2],
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StrategicNames {
    #[default]
    All,
    Hover(Option<u32>),
}

fn native_hover_copies(
    names: &[StaticName],
    camera: Camera,
    viewport: [u32; 2],
    layer_alpha: f32,
    wraps: &[f32],
    strategic_names: StrategicNames,
) -> Vec<NativeDraw> {
    if layer_alpha == 0.0 {
        return Vec::new();
    }
    let mut seen = HashSet::new();
    let mut draws = Vec::new();
    for (view, wrap) in wraps.iter().copied().enumerate() {
        let mut camera = camera;
        camera.center[0] -= wrap;
        let planes = side_planes(camera, viewport);
        for group in names.chunk_by(|a, b| a.source == b.source) {
            let first = &group[0];
            if let Some(provinces) = &first.strategic_provinces
                && let StrategicNames::Hover(province) = strategic_names
                && province.is_none_or(|province| provinces.binary_search(&province).is_err())
            {
                continue;
            }
            if seen.contains(&first.source) {
                continue;
            }
            let mut bounds = first.bounds;
            for name in &group[1..] {
                for (row, values) in bounds.iter_mut().enumerate() {
                    for (axis, value) in values.iter_mut().enumerate() {
                        *value = if row == 0 {
                            value.min(name.bounds[row][axis])
                        } else {
                            value.max(name.bounds[row][axis])
                        };
                    }
                }
            }
            let offset = if first.wrapped && admits_box(bounds, -camera.map.x(), &planes) {
                -camera.map.x()
            } else if admits_box(bounds, 0., &planes) {
                0.
            } else {
                continue;
            };
            let alpha = names::label_alpha(layer_alpha) * first.alpha;
            for name in group {
                draws.push(NativeDraw {
                    chunk: name.chunk,
                    page: name.page,
                    vertices: name.vertices.clone(),
                    view,
                    alpha_offset: [alpha, offset],
                });
            }
            seen.insert(first.source);
        }
    }
    draws
}

fn arrow_draws(names: &[StaticName], admitted: &[(usize, usize)]) -> Vec<NativeDraw> {
    admitted
        .iter()
        .flat_map(|(view, source)| {
            names
                .iter()
                .filter(move |name| name.source == *source)
                .map(|name| NativeDraw {
                    chunk: name.chunk,
                    page: name.page,
                    vertices: name.vertices.clone(),
                    view: *view,
                    alpha_offset: [name.alpha, 0.],
                })
        })
        .collect()
}

pub struct NamePass {
    strategic_names: StrategicNames,
    country_layer: bool,
    compiled: Result<super::name_shader::Names, String>,
    pages: IconTextures,
    chunks: Vec<wgpu::Buffer>,
    keyed: Option<Keyed>,
    draws: Vec<NativeDraw>,
    names: Vec<StaticName>,
    names_version: u64,
    draws_for: Option<(u64, Camera, [u32; 2], u32, Vec<f32>, StrategicNames)>,
    generation: Option<u64>,
    built: Option<Vec<WorldName>>,
    count: u32,
    builds_in_upload: bool,
    unprepared: Option<String>,
    section: &'static str,
    prepared_by: &'static str,
}

impl NamePass {
    pub fn new(
        device: &wgpu::Device,
        samples: u32,
        textures: &IconTextures,
        format: wgpu::TextureFormat,
        effect: &Arc<shader_pipeline::library::Effect>,
        arrow_technique: Option<&str>,
    ) -> io::Result<Self> {
        let country_layer = arrow_technique.is_none();
        let compiled = if country_layer {
            super::name_shader::Names::new(device, effect, samples, format, DEPTH_FORMAT)
        } else {
            super::name_shader::Names::with_technique(
                device,
                effect,
                samples,
                format,
                DEPTH_FORMAT,
                arrow_technique,
            )
        }
        .map_err(|error| error.to_string());
        Ok(Self {
            strategic_names: StrategicNames::All,
            country_layer,
            compiled,
            pages: textures.clone(),
            chunks: Vec::new(),
            keyed: None,
            draws: Vec::new(),
            names: Vec::new(),
            names_version: 0,
            draws_for: None,
            generation: None,
            built: None,
            count: 0,
            builds_in_upload: false,
            unprepared: None,
            section: if country_layer { "names far" } else { "plan labels" },
            prepared_by: "nothing",
        })
    }

    pub fn build_in_upload(&mut self, builds: bool) {
        self.builds_in_upload = builds;
    }

    pub fn record_as(&mut self, section: &'static str) {
        self.section = section;
    }

    pub fn prepared_by_install(&mut self) {
        self.prepared_by = "install";
    }

    fn holds(&self, placements: &Placements) -> bool {
        self.generation == Some(placements.generation)
            || self.keyed.as_ref().is_some_and(|keyed| {
                placements.country.is_empty()
                    && (keyed.begun..=keyed.generation).contains(&placements.generation)
            })
            || self.built.as_ref() == Some(&placements.country)
    }

    pub fn set_strategic_names(&mut self, selection: StrategicNames) {
        self.strategic_names = selection;
    }

    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        placements: &Placements,
        camera: Camera,
        viewport: [u32; 2],
        layer_alpha: f32,
        wrap: &[f32],
    ) {
        self.unprepared = None;
        let held = self.holds(placements);
        if viewer_runtime::view_record::on() {
            let section = self.section;
            viewer_runtime::view_record::set(section, "handed_generation", placements.generation);
            viewer_runtime::view_record::set(section, "handed_names", placements.country.len() as u64);
            viewer_runtime::view_record::set(section, "held_generation", self.generation.unwrap_or(0));
            viewer_runtime::view_record::add(section, if held { "frames_held" } else { "frames_not_held" }, 1);
        }
        if held || self.builds_in_upload {
            if !held {
                self.prepared_by = "draw";
            }
            self.prepare_static(device, placements);
        } else if placements.country.is_empty() {
            self.draws.clear();
            self.draws_for = None;
            self.update_count();
            return;
        } else {
            let reason = format!(
                "{} reached their frame without their glyph buffers prepared (handed generation {} of {} names; the buffers hold generation {:?}, keyed {:?}, {} names built, prepared last by {})",
                if self.country_layer {
                    "country names"
                } else {
                    "plan labels"
                },
                placements.generation,
                placements.country.len(),
                self.generation,
                self.keyed.as_ref().map(|keyed| keyed.begun..=keyed.generation),
                self.built.as_ref().map_or(0, Vec::len),
                self.prepared_by,
            );
            {
                self.draws.clear();
                self.draws_for = None;
                self.unprepared = Some(reason);
                self.update_count();
                return;
            }
        }
        if self
            .keyed
            .as_ref()
            .is_some_and(|keyed| keyed.merged_dirty || !keyed.dirty_slots.is_empty())
        {
            self.sync_keyed_buffers(device, queue);
        }
        if self.country_layer {
            let key = (
                self.names_version,
                camera,
                viewport,
                layer_alpha.to_bits(),
                self.strategic_names,
            );
            let same = self.draws_for.as_ref().is_some_and(|cached| {
                (cached.0, cached.1, cached.2, cached.3, cached.5) == key
                    && cached.4.as_slice() == wrap
            });
            if !same {
                self.draws = native_hover_copies(
                    &self.names,
                    camera,
                    viewport,
                    layer_alpha,
                    wrap,
                    self.strategic_names,
                );
                self.draws_for = Some((
                    key.0,
                    key.1,
                    key.2,
                    key.3,
                    wrap.to_vec(),
                    key.4,
                ));
                self.update_count();
            }
        } else {
            self.draws.clear();
            self.draws_for = None;
            self.update_count();
        }
    }

    pub fn prepare_static(&mut self, device: &wgpu::Device, placements: &Placements) {
        if self.keyed.is_some() && self.holds(placements) {
            return;
        }
        if self.generation != Some(placements.generation)
            && self.built.as_ref() != Some(&placements.country)
        {
            self.keyed = None;
            let limit = device.limits().max_buffer_size;
            let max_vertices = (limit / std::mem::size_of::<NameVertex>() as u64).max(6);
            let (chunks, names) = static_names(placements, max_vertices);
            self.chunks = chunks
                .iter()
                .filter(|chunk| !chunk.is_empty())
                .map(|chunk| {
                    let vertices = drawn_order(chunk, self.country_layer);
                    shader_pipeline::gpu::stats::create_buffer_init(
                        &device,
                        &wgpu::util::BufferInitDescriptor {
                            label: Some("native mapname vertices"),
                            contents: bytemuck::cast_slice(&vertices),
                            usage: wgpu::BufferUsages::VERTEX,
                        },
                    )
                })
                .collect();
            self.names = names;
            self.names_version = self.names_version.wrapping_add(1);
            self.draws_for = None;
            self.built = Some(placements.country.clone());
        }
        self.generation = Some(placements.generation);
    }

    pub fn holds_placements(&self, placements: &Placements) -> bool {
        placements.country.is_empty() || self.holds(placements)
    }

    pub fn keyed_generation(&self) -> Option<u64> {
        self.keyed.as_ref().map(|keyed| keyed.generation)
    }

    pub fn begin_keyed(&mut self, generation: u64) {
        self.chunks.clear();
        self.names.clear();
        self.names_version = self.names_version.wrapping_add(1);
        self.draws.clear();
        self.draws_for = None;
        self.built = None;
        self.keyed = Some(Keyed { begun: generation, generation, ..Keyed::default() });
        self.generation = Some(generation);
        self.prepared_by = "keys";
        self.update_count();
    }

    pub fn set_keyed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        generation: u64,
        key: u64,
        names: &[&WorldName],
    ) -> io::Result<()> {
        let Some(keyed) = self.keyed.as_mut() else {
            return Err(invalid("country names set by key before they were begun by key"));
        };
        if names.len() >= 1 << 24 || key >= 1 << 39 {
            return Err(invalid(format!("country names of key {key} beyond what a key holds")));
        }
        let first = keyed_source(key);
        let existing_slot = keyed.keys.get(&key).copied();
        let (new_vertices, new_placed) = if names.is_empty() {
            (Vec::new(), Vec::new())
        } else {
            let (mut vertices, mut placed) = (Vec::new(), Vec::new());
            let slot_hint = existing_slot.unwrap_or_else(|| keyed.free.last().copied().unwrap_or(keyed.slots.len()));
            for (at, name) in names.iter().enumerate() {
                name_glyphs(name, first + at, slot_hint, &mut vertices, &mut placed);
            }
            if !vertices.is_empty() {
                let limit = device.limits().max_buffer_size;
                if (vertices.len() * std::mem::size_of::<NameVertex>()) as u64 > limit {
                    return Err(invalid(format!("country names of key {key} overflow one glyph buffer")));
                }
                let vertices = drawn_order(&vertices, self.country_layer);
                (vertices, placed)
            } else {
                (Vec::new(), Vec::new())
            }
        };
        let _ = queue;
        if let Some(slot) = existing_slot {
            if !new_vertices.is_empty() {
                let entry = &mut keyed.slots[slot];
                let new_len = new_vertices.len() as u32;
                let reuse_in_place = keyed.merged_len == 1
                    && !keyed.merged_dirty
                    && entry.gpu_chunk == Some(0)
                    && new_len <= entry.gpu_cap;
                if reuse_in_place {
                    keyed.live_vertices = keyed.live_vertices.saturating_sub(entry.gpu_len).saturating_add(new_len);
                    entry.vertices = new_vertices;
                    entry.placed = new_placed;
                    entry.gpu_len = new_len;
                    entry.gpu_dirty = true;
                    keyed.dirty_slots.push(slot);
                } else {
                    if entry.gpu_chunk.is_some() {
                        keyed.dead_vertices = keyed.dead_vertices.saturating_add(entry.gpu_cap);
                        keyed.live_vertices = keyed.live_vertices.saturating_sub(entry.gpu_len);
                    }
                    *entry = KeyedSlot {
                        vertices: new_vertices,
                        placed: new_placed,
                        gpu_chunk: None,
                        gpu_base: 0,
                        gpu_len: 0,
                        gpu_cap: 0,
                        gpu_dirty: true,
                    };
                    if keyed.merged_len == 1 && !keyed.merged_dirty {
                        keyed.dirty_slots.push(slot);
                    } else {
                        keyed.merged_dirty = true;
                    }
                }
            } else {
                keyed.keys.remove(&key);
                let entry = &mut keyed.slots[slot];
                if entry.gpu_chunk.is_some() {
                    keyed.dead_vertices = keyed.dead_vertices.saturating_add(entry.gpu_cap);
                    keyed.live_vertices = keyed.live_vertices.saturating_sub(entry.gpu_len);
                    entry.gpu_chunk = None;
                    entry.gpu_base = 0;
                    entry.gpu_len = 0;
                    entry.gpu_cap = 0;
                    entry.gpu_dirty = false;
                }
                entry.vertices.clear();
                entry.placed.clear();
                keyed.free.push(slot);
                if keyed.merged_len == 1 && !keyed.merged_dirty {
                    keyed.dirty_slots.push(slot);
                } else {
                    keyed.merged_dirty = true;
                }
            }
        } else if !new_vertices.is_empty() {
            let slot = keyed.free.pop().unwrap_or_else(|| {
                keyed.slots.push(KeyedSlot::default());
                keyed.slots.len() - 1
            });
            keyed.slots[slot] = KeyedSlot {
                vertices: new_vertices,
                placed: new_placed,
                gpu_chunk: None,
                gpu_base: 0,
                gpu_len: 0,
                gpu_cap: 0,
                gpu_dirty: true,
            };
            keyed.keys.insert(key, slot);
            if keyed.merged_len == 1 && !keyed.merged_dirty {
                keyed.dirty_slots.push(slot);
            } else {
                keyed.merged_dirty = true;
            }
        }
        keyed.generation = generation;
        self.generation = Some(generation);
        Ok(())
    }

    fn sync_keyed_buffers(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(keyed) = self.keyed.as_mut() else {
            return;
        };
        if !keyed.merged_dirty && keyed.merged_len == 1 && !keyed.dirty_slots.is_empty() {
            let stride = std::mem::size_of::<NameVertex>();
            let cap_vertices = keyed.merged[0].1 / stride;
            let mut added_vertices = 0usize;
            for &slot in &keyed.dirty_slots {
                let entry = &keyed.slots[slot];
                if entry.gpu_chunk.is_none() && !entry.vertices.is_empty() {
                    added_vertices += entry.vertices.len();
                }
            }
            let fits = keyed.tail_vertices as usize + added_vertices <= cap_vertices
                && keyed.dead_vertices <= keyed.live_vertices.saturating_mul(2).max(1024);
            if fits {
                let dirty = std::mem::take(&mut keyed.dirty_slots);
                for slot in dirty {
                    let entry = &mut keyed.slots[slot];
                    if entry.vertices.is_empty() || !entry.gpu_dirty {
                        continue;
                    }
                    entry.gpu_dirty = false;
                    if entry.gpu_chunk == Some(0) {
                        let byte_offset = (entry.gpu_base as usize * stride) as u64;
                        queue.write_buffer(
                            &keyed.merged[0].0,
                            byte_offset,
                            bytemuck::cast_slice(&entry.vertices),
                        );
                        continue;
                    }
                    let base = keyed.tail_vertices;
                    let len = entry.vertices.len() as u32;
                    let byte_offset = (base as usize * stride) as u64;
                    queue.write_buffer(
                        &keyed.merged[0].0,
                        byte_offset,
                        bytemuck::cast_slice(&entry.vertices),
                    );
                    entry.gpu_chunk = Some(0);
                    entry.gpu_base = base;
                    entry.gpu_len = len;
                    entry.gpu_cap = len;
                    keyed.tail_vertices = base + len;
                    keyed.live_vertices = keyed.live_vertices.saturating_add(len);
                }
                self.names.clear();
                for &slot in keyed.keys.values() {
                    let entry = &keyed.slots[slot];
                    let Some(chunk) = entry.gpu_chunk else {
                        continue;
                    };
                    for name in &entry.placed {
                        let range = name.vertices.start as usize..name.vertices.end as usize;
                        let len = range.end.saturating_sub(range.start);
                        if len == 0 || range.end > entry.vertices.len() {
                            continue;
                        }
                        let mut moved = name.clone();
                        moved.chunk = chunk;
                        moved.vertices =
                            (entry.gpu_base + name.vertices.start)..(entry.gpu_base + name.vertices.end);
                        self.names.push(moved);
                    }
                }
                self.names_version = self.names_version.wrapping_add(1);
                self.draws_for = None;
                return;
            }
        }
        self.rebuild_keyed_buffers(device, queue);
    }

    fn rebuild_keyed_buffers(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        let Some(keyed) = self.keyed.as_mut() else {
            return;
        };
        let limit = device.limits().max_buffer_size;
        let max_vertices = (limit / std::mem::size_of::<NameVertex>() as u64).max(6) as usize;
        keyed.merged_len = 0;
        keyed.dirty_slots.clear();
        keyed.tail_vertices = 0;
        keyed.live_vertices = 0;
        keyed.dead_vertices = 0;
        self.names.clear();
        keyed.scratch.clear();
        let flush = |chunk_index: usize, vertices: &[NameVertex], merged: &mut Vec<(wgpu::Buffer, usize)>| {
            let bytes = bytemuck::cast_slice(vertices);
            let need = bytes.len();
            let reuse = merged.get(chunk_index).is_some_and(|(_, cap)| *cap >= need);
            if reuse {
                queue.write_buffer(&merged[chunk_index].0, 0, bytes);
            } else {
                let cap = (need * 2)
                    .next_power_of_two()
                    .max(64 * 1024)
                    .min(limit as usize)
                    .max(need);
                let buffer = shader_pipeline::gpu::stats::create_buffer(
                    device,
                    &wgpu::BufferDescriptor {
                        label: Some("native mapname merged vertices"),
                        size: cap as u64,
                        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    },
                );
                queue.write_buffer(&buffer, 0, bytes);
                if chunk_index < merged.len() {
                    merged[chunk_index] = (buffer, cap);
                } else {
                    merged.push((buffer, cap));
                }
            }
        };
        let keys: Vec<usize> = keyed.keys.values().copied().collect();
        for slot in keys {
            let entry = &mut keyed.slots[slot];
            let slot_len = entry.vertices.len();
            if slot_len == 0 {
                entry.gpu_chunk = None;
                entry.gpu_base = 0;
                entry.gpu_len = 0;
                entry.gpu_cap = 0;
                entry.gpu_dirty = false;
                continue;
            }
            if !keyed.scratch.is_empty() && keyed.scratch.len() + slot_len > max_vertices {
                flush(keyed.merged_len, &keyed.scratch, &mut keyed.merged);
                keyed.merged_len += 1;
                keyed.scratch.clear();
            }
            let slot_base = keyed.scratch.len() as u32;
            keyed.scratch.extend_from_slice(&entry.vertices);
            entry.gpu_chunk = Some(keyed.merged_len);
            entry.gpu_base = slot_base;
            entry.gpu_len = slot_len as u32;
            entry.gpu_cap = slot_len as u32;
            entry.gpu_dirty = false;
            for name in &entry.placed {
                let range = name.vertices.start as usize..name.vertices.end as usize;
                let len = range.end.saturating_sub(range.start);
                if len == 0 || range.end > slot_len {
                    continue;
                }
                let mut moved = name.clone();
                moved.chunk = keyed.merged_len;
                moved.vertices = (slot_base + name.vertices.start)..(slot_base + name.vertices.end);
                self.names.push(moved);
            }
        }
        if !keyed.scratch.is_empty() {
            let tail = keyed.scratch.len() as u32;
            flush(keyed.merged_len, &keyed.scratch, &mut keyed.merged);
            keyed.merged_len += 1;
            if keyed.merged_len == 1 {
                keyed.tail_vertices = tail;
                keyed.live_vertices = tail;
            }
        }
        keyed.merged_dirty = false;
        self.names_version = self.names_version.wrapping_add(1);
        self.draws_for = None;
    }

    fn chunk(&self, chunk: usize) -> io::Result<&wgpu::Buffer> {
        match &self.keyed {
            Some(keyed) => (chunk < keyed.merged_len)
                .then(|| &keyed.merged[chunk].0),
            None => self.chunks.get(chunk),
        }
        .ok_or_else(|| invalid(format!("map name glyph buffer {chunk} unavailable")))
    }

    pub fn select_arrows(&mut self, admitted: &[(usize, usize)]) {
        self.draws = arrow_draws(&self.names, admitted);
        self.update_count();
    }

    fn update_count(&mut self) {
        self.count = self
            .draws
            .iter()
            .map(|draw| u64::from(draw.vertices.end - draw.vertices.start))
            .sum::<u64>()
            .min(u64::from(u32::MAX)) as u32;
    }

    pub fn validate_draw(&self, frames: &[&[u8]], view: Option<usize>) -> io::Result<()> {
        if let Some(reason) = &self.unprepared {
            return Err(io::Error::other(reason.clone()));
        }
        for draw in self
            .draws
            .iter()
            .filter(|draw| view.is_none_or(|view| draw.view == view))
        {
            if draw.page >= self.pages.page_count() {
                return Err(invalid(format!("map name font page {} unavailable", draw.page)));
            }
            frames
                .get(draw.view)
                .ok_or_else(|| invalid("map name camera view unavailable"))?;
        }
        Ok(())
    }

    pub fn warm_pages(&self) {
        for page in 0..self.pages.page_count() {
            let _ = self.pages.view(page);
        }
    }

    pub fn draw(
        &self,
        arena: &shader_pipeline::gpu::Arena,
        frames: &[&[u8]],
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
    ) -> io::Result<()> {
        self.draw_view(arena, frames, encoder, targets, None, None)
    }

    pub fn draw_view(
        &self,
        arena: &shader_pipeline::gpu::Arena,
        frames: &[&[u8]],
        encoder: &mut wgpu::CommandEncoder,
        targets: &Targets,
        view: Option<usize>,
        retained: Option<&RefCell<viewer_gpu::shader_scene::State>>,
    ) -> io::Result<()> {
        self.validate_draw(frames, view)?;
        let draws: Vec<_> = self
            .draws
            .iter()
            .filter(|draw| view.is_none_or(|view| draw.view == view))
            .collect();
        if draws.is_empty() {
            return Ok(());
        }
        let compiled = viewer_gpu::gpu_contract::compiled(&self.compiled)?;
        let mut binding_keys: Vec<(usize, usize, u32, u32)> = Vec::new();
        let mut unique_bindings = Vec::new();
        let mut draw_binding: Vec<usize> = Vec::with_capacity(draws.len());
        for draw in &draws {
            let key = (
                draw.view,
                draw.page,
                draw.alpha_offset[0].to_bits(),
                draw.alpha_offset[1].to_bits(),
            );
            if let Some(idx) = binding_keys.iter().position(|held| *held == key) {
                draw_binding.push(idx);
            } else {
                let page = self.pages.view(draw.page).ok_or_else(|| {
                    invalid(self.pages.failure().unwrap_or("map name font page unavailable"))
                })?;
                let frame = frames[draw.view];
                if let Some(retained) = retained {
                    compiled.retain(&mut retained.borrow_mut(), frame, draw.alpha_offset, &page);
                }
                let built = compiled.bindings(arena, frame, draw.alpha_offset, &page)?;
                let idx = unique_bindings.len();
                binding_keys.push(key);
                unique_bindings.push(built);
                draw_binding.push(idx);
            }
        }
        let mut pass = viewer_gpu::shader_scene::surface_pass(
            encoder,
            targets,
            "compiled map names",
            compiled.clock.for_frames(frames),
        );
        let pass = &mut pass;
        compiled.begin(pass);
        let buffers = draws
            .iter()
            .map(|draw| self.chunk(draw.chunk))
            .collect::<io::Result<Vec<_>>>()?;
        let mut previous_idx: Option<usize> = None;
        let mut previous_buf: Option<*const wgpu::Buffer> = None;
        let mut i = 0;
        while i < draws.len() {
            let bidx = draw_binding[i];
            let buffer = buffers[i];
            let ptr = std::ptr::from_ref(buffer);
            let start = draws[i].vertices.start;
            let mut end = draws[i].vertices.end;
            while i + 1 < draws.len()
                && draw_binding[i + 1] == bidx
                && std::ptr::from_ref(buffers[i + 1]) == ptr
                && draws[i + 1].vertices.start == end
            {
                i += 1;
                end = draws[i].vertices.end;
            }
            if previous_idx != Some(bidx) {
                unique_bindings[bidx].bind_after(pass, previous_idx.map(|idx| &unique_bindings[idx]));
                previous_idx = Some(bidx);
            }
            if previous_buf != Some(ptr) {
                shader_pipeline::gpu::stats::state();
                pass.set_vertex_buffer(0, buffer.slice(..));
                previous_buf = Some(ptr);
            }
            shader_pipeline::gpu::stats::draw();
            pass.draw(start..end, 0..1);
            i += 1;
        }
        Ok(())
    }

    pub fn vertex_count(&self) -> u32 {
        self.count
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerFade(pub f32);

impl LayerFade {
    fn target(camera: Camera) -> f32 {
        if camera.height >= camera.defines.country_names_cutoff {
            1.0
        } else {
            0.0
        }
    }

    pub fn instant(camera: Camera) -> Self {
        Self(Self::target(camera))
    }

    pub fn strategic_hover(
        self,
        show_all: bool,
        picked: Option<u32>,
        previous: Option<u32>,
    ) -> Self {
        if !show_all && picked.is_some() && picked != previous {
            Self(0.0)
        } else {
            self
        }
    }

    pub fn step(self, camera: Camera, delta: f32) -> Self {
        let (value, target, delta) = (self.0, Self::target(camera), delta.max(0.0));
        Self(if target > value {
            (value + delta).min(target)
        } else {
            (value - delta).max(target)
        })
    }
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

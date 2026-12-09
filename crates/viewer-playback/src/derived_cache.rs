use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
};

use content_reader_image::native::Decode;
use content_reader_layers::ResolvedLayers;
use content_reader_map::{
    map::{CountryColors, MapData, ProvinceDefinition, ProvinceKind},
    movement::MovementMap,
};
use content_reader_regions::regions::{StrategicRegion, StrategicRegions};
use viewer_borders::{
    borders::{BorderClass, BorderDraw, BorderMesh, BorderMeshes, Vertex as BorderVertex},
    strait_shader::StraitVertex,
};
use viewer_gpu::province_geometry::ProvinceGeometry;
use viewer_map_text::{name_pass::ProvinceGraph, names::ProvinceBounds};
use viewer_runtime::disk_cache::{self, BinReader, BinWriter, Digest, KeyHasher};
use viewer_terrain::{
    river_shader::Run as RiverRun,
    rivers::{Reported as RiverReported, River, RiverDefines, RiverMesh, RiverVertex, Seed as RiverSeed, Trace as RiverTrace},
};

const NAMESPACE: &str = "v1";
const VERSION_MAP_REGIONS: u32 = 2;
const VERSION_BORDERS: u32 = 1;
const VERSION_GEOMETRY: u32 = 1;
const VERSION_MOVEMENT: u32 = 1;
const VERSION_NAMES: u32 = 1;
const VERSION_ASSET_BITMAPS: u32 = 5;
const VERSION_LOC_ASSETS: u32 = 1;
const VERSION_SNOW_CELLS: u32 = 1;
const VERSION_INTEL_CELLS: u32 = 1;
const VERSION_RIVERS: u32 = 1;

#[derive(Clone, Debug)]
pub struct MapCache {
    cache_dir: PathBuf,
    recorded_key: Digest,
    full_key: Digest,
}

impl MapCache {
    pub fn new(
        cache_dir: &Path,
        layers: &ResolvedLayers,
        game_version: &str,
        recorded_language: &str,
        texture_quality: u8,
        decode: Decode,
        visual_revision: &str,
    ) -> Self {
        let mut recorded = KeyHasher::new();
        recorded.update_str("map-derived/recorded/v1");
        recorded.update_fixed(&layers.context_digest());
        recorded.update_str(game_version);
        let recorded_key = recorded.finish();

        let mut full = KeyHasher::new();
        full.update_str("map-derived/full/v1");
        full.update_fixed(&recorded_key.0);
        full.update_fixed(&layers.presentation().art_stack_key());
        full.update_str(recorded_language);
        full.update_u8(texture_quality);
        full.update_str(&format!("{decode:?}"));
        full.update_str(visual_revision);
        let full_key = full.finish();

        Self {
            cache_dir: cache_dir.to_path_buf(),
            recorded_key,
            full_key,
        }
    }

    pub fn recorded_key(&self) -> Digest {
        self.recorded_key
    }

    pub fn full_key(&self) -> Digest {
        self.full_key
    }

    fn path(&self, key: Digest, name: &str) -> PathBuf {
        disk_cache::entry_path(&self.cache_dir, NAMESPACE, key, name)
    }

    pub fn map_and_regions(
        &self,
        build: impl FnOnce() -> io::Result<(MapData, StrategicRegions)>,
    ) -> io::Result<(MapData, StrategicRegions)> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.recorded_key, "map_regions"),
            VERSION_MAP_REGIONS,
            self.recorded_key,
            build,
            |(map, regions), out| {
                encode_map_data(map, out);
                encode_strategic_regions(regions, out);
            },
            |input| Some((decode_map_data(input)?, decode_strategic_regions(input)?)),
        )
    }

    pub fn try_load_borders(
        &self,
        border_width: f32,
    ) -> Option<(Vec<StraitVertex>, BorderMeshes)> {
        if self.cache_dir.as_os_str().is_empty() {
            return None;
        }
        let mut h = KeyHasher::new();
        h.update_fixed(&self.full_key.0);
        h.update_u32(border_width.to_bits());
        let key = h.finish();
        disk_cache::read_verified_with(&self.path(key, "borders"), VERSION_BORDERS, key, |payload| {
            let mut reader = BinReader::new(payload);
            let decoded = (decode_straits(&mut reader)?, decode_border_meshes(&mut reader)?);
            reader.is_empty().then_some(decoded)
        })
    }

    pub fn borders(
        &self,
        border_width: f32,
        build: impl FnOnce() -> io::Result<(Vec<StraitVertex>, BorderMeshes)>,
    ) -> io::Result<(Vec<StraitVertex>, BorderMeshes)> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        let mut h = KeyHasher::new();
        h.update_fixed(&self.full_key.0);
        h.update_u32(border_width.to_bits());
        let key = h.finish();
        disk_cache::load_or_build(
            self.path(key, "borders"),
            VERSION_BORDERS,
            key,
            build,
            |(straits, meshes), out| {
                encode_straits(straits, out);
                encode_border_meshes(meshes, out);
            },
            |input| Some((decode_straits(input)?, decode_border_meshes(input)?)),
        )
    }

    pub fn geometry(
        &self,
        build: impl FnOnce() -> io::Result<ProvinceGeometry>,
    ) -> io::Result<ProvinceGeometry> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.recorded_key, "geometry"),
            VERSION_GEOMETRY,
            self.recorded_key,
            build,
            |geometry, out| geometry.encode(out),
            ProvinceGeometry::decode,
        )
    }

    pub fn movement_map(
        &self,
        build: impl FnOnce() -> io::Result<MovementMap>,
    ) -> io::Result<MovementMap> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.recorded_key, "movement"),
            VERSION_MOVEMENT,
            self.recorded_key,
            build,
            |map, out| out.bytes(&map.encode_bytes()),
            |input| MovementMap::decode_bytes(input.bytes()?),
        )
    }

    pub fn names_graph(
        &self,
        build: impl FnOnce() -> io::Result<(ProvinceGraph, HashMap<u32, ProvinceBounds>)>,
    ) -> io::Result<(ProvinceGraph, HashMap<u32, ProvinceBounds>)> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.recorded_key, "names_graph"),
            VERSION_NAMES,
            self.recorded_key,
            build,
            |(graph, bounds), out| {
                graph.encode(out);
                encode_province_bounds(bounds, out);
            },
            |input| Some((ProvinceGraph::decode(input)?, decode_province_bounds(input)?)),
        )
    }

    pub fn asset_bitmaps(
        &self,
        build: impl FnOnce() -> io::Result<viewer_world::map_assets::AssetBitmaps>,
    ) -> io::Result<viewer_world::map_assets::AssetBitmaps> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.recorded_key, "asset_bitmaps"),
            VERSION_ASSET_BITMAPS,
            self.recorded_key,
            build,
            encode_asset_bitmaps,
            decode_asset_bitmaps,
        )
    }

    pub fn loc_assets(
        &self,
        build: impl FnOnce() -> io::Result<viewer_native_gui::native_gui::Assets>,
    ) -> io::Result<viewer_native_gui::native_gui::Assets> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.full_key, "loc_assets"),
            VERSION_LOC_ASSETS,
            self.full_key,
            build,
            encode_gui_assets,
            decode_gui_assets,
        )
    }

    pub fn snow_cells(
        &self,
        build: impl FnOnce() -> io::Result<map_snow::SnowCells>,
    ) -> io::Result<map_snow::SnowCells> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.recorded_key, "snow_cells"),
            VERSION_SNOW_CELLS,
            self.recorded_key,
            build,
            |cells, out| out.bytes(&cells.encode_bytes()),
            |input| map_snow::SnowCells::decode_bytes(input.bytes()?),
        )
    }

    pub fn intel_cells(
        &self,
        build: impl FnOnce() -> io::Result<viewer_gpu::textures::IntelCells>,
    ) -> io::Result<viewer_gpu::textures::IntelCells> {
        if self.cache_dir.as_os_str().is_empty() {
            return build();
        }
        disk_cache::load_or_build(
            self.path(self.recorded_key, "intel_cells"),
            VERSION_INTEL_CELLS,
            self.recorded_key,
            build,
            |cells, out| out.bytes(&cells.encode_bytes()),
            |input| viewer_gpu::textures::IntelCells::decode_bytes(input.bytes()?),
        )
    }

    fn rivers_key(&self, defs: RiverDefines) -> Digest {
        let mut h = KeyHasher::new();
        h.update_fixed(&self.full_key.0);
        h.update_u32(defs.fade_from.to_bits());
        h.update_u32(defs.fade_to.to_bits());
        h.finish()
    }

    pub fn try_load_rivers(&self, defs: RiverDefines) -> Option<(RiverMesh, RiverTrace)> {
        if self.cache_dir.as_os_str().is_empty() {
            return None;
        }
        let key = self.rivers_key(defs);
        disk_cache::read_verified_with(&self.path(key, "rivers"), VERSION_RIVERS, key, |payload| {
            let mut reader = BinReader::new(payload);
            let decoded = (decode_river_mesh(&mut reader)?, decode_river_trace(&mut reader)?);
            reader.is_empty().then_some(decoded)
        })
    }

    pub fn store_rivers(&self, defs: RiverDefines, mesh: &RiverMesh, trace: &RiverTrace) {
        if self.cache_dir.as_os_str().is_empty() {
            return;
        }
        let key = self.rivers_key(defs);
        let mut writer = BinWriter::new();
        encode_river_mesh(mesh, &mut writer);
        encode_river_trace(trace, &mut writer);
        let frame = disk_cache::encode_frame(VERSION_RIVERS, key, &writer.into_bytes());
        disk_cache::write_async(self.path(key, "rivers"), frame);
    }
}

fn encode_river_runs(runs: &[RiverRun], out: &mut BinWriter) {
    out.usize(runs.len());
    for run in runs {
        out.u32(run.indices.start);
        out.u32(run.indices.end);
        out.f32(run.direction);
    }
}

fn decode_river_runs(input: &mut BinReader<'_>) -> Option<Vec<RiverRun>> {
    let len = input.usize()?;
    let mut runs = Vec::with_capacity(len);
    for _ in 0..len {
        let start = input.u32()?;
        let end = input.u32()?;
        let direction = input.f32()?;
        runs.push(RiverRun {
            indices: start..end,
            direction,
        });
    }
    Some(runs)
}

fn encode_river_mesh(mesh: &RiverMesh, out: &mut BinWriter) {
    out.usize(mesh.vertices.len());
    #[cfg(target_endian = "little")]
    {
        if std::mem::size_of::<RiverVertex>() == 32 {
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    mesh.vertices.as_ptr().cast::<u8>(),
                    mesh.vertices.len() * 32,
                )
            };
            out.fixed(bytes);
        } else {
            for v in &mesh.vertices {
                for x in v.position {
                    out.f32(x);
                }
                for x in v.uv_tangent {
                    out.f32(x);
                }
            }
        }
    }
    #[cfg(not(target_endian = "little"))]
    for v in &mesh.vertices {
        for x in v.position {
            out.f32(x);
        }
        for x in v.uv_tangent {
            out.f32(x);
        }
    }
    out.u32_slice(&mesh.indices);
    out.usize(mesh.ribbons);
    encode_river_runs(&mesh.runs, out);
    out.u32_slice(&mesh.coarse_indices);
    encode_river_runs(&mesh.coarse_runs, out);
}

fn decode_river_mesh(input: &mut BinReader<'_>) -> Option<RiverMesh> {
    let v_len = input.usize()?;
    let vertices = {
        #[cfg(target_endian = "little")]
        {
            if std::mem::size_of::<RiverVertex>() == 32 {
                let byte_len = v_len.checked_mul(32)?;
                let raw = input.take(byte_len)?;
                let mut out = vec![
                    RiverVertex {
                        position: [0.0; 4],
                        uv_tangent: [0.0; 4],
                    };
                    v_len
                ];
                unsafe {
                    std::ptr::copy_nonoverlapping(
                        raw.as_ptr(),
                        out.as_mut_ptr().cast::<u8>(),
                        byte_len,
                    );
                }
                out
            } else {
                let mut vertices = Vec::with_capacity(v_len);
                for _ in 0..v_len {
                    let position = [input.f32()?, input.f32()?, input.f32()?, input.f32()?];
                    let uv_tangent = [input.f32()?, input.f32()?, input.f32()?, input.f32()?];
                    vertices.push(RiverVertex {
                        position,
                        uv_tangent,
                    });
                }
                vertices
            }
        }
        #[cfg(not(target_endian = "little"))]
        {
            let mut vertices = Vec::with_capacity(v_len);
            for _ in 0..v_len {
                let position = [input.f32()?, input.f32()?, input.f32()?, input.f32()?];
                let uv_tangent = [input.f32()?, input.f32()?, input.f32()?, input.f32()?];
                vertices.push(RiverVertex {
                    position,
                    uv_tangent,
                });
            }
            vertices
        }
    };
    let indices = input.vec_u32()?;
    let ribbons = input.usize()?;
    let runs = decode_river_runs(input)?;
    let coarse_indices = input.vec_u32()?;
    let coarse_runs = decode_river_runs(input)?;
    Some(RiverMesh {
        vertices,
        indices,
        ribbons,
        runs,
        coarse_indices,
        coarse_runs,
    })
}

fn encode_reported(items: &[RiverReported], out: &mut BinWriter) {
    out.usize(items.len());
    for item in items {
        out.u32(item.x);
        out.u32(item.y);
        out.u32(item.points);
    }
}

fn decode_reported(input: &mut BinReader<'_>) -> Option<Vec<RiverReported>> {
    let len = input.usize()?;
    let mut items = Vec::with_capacity(len);
    for _ in 0..len {
        items.push(RiverReported {
            x: input.u32()?,
            y: input.u32()?,
            points: input.u32()?,
        });
    }
    Some(items)
}

fn encode_river_trace(trace: &RiverTrace, out: &mut BinWriter) {
    out.usize(trace.rivers.len());
    for river in &trace.rivers {
        out.usize(river.points.len());
        for &[x, y] in &river.points {
            out.f32(x);
            out.f32(y);
        }
        out.bytes(&river.widths);
        match river.seed {
            RiverSeed::Source => out.u8(0),
            RiverSeed::Junction(v) => {
                out.u8(1);
                out.u8(v);
            }
        }
        out.u32(river.seed_pixel[0]);
        out.u32(river.seed_pixel[1]);
    }
    encode_reported(&trace.too_small, out);
    encode_reported(&trace.circular, out);
    out.u32(trace.junctions);
    out.u32(trace.junctions_used);
    out.u32(trace.sources);
    out.u32(trace.unreachable);
}

fn decode_river_trace(input: &mut BinReader<'_>) -> Option<RiverTrace> {
    let r_len = input.usize()?;
    let mut rivers = Vec::with_capacity(r_len);
    for _ in 0..r_len {
        let p_len = input.usize()?;
        let mut points = Vec::with_capacity(p_len);
        for _ in 0..p_len {
            points.push([input.f32()?, input.f32()?]);
        }
        let widths = input.bytes()?.to_vec();
        let seed = match input.u8()? {
            0 => RiverSeed::Source,
            1 => RiverSeed::Junction(input.u8()?),
            _ => return None,
        };
        let seed_pixel = [input.u32()?, input.u32()?];
        rivers.push(River {
            points,
            widths,
            seed,
            seed_pixel,
        });
    }
    let too_small = decode_reported(input)?;
    let circular = decode_reported(input)?;
    Some(RiverTrace {
        rivers,
        too_small,
        circular,
        junctions: input.u32()?,
        junctions_used: input.u32()?,
        sources: input.u32()?,
        unreachable: input.u32()?,
    })
}

fn encode_rle_u32(values: &[u32], out: &mut BinWriter) {
    out.usize(values.len());
    let mut runs: Vec<u32> = Vec::new();
    let mut i = 0;
    while i < values.len() {
        let val = values[i];
        let start = i;
        i += 1;
        while i < values.len() && values[i] == val {
            i += 1;
        }
        let mut count = i - start;
        while count > u32::MAX as usize {
            runs.push(val);
            runs.push(u32::MAX);
            count -= u32::MAX as usize;
        }
        runs.push(val);
        runs.push(count as u32);
    }
    out.u32_slice(&runs);
}

fn decode_rle_u32(input: &mut BinReader<'_>) -> Option<Vec<u32>> {
    let total = input.usize()?;
    let runs = input.vec_u32()?;
    if !runs.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(total);
    for pair in runs.chunks_exact(2) {
        let val = pair[0];
        let count = pair[1] as usize;
        if out.len().checked_add(count)? > total {
            return None;
        }
        let old = out.len();
        out.resize(old + count, val);
    }
    (out.len() == total).then_some(out)
}

fn encode_map_data(map: &MapData, out: &mut BinWriter) {
    out.u32(map.width);
    out.u32(map.height);
    encode_rle_u32(&map.province_ids, out);
    out.usize(map.definitions.len());
    for (&id, def) in &map.definitions {
        out.u32(id);
        out.u32(def.id);
        out.fixed(&def.rgb);
        out.u8(match def.kind {
            ProvinceKind::Land => 0,
            ProvinceKind::Sea => 1,
            ProvinceKind::Lake => 2,
        });
        out.u8(def.continent);
    }
    out.usize(map.country_colors.use_overlord_color.len());
    for (tag, &use_overlord) in &map.country_colors.use_overlord_color {
        out.bytes(tag);
        out.bool(use_overlord);
    }
}

fn decode_map_data(input: &mut BinReader<'_>) -> Option<MapData> {
    let width = input.u32()?;
    let height = input.u32()?;
    let province_ids = decode_rle_u32(input)?;
    let def_len = input.usize()?;
    let mut definitions = BTreeMap::new();
    for _ in 0..def_len {
        let key = input.u32()?;
        let id = input.u32()?;
        let rgb_slice = input.take(3)?;
        let rgb = [rgb_slice[0], rgb_slice[1], rgb_slice[2]];
        let kind = match input.u8()? {
            0 => ProvinceKind::Land,
            1 => ProvinceKind::Sea,
            2 => ProvinceKind::Lake,
            _ => return None,
        };
        let continent = input.u8()?;
        definitions.insert(key, ProvinceDefinition { id, rgb, kind, continent });
    }
    let color_len = input.usize()?;
    let mut use_overlord_color = BTreeMap::new();
    for _ in 0..color_len {
        let tag = input.vec_u8()?;
        let flag = input.bool()?;
        use_overlord_color.insert(tag, flag);
    }
    Some(MapData {
        width,
        height,
        province_ids,
        definitions,
        country_colors: CountryColors { use_overlord_color },
    })
}

fn encode_strategic_regions(regions: &StrategicRegions, out: &mut BinWriter) {
    out.usize(regions.regions.len());
    for (&id, region) in &regions.regions {
        out.u32(id);
        out.u32(region.id);
        out.str(&region.name_key);
        out.u32_slice(&region.provinces);
        match &region.naval_terrain {
            Some(name) => {
                out.bool(true);
                out.str(name);
            }
            None => out.bool(false),
        }
        out.bool(region.static_modifiers);
        out.usize(region.static_modifier_names.len());
        for name in &region.static_modifier_names {
            out.str(name);
        }
        out.usize(region.periods.len());
        for period in &region.periods {
            out.i32(period.start);
            out.i32(period.end);
            out.i64(period.minimum);
            out.i64(period.maximum);
        }
        match &region.periods_refused {
            Some(msg) => {
                out.bool(true);
                out.str(msg);
            }
            None => out.bool(false),
        }
    }
    out.usize(regions.notes.len());
    for note in &regions.notes {
        out.str(note);
    }
}

fn decode_strategic_regions(input: &mut BinReader<'_>) -> Option<StrategicRegions> {
    let count = input.usize()?;
    let mut regions = BTreeMap::new();
    for _ in 0..count {
        let key = input.u32()?;
        let id = input.u32()?;
        let name_key = input.string()?;
        let provinces = input.vec_u32()?;
        let naval_terrain = if input.bool()? {
            Some(input.string()?)
        } else {
            None
        };
        let static_modifiers = input.bool()?;
        let mod_len = input.usize()?;
        let mut static_modifier_names = Vec::with_capacity(mod_len);
        for _ in 0..mod_len {
            static_modifier_names.push(input.string()?);
        }
        let period_len = input.usize()?;
        let mut periods = Vec::with_capacity(period_len);
        for _ in 0..period_len {
            periods.push(weather_period::Period {
                start: input.i32()?,
                end: input.i32()?,
                minimum: input.i64()?,
                maximum: input.i64()?,
            });
        }
        let periods_refused = if input.bool()? {
            Some(input.string()?)
        } else {
            None
        };
        regions.insert(
            key,
            StrategicRegion {
                id,
                name_key,
                provinces,
                naval_terrain,
                static_modifiers,
                static_modifier_names,
                periods,
                periods_refused,
            },
        );
    }
    let note_len = input.usize()?;
    let mut notes = Vec::with_capacity(note_len);
    for _ in 0..note_len {
        notes.push(input.string()?);
    }
    Some(StrategicRegions { regions, notes })
}

fn encode_straits(straits: &[StraitVertex], out: &mut BinWriter) {
    out.usize(straits.len());
    for v in straits {
        out.f32(v.position[0]);
        out.f32(v.position[1]);
        out.f32(v.position[2]);
        out.f32(v.uv[0]);
        out.f32(v.uv[1]);
    }
}

fn decode_straits(input: &mut BinReader<'_>) -> Option<Vec<StraitVertex>> {
    let len = input.usize()?;
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(StraitVertex {
            position: [input.f32()?, input.f32()?, input.f32()?],
            uv: [input.f32()?, input.f32()?],
        });
    }
    Some(out)
}

fn encode_border_class(class: BorderClass) -> u8 {
    match class {
        BorderClass::Province => 0,
        BorderClass::State => 1,
        BorderClass::Country => 2,
        BorderClass::Impassable => 3,
        BorderClass::Sea => 4,
        BorderClass::SeaRegion => 5,
    }
}

fn decode_border_class(tag: u8) -> Option<BorderClass> {
    match tag {
        0 => Some(BorderClass::Province),
        1 => Some(BorderClass::State),
        2 => Some(BorderClass::Country),
        3 => Some(BorderClass::Impassable),
        4 => Some(BorderClass::Sea),
        5 => Some(BorderClass::SeaRegion),
        _ => None,
    }
}

fn encode_border_vertices(vertices: &[BorderVertex], out: &mut BinWriter) {
    out.usize(vertices.len());
    #[cfg(target_endian = "little")]
    {
        if std::mem::size_of::<BorderVertex>() == 16 {
            let bytes = unsafe {
                std::slice::from_raw_parts(
                    vertices.as_ptr().cast::<u8>(),
                    std::mem::size_of_val(vertices),
                )
            };
            out.fixed(bytes);
            return;
        }
    }
    for v in vertices {
        out.f32(v.position[0]);
        out.f32(v.position[1]);
        out.f32(v.position[2]);
        out.u16(v.uv[0] as u16);
        out.u16(v.uv[1] as u16);
    }
}

fn decode_border_vertices(input: &mut BinReader<'_>) -> Option<Vec<BorderVertex>> {
    let len = input.usize()?;
    #[cfg(target_endian = "little")]
    {
        if std::mem::size_of::<BorderVertex>() == 16 {
            let byte_len = len.checked_mul(16)?;
            let raw = input.take(byte_len)?;
            let mut out = vec![
                BorderVertex {
                    position: [0.0; 3],
                    uv: [0; 2],
                };
                len
            ];
            unsafe {
                std::ptr::copy_nonoverlapping(raw.as_ptr(), out.as_mut_ptr().cast::<u8>(), byte_len);
            }
            return Some(out);
        }
    }
    let mut out = Vec::with_capacity(len);
    for _ in 0..len {
        out.push(BorderVertex {
            position: [input.f32()?, input.f32()?, input.f32()?],
            uv: [input.u16()? as i16, input.u16()? as i16],
        });
    }
    Some(out)
}

fn encode_border_mesh(mesh: &BorderMesh, out: &mut BinWriter) {
    out.u8(encode_border_class(mesh.class));
    out.usize(mesh.chunks.len());
    for chunk in &mesh.chunks {
        encode_border_vertices(chunk, out);
    }
    out.usize(mesh.coarse_chunks.len());
    for chunk in &mesh.coarse_chunks {
        encode_border_vertices(chunk, out);
    }
    out.usize(mesh.draws.len());
    for draw in &mesh.draws {
        out.u32(draw.province_a);
        out.u32(draw.province_b);
        out.u32(draw.chunk);
        out.u32(draw.base_vertex);
        out.u32(draw.vertex_count);
        out.u32(draw.index_count);
        out.u32(draw.coarse_base_vertex);
        out.u32(draw.coarse_vertex_count);
    }
}

fn decode_border_mesh(input: &mut BinReader<'_>) -> Option<BorderMesh> {
    let class = decode_border_class(input.u8()?)?;
    let chunk_len = input.usize()?;
    let mut chunks = Vec::with_capacity(chunk_len);
    for _ in 0..chunk_len {
        chunks.push(decode_border_vertices(input)?);
    }
    let coarse_len = input.usize()?;
    let mut coarse_chunks = Vec::with_capacity(coarse_len);
    for _ in 0..coarse_len {
        coarse_chunks.push(decode_border_vertices(input)?);
    }
    let draw_len = input.usize()?;
    let mut draws = Vec::with_capacity(draw_len);
    for _ in 0..draw_len {
        draws.push(BorderDraw {
            province_a: input.u32()?,
            province_b: input.u32()?,
            chunk: input.u32()?,
            base_vertex: input.u32()?,
            vertex_count: input.u32()?,
            index_count: input.u32()?,
            coarse_base_vertex: input.u32()?,
            coarse_vertex_count: input.u32()?,
        });
    }
    Some(BorderMesh {
        class,
        chunks,
        coarse_chunks,
        draws,
    })
}

fn encode_border_meshes(meshes: &BorderMeshes, out: &mut BinWriter) {
    out.usize(meshes.meshes.len());
    for mesh in &meshes.meshes {
        encode_border_mesh(mesh, out);
    }
    encode_border_mesh(&meshes.hidden, out);
    out.u16_slice(&meshes.indices);
    out.u32_slice(&meshes.one_pixel_provinces);
}

fn decode_border_meshes(input: &mut BinReader<'_>) -> Option<BorderMeshes> {
    let len = input.usize()?;
    let mut meshes = Vec::with_capacity(len);
    for _ in 0..len {
        meshes.push(decode_border_mesh(input)?);
    }
    let hidden = decode_border_mesh(input)?;
    let indices = input.vec_u16()?;
    let one_pixel_provinces = input.vec_u32()?;
    Some(BorderMeshes {
        meshes,
        hidden,
        indices,
        one_pixel_provinces,
    })
}

fn encode_indexed_image(image: &content_reader_image::IndexedImage, out: &mut BinWriter) {
    out.u32(image.width);
    out.u32(image.height);
    out.bytes(&image.indices);
    for rgba in &image.palette {
        out.fixed(rgba);
    }
}

fn encode_bool_bits(bits: &[bool], out: &mut BinWriter) {
    out.usize(bits.len());
    let byte_len = bits.len().div_ceil(8);
    let mut packed = vec![0u8; byte_len];
    for (i, &bit) in bits.iter().enumerate() {
        if bit {
            packed[i >> 3] |= 1u8 << (i & 7);
        }
    }
    out.fixed(&packed);
}

fn decode_bool_bits_slice(len: usize, packed: &[u8]) -> Vec<bool> {
    let full_bytes = len / 8;
    let mut out = vec![false; len];
    for (byte_idx, &byte) in packed[..full_bytes].iter().enumerate() {
        if byte == 0 {
            continue;
        }
        let dst = &mut out[byte_idx * 8..byte_idx * 8 + 8];
        if byte == 0xff {
            dst.fill(true);
        } else {
            dst[0] = (byte & 0x01) != 0;
            dst[1] = (byte & 0x02) != 0;
            dst[2] = (byte & 0x04) != 0;
            dst[3] = (byte & 0x08) != 0;
            dst[4] = (byte & 0x10) != 0;
            dst[5] = (byte & 0x20) != 0;
            dst[6] = (byte & 0x40) != 0;
            dst[7] = (byte & 0x80) != 0;
        }
    }
    let rem_start = full_bytes * 8;
    if rem_start < len {
        let byte = packed[full_bytes];
        if byte != 0 {
            for bit in 0..(len - rem_start) {
                out[rem_start + bit] = (byte & (1u8 << bit)) != 0;
            }
        }
    }
    out
}

fn decode_indexed_image_slices<'a>(
    input: &mut BinReader<'a>,
) -> Option<(u32, u32, &'a [u8], &'a [u8])> {
    let width = input.u32()?;
    let height = input.u32()?;
    let indices = input.bytes()?;
    let raw_palette = input.take(256 * 4)?;
    Some((width, height, indices, raw_palette))
}

fn build_indexed_image(
    (width, height, indices, raw_palette): (u32, u32, &[u8], &[u8]),
) -> content_reader_image::IndexedImage {
    let mut palette = [[0u8; 4]; 256];
    for (slot, chunk) in palette.iter_mut().zip(raw_palette.chunks_exact(4)) {
        *slot = [chunk[0], chunk[1], chunk[2], chunk[3]];
    }
    content_reader_image::IndexedImage {
        width,
        height,
        indices: indices.to_vec().into(),
        palette,
    }
}

fn encode_rle_u8(values: &[u8], out: &mut BinWriter) {
    out.usize(values.len());
    let mut runs: Vec<(u32, u8)> = Vec::new();
    let mut i = 0;
    while i < values.len() {
        let v = values[i];
        let start = i;
        i += 1;
        while i < values.len() && values[i] == v && (i - start) < u32::MAX as usize {
            i += 1;
        }
        runs.push(((i - start) as u32, v));
    }
    out.usize(runs.len());
    for (count, value) in runs {
        out.u32(count);
        out.u8(value);
    }
}

fn decode_rle_u8(input: &mut BinReader<'_>) -> Option<Vec<u8>> {
    let total = input.usize()?;
    let run_count = input.usize()?;
    let mut out = vec![0u8; total];
    let mut pos = 0usize;
    for _ in 0..run_count {
        let count = input.u32()? as usize;
        let value = input.u8()?;
        let end = pos.checked_add(count)?;
        if end > total {
            return None;
        }
        out[pos..end].fill(value);
        pos = end;
    }
    (pos == total).then_some(out)
}

fn encode_indexed_image_rle(image: &content_reader_image::IndexedImage, out: &mut BinWriter) {
    out.u32(image.width);
    out.u32(image.height);
    encode_rle_u8(&image.indices, out);
    for rgba in &image.palette {
        out.fixed(rgba);
    }
}

fn decode_indexed_image_rle(
    input: &mut BinReader<'_>,
) -> Option<content_reader_image::IndexedImage> {
    let width = input.u32()?;
    let height = input.u32()?;
    let indices = decode_rle_u8(input)?;
    let raw_palette = input.take(256 * 4)?;
    let mut palette = [[0u8; 4]; 256];
    for (slot, chunk) in palette.iter_mut().zip(raw_palette.chunks_exact(4)) {
        *slot = [chunk[0], chunk[1], chunk[2], chunk[3]];
    }
    Some(content_reader_image::IndexedImage {
        width,
        height,
        indices: indices.into(),
        palette,
    })
}

fn encode_asset_bitmaps(
    bitmaps: &viewer_world::map_assets::AssetBitmaps,
    out: &mut BinWriter,
) {
    encode_indexed_image(&bitmaps.heightmap, out);
    encode_indexed_image_rle(&bitmaps.rivers, out);
    encode_indexed_image_rle(&bitmaps.trees, out);
    encode_bool_bits(&bitmaps.perm_snow, out);
    encode_bool_bits(&bitmaps.spawn_city, out);
    out.fixed(&bitmaps.atlas_of_palette);
    out.bytes(&bitmaps.terrain_ids);
    out.usize(bitmaps.warnings.len());
    for warning in &bitmaps.warnings {
        out.str(warning);
    }
}

fn decode_asset_bitmaps(
    input: &mut BinReader<'_>,
) -> Option<viewer_world::map_assets::AssetBitmaps> {
    let heightmap_raw = decode_indexed_image_slices(input)?;
    let rivers = decode_indexed_image_rle(input)?;
    let trees = decode_indexed_image_rle(input)?;
    let perm_len = input.usize()?;
    let perm_packed = input.take(perm_len.div_ceil(8))?;
    let city_len = input.usize()?;
    let city_packed = input.take(city_len.div_ceil(8))?;
    let mut atlas_of_palette = [0u8; 256];
    atlas_of_palette.copy_from_slice(input.take(256)?);
    let terrain_ids = input.vec_u8()?;
    let warn_len = input.usize()?;
    let mut warnings = Vec::with_capacity(warn_len);
    for _ in 0..warn_len {
        warnings.push(input.string()?);
    }
    Some(viewer_world::map_assets::AssetBitmaps {
        heightmap: build_indexed_image(heightmap_raw),
        rivers,
        trees,
        perm_snow: decode_bool_bits_slice(perm_len, perm_packed).into_boxed_slice(),
        spawn_city: std::sync::Arc::new(decode_bool_bits_slice(city_len, city_packed)),
        atlas_of_palette,
        terrain_ids: std::sync::Arc::new(terrain_ids),
        warnings,
    })
}

fn encode_gui_assets(assets: &viewer_native_gui::native_gui::Assets, out: &mut BinWriter) {
    for set in [&assets.sprites, &assets.fonts, &assets.textures] {
        out.usize(set.len());
        for entry in set {
            out.bytes(entry);
        }
    }
}

fn decode_gui_assets(input: &mut BinReader<'_>) -> Option<viewer_native_gui::native_gui::Assets> {
    let mut read_set = || -> Option<std::collections::BTreeSet<Vec<u8>>> {
        let len = input.usize()?;
        let mut set = std::collections::BTreeSet::new();
        for _ in 0..len {
            set.insert(input.vec_u8()?);
        }
        Some(set)
    };
    let sprites = read_set()?;
    let fonts = read_set()?;
    let textures = read_set()?;
    Some(viewer_native_gui::native_gui::Assets {
        sprites,
        fonts,
        textures,
    })
}

fn encode_province_bounds(bounds: &HashMap<u32, ProvinceBounds>, out: &mut BinWriter) {
    out.usize(bounds.len());
    for (&id, b) in bounds {
        out.u32(id);
        out.u32(b.min_x);
        out.u32(b.min_y);
        out.u32(b.max_x);
        out.u32(b.max_y);
    }
}

fn decode_province_bounds(input: &mut BinReader<'_>) -> Option<HashMap<u32, ProvinceBounds>> {
    let len = input.usize()?;
    let mut bounds = HashMap::with_capacity(len);
    for _ in 0..len {
        let id = input.u32()?;
        bounds.insert(
            id,
            ProvinceBounds {
                min_x: input.u32()?,
                min_y: input.u32()?,
                max_x: input.u32()?,
                max_y: input.u32()?,
            },
        );
    }
    Some(bounds)
}

#[cfg(test)]
mod tests {
    use super::*;
    use content_reader_image::IndexedImage;
    use std::sync::Arc;

    fn sample_map() -> MapData {
        let mut definitions = BTreeMap::new();
        definitions.insert(
            1,
            ProvinceDefinition {
                id: 1,
                rgb: [10, 20, 30],
                kind: ProvinceKind::Land,
                continent: 1,
            },
        );
        definitions.insert(
            2,
            ProvinceDefinition {
                id: 2,
                rgb: [40, 50, 60],
                kind: ProvinceKind::Sea,
                continent: 0,
            },
        );
        let mut use_overlord_color = BTreeMap::new();
        use_overlord_color.insert(b"SPR".to_vec(), true);
        MapData {
            width: 4,
            height: 2,
            province_ids: vec![1, 1, 2, 2, 1, 1, 2, 2],
            definitions,
            country_colors: CountryColors { use_overlord_color },
        }
    }

    #[test]
    fn map_regions_borders_and_geometry_round_trip() {
        let map = sample_map();
        let mut regions = BTreeMap::new();
        regions.insert(
            7,
            StrategicRegion {
                id: 7,
                name_key: "STRATEGICREGION_7".into(),
                provinces: vec![1, 2],
                naval_terrain: Some("ocean".into()),
                static_modifiers: true,
                static_modifier_names: vec!["rough_seas".into()],
                periods: vec![weather_period::Period {
                    start: 10,
                    end: 20,
                    minimum: -500_000,
                    maximum: 1_500_000,
                }],
                periods_refused: None,
            },
        );
        let regions = StrategicRegions {
            regions,
            notes: vec!["note".into()],
        };
        let mut w = BinWriter::new();
        encode_map_data(&map, &mut w);
        encode_strategic_regions(&regions, &mut w);
        let buf = w.into_bytes();
        let mut r = BinReader::new(&buf);
        let decoded_map = decode_map_data(&mut r).unwrap();
        let decoded_regions = decode_strategic_regions(&mut r).unwrap();
        assert!(r.is_empty());
        assert_eq!(decoded_map, map);
        assert_eq!(decoded_regions, regions);

        let geometry = ProvinceGeometry::build(&map);
        let mut gw = BinWriter::new();
        geometry.encode(&mut gw);
        let gbuf = gw.into_bytes();
        let mut gr = BinReader::new(&gbuf);
        let decoded_geom = ProvinceGeometry::decode(&mut gr).unwrap();
        assert!(gr.is_empty());
        assert_eq!(decoded_geom, geometry);

        let straits = vec![StraitVertex {
            position: [1.0, 2.0, 3.0],
            uv: [0.25, 0.75],
        }];
        let borders = BorderMeshes {
            meshes: vec![BorderMesh {
                class: BorderClass::Country,
                chunks: vec![vec![BorderVertex {
                    position: [4.0, 5.0, 6.0],
                    uv: [-12, 34],
                }]],
                coarse_chunks: vec![Vec::new()],
                draws: vec![BorderDraw {
                    province_a: 1,
                    province_b: 2,
                    chunk: 0,
                    base_vertex: 0,
                    vertex_count: 1,
                    index_count: 6,
                    coarse_base_vertex: 0,
                    coarse_vertex_count: 0,
                }],
            }],
            hidden: BorderMesh {
                class: BorderClass::Province,
                chunks: vec![Vec::new()],
                coarse_chunks: vec![Vec::new()],
                draws: Vec::new(),
            },
            indices: vec![0, 1, 2, 2, 1, 3],
            one_pixel_provinces: vec![99],
        };
        let mut bw = BinWriter::new();
        encode_straits(&straits, &mut bw);
        encode_border_meshes(&borders, &mut bw);
        let bbuf = bw.into_bytes();
        let mut br = BinReader::new(&bbuf);
        assert_eq!(decode_straits(&mut br).unwrap(), straits);
        assert_eq!(decode_border_meshes(&mut br).unwrap(), borders);
        assert!(br.is_empty());
    }

    #[test]
    fn asset_bitmaps_v5_round_trip_and_corruption_rebuild() {
        let mut hm_pal = [[0u8; 4]; 256];
        hm_pal[0] = [10, 20, 30, 255];
        let mut rv_pal = [[0u8; 4]; 256];
        rv_pal[0] = [0, 0, 255, 255];
        let mut tr_pal = [[0u8; 4]; 256];
        tr_pal[0] = [0, 128, 0, 255];
        let bitmaps = viewer_world::map_assets::AssetBitmaps {
            heightmap: IndexedImage {
                width: 4,
                height: 2,
                indices: vec![1, 2, 3, 4, 5, 6, 7, 8].into(),
                palette: hm_pal,
            },
            rivers: IndexedImage {
                width: 4,
                height: 2,
                indices: vec![255, 255, 255, 0, 1, 1, 255, 255].into(),
                palette: rv_pal,
            },
            trees: IndexedImage {
                width: 4,
                height: 2,
                indices: vec![0, 0, 3, 3, 3, 3, 0, 2].into(),
                palette: tr_pal,
            },
            perm_snow: vec![true, false, false, true, false, true, true, false].into_boxed_slice(),
            spawn_city: Arc::new(vec![false, true, false, false, true, false, false, true]),
            atlas_of_palette: std::array::from_fn(|i| (i % 16) as u8),
            terrain_ids: Arc::new(vec![0, 1, 2, 3, 4, 5, 6, 7]),
            warnings: vec!["mod-warning".into()],
        };
        let mut w = BinWriter::new();
        encode_asset_bitmaps(&bitmaps, &mut w);
        let bytes = w.into_bytes();
        let mut r = BinReader::new(&bytes);
        let decoded = decode_asset_bitmaps(&mut r).unwrap();
        assert!(r.is_empty());
        assert_eq!(decoded.heightmap.indices, bitmaps.heightmap.indices);
        assert_eq!(decoded.rivers.indices, bitmaps.rivers.indices);
        assert_eq!(decoded.trees.indices, bitmaps.trees.indices);
        assert_eq!(decoded.perm_snow, bitmaps.perm_snow);
        assert_eq!(decoded.spawn_city, bitmaps.spawn_city);
        assert_eq!(decoded.atlas_of_palette, bitmaps.atlas_of_palette);
        assert_eq!(decoded.terrain_ids, bitmaps.terrain_ids);
        assert_eq!(decoded.warnings, bitmaps.warnings);

        let dir = std::env::temp_dir().join(format!(
            "bp_derived_cache_test_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let mut h = KeyHasher::new();
        h.update_str("vanilla-vs-mod");
        let key_a = h.finish();
        let mut h2 = KeyHasher::new();
        h2.update_str("vanilla-vs-mod-2");
        let key_b = h2.finish();
        assert_ne!(key_a, key_b);

        let cache = MapCache {
            cache_dir: dir.clone(),
            recorded_key: key_a,
            full_key: key_b,
        };
        let mut builds = 0usize;
        let first = cache
            .asset_bitmaps(|| {
                builds += 1;
                Ok(viewer_world::map_assets::AssetBitmaps {
                    heightmap: bitmaps.heightmap.clone(),
                    rivers: bitmaps.rivers.clone(),
                    trees: bitmaps.trees.clone(),
                    perm_snow: bitmaps.perm_snow.clone(),
                    spawn_city: Arc::clone(&bitmaps.spawn_city),
                    atlas_of_palette: bitmaps.atlas_of_palette,
                    terrain_ids: Arc::clone(&bitmaps.terrain_ids),
                    warnings: bitmaps.warnings.clone(),
                })
            })
            .unwrap();
        assert_eq!(builds, 1);
        assert_eq!(first.terrain_ids, bitmaps.terrain_ids);
        disk_cache::flush_async();

        let second = cache
            .asset_bitmaps(|| {
                builds += 1;
                Err(io::Error::other("cache should have hit"))
            })
            .unwrap();
        assert_eq!(builds, 1);
        assert_eq!(second.terrain_ids, bitmaps.terrain_ids);

        let path = cache.path(key_a, "asset_bitmaps");
        let mut raw = std::fs::read(&path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        std::fs::write(&path, raw).unwrap();

        let third = cache
            .asset_bitmaps(|| {
                builds += 1;
                Ok(viewer_world::map_assets::AssetBitmaps {
                    heightmap: bitmaps.heightmap.clone(),
                    rivers: bitmaps.rivers.clone(),
                    trees: bitmaps.trees.clone(),
                    perm_snow: bitmaps.perm_snow.clone(),
                    spawn_city: Arc::clone(&bitmaps.spawn_city),
                    atlas_of_palette: bitmaps.atlas_of_palette,
                    terrain_ids: Arc::clone(&bitmaps.terrain_ids),
                    warnings: bitmaps.warnings.clone(),
                })
            })
            .unwrap();
        assert_eq!(builds, 2);
        assert_eq!(third.terrain_ids, bitmaps.terrain_ids);
        disk_cache::flush_async();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

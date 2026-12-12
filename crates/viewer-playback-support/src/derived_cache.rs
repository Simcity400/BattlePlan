use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
    sync::Arc,
};

use content_reader_image::{IndexedImage, native::Decode};
use content_reader_layers::{
    ResolvedLayers,
    disk_cache::{self, Digest, KeyHasher},
};
use content_reader_map::{
    map::{CountryColors, MapData, ProvinceDefinition},
    movement::MovementMap,
};
use content_reader_regions::regions::StrategicRegions;
use viewer_borders::{
    borders::{BorderClass, BorderDraw, BorderMesh, BorderMeshes, Vertex as BorderVertex},
    strait_shader::StraitVertex,
};
use viewer_gpu::province_geometry::ProvinceGeometry;
use viewer_map_text::{name_pass::ProvinceGraph, names::ProvinceBounds};

const NAMESPACE: &str = "derived";
const VERSION_MAP_REGIONS: u32 = 3;
const VERSION_BORDERS: u32 = 2;
const VERSION_GEOMETRY: u32 = 3;
const VERSION_MOVEMENT: u32 = 2;
const VERSION_NAMES: u32 = 2;
const VERSION_ASSET_BITMAPS: u32 = 8;
const VERSION_INTEL_CELLS: u32 = 2;
const VERSION_SNOW_CELLS: u32 = 3;
const VERSION_LOC_ASSETS: u32 = 2;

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

    pub fn dir(&self) -> Option<&Path> {
        (!self.cache_dir.as_os_str().is_empty()).then_some(self.cache_dir.as_path())
    }

    fn border_key(&self, border_width: f32) -> Digest {
        let mut h = KeyHasher::new();
        h.update_fixed(&self.full_key.0);
        h.update_u32(border_width.to_bits());
        h.finish()
    }

    pub fn map_and_regions(
        &self,
        build: impl FnOnce() -> io::Result<(MapData, StrategicRegions)>,
    ) -> io::Result<(MapData, StrategicRegions)> {
        disk_cache::load_or_build_bytes(
            self.dir(),
            NAMESPACE,
            "map_regions",
            VERSION_MAP_REGIONS,
            self.recorded_key,
            build,
            |(map, regions)| encode_map_and_regions(map, regions),
            decode_map_and_regions,
        )
    }

    pub fn borders_from_disk(&self, border_width: f32) -> io::Result<BorderMeshes> {
        let Some(dir) = self.dir() else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "no border cache directory"));
        };
        let key = self.border_key(border_width);
        let path = disk_cache::entry_path(dir, NAMESPACE, "borders");
        let payload = disk_cache::read_verified(&path, VERSION_BORDERS, key)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "border cache entry missing"))?;
        decode_borders(&payload)
            .map(|(_, meshes)| meshes)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "border cache entry corrupt"))
    }

    pub fn borders(
        &self,
        border_width: f32,
        build: impl FnOnce() -> io::Result<(Vec<StraitVertex>, BorderMeshes)>,
    ) -> io::Result<(Vec<StraitVertex>, BorderMeshes)> {
        let key = self.border_key(border_width);
        disk_cache::load_or_build_bytes(
            self.dir(),
            NAMESPACE,
            "borders",
            VERSION_BORDERS,
            key,
            build,
            |(straits, meshes)| encode_borders(straits, meshes),
            decode_borders,
        )
    }

    pub fn geometry(
        &self,
        build: impl FnOnce() -> io::Result<ProvinceGeometry>,
    ) -> io::Result<ProvinceGeometry> {
        disk_cache::load_or_build_serde(
            self.dir(),
            NAMESPACE,
            "geometry",
            VERSION_GEOMETRY,
            self.recorded_key,
            build,
        )
    }

    pub fn movement_map(
        &self,
        build: impl FnOnce() -> io::Result<MovementMap>,
    ) -> io::Result<MovementMap> {
        disk_cache::load_or_build_serde(
            self.dir(),
            NAMESPACE,
            "movement",
            VERSION_MOVEMENT,
            self.recorded_key,
            build,
        )
    }

    pub fn names_graph(
        &self,
        build: impl FnOnce() -> io::Result<(ProvinceGraph, HashMap<u32, ProvinceBounds>)>,
    ) -> io::Result<(ProvinceGraph, HashMap<u32, ProvinceBounds>)> {
        disk_cache::load_or_build_serde(
            self.dir(),
            NAMESPACE,
            "names",
            VERSION_NAMES,
            self.recorded_key,
            build,
        )
    }

    pub fn asset_bitmaps(
        &self,
        build: impl FnOnce() -> io::Result<viewer_world::map_assets::AssetBitmaps>,
    ) -> io::Result<viewer_world::map_assets::AssetBitmaps> {
        disk_cache::load_or_build_bytes(
            self.dir(),
            NAMESPACE,
            "asset_bitmaps",
            VERSION_ASSET_BITMAPS,
            self.recorded_key,
            build,
            encode_asset_bitmaps,
            decode_asset_bitmaps,
        )
    }

    pub fn intel_cells(
        &self,
        build: impl FnOnce() -> io::Result<viewer_gpu::textures::IntelCells>,
    ) -> io::Result<viewer_gpu::textures::IntelCells> {
        let comp = disk_cache::load_or_build_serde(
            self.dir(),
            NAMESPACE,
            "intel_cells",
            VERSION_INTEL_CELLS,
            self.recorded_key,
            || build().map(|c| (*c).clone()),
        )?;
        Ok(viewer_gpu::textures::IntelCells::from_composition(comp))
    }

    pub fn snow_cells(
        &self,
        build: impl FnOnce() -> io::Result<map_snow::SnowCells>,
    ) -> io::Result<map_snow::SnowCells> {
        if let Some(dir) = self.dir() {
            let path = disk_cache::entry_path(dir, NAMESPACE, "snow_cells");
            if let Some(payload) = disk_cache::read_verified(&path, VERSION_SNOW_CELLS, self.recorded_key)
                && let Some(comp) = map_snow::SnowComposition::decode_binary(&payload)
            {
                return Ok(map_snow::SnowCells::from_composition(comp));
            }
            let built = build()?;
            if let Some(encoded) = built.encode_binary() {
                let frame = disk_cache::encode_frame(VERSION_SNOW_CELLS, self.recorded_key, &encoded);
                disk_cache::write_async(path, frame);
            }
            return Ok(built);
        }
        build()
    }

    pub fn loc_assets(
        &self,
        build: impl FnOnce() -> io::Result<viewer_native_gui::native_gui::Assets>,
    ) -> io::Result<viewer_native_gui::native_gui::Assets> {
        let (sprites, fonts, textures) = disk_cache::load_or_build_serde(
            self.dir(),
            NAMESPACE,
            "loc_assets",
            VERSION_LOC_ASSETS,
            self.full_key,
            || {
                let assets = build()?;
                Ok((assets.sprites, assets.fonts, assets.textures))
            },
        )?;
        Ok(viewer_native_gui::native_gui::Assets {
            sprites,
            fonts,
            textures,
        })
    }
}

struct Cursor<'a>(&'a [u8]);

impl<'a> Cursor<'a> {
    fn u8(&mut self) -> Option<u8> {
        let (&b, rest) = self.0.split_first()?;
        self.0 = rest;
        Some(b)
    }

    fn u32(&mut self) -> Option<u32> {
        let (head, rest) = self.0.split_at_checked(4)?;
        self.0 = rest;
        Some(u32::from_le_bytes(head.try_into().ok()?))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        let len = self.u32()? as usize;
        let (head, rest) = self.0.split_at_checked(len)?;
        self.0 = rest;
        Some(head)
    }

    fn pod_vec<T: bytemuck::Pod>(&mut self) -> Option<Vec<T>> {
        let raw = self.bytes()?;
        let size = std::mem::size_of::<T>();
        if size == 0 || !raw.len().is_multiple_of(size) {
            return None;
        }
        let count = raw.len() / size;
        let mut out = vec![T::zeroed(); count];
        bytemuck::cast_slice_mut(&mut out).copy_from_slice(raw);
        Some(out)
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_bytes(out: &mut Vec<u8>, data: &[u8]) {
    push_u32(out, data.len() as u32);
    out.extend_from_slice(data);
}

fn encode_rle_u32(values: &[u32], out: &mut Vec<u8>) {
    push_u32(out, values.len() as u32);
    let runs_at = out.len();
    push_u32(out, 0);
    let mut runs = 0u32;
    let mut i = 0;
    while i < values.len() {
        let v = values[i];
        let mut len = 1u32;
        while i + (len as usize) < values.len()
            && values[i + (len as usize)] == v
            && len < u32::MAX
        {
            len += 1;
        }
        push_u32(out, v);
        push_u32(out, len);
        runs += 1;
        i += len as usize;
    }
    out[runs_at..runs_at + 4].copy_from_slice(&runs.to_le_bytes());
}

fn decode_rle_u32(cur: &mut Cursor<'_>) -> Option<Vec<u32>> {
    let total = cur.u32()? as usize;
    let runs = cur.u32()? as usize;
    let mut out = Vec::with_capacity(total);
    for _ in 0..runs {
        let v = cur.u32()?;
        let len = cur.u32()? as usize;
        if out.len().checked_add(len)? > total {
            return None;
        }
        out.resize(out.len() + len, v);
    }
    (out.len() == total).then_some(out)
}

fn encode_rle_u8(values: &[u8], out: &mut Vec<u8>) {
    push_u32(out, values.len() as u32);
    let runs_at = out.len();
    push_u32(out, 0);
    let mut runs = 0u32;
    let mut i = 0;
    while i < values.len() {
        let v = values[i];
        let mut len = 1usize;
        while i + len < values.len() && values[i + len] == v && len < 255 {
            len += 1;
        }
        out.push(v);
        out.push(len as u8);
        runs += 1;
        i += len;
    }
    out[runs_at..runs_at + 4].copy_from_slice(&runs.to_le_bytes());
}

fn decode_rle_u8(cur: &mut Cursor<'_>) -> Option<Vec<u8>> {
    let total = cur.u32()? as usize;
    let runs = cur.u32()? as usize;
    let mut out = Vec::with_capacity(total);
    for _ in 0..runs {
        let v = cur.u8()?;
        let len = cur.u8()? as usize;
        if out.len().checked_add(len)? > total {
            return None;
        }
        out.resize(out.len() + len, v);
    }
    (out.len() == total).then_some(out)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct MapRegionsMeta {
    width: u32,
    height: u32,
    definitions: BTreeMap<u32, ProvinceDefinition>,
    country_colors: CountryColors,
    regions: StrategicRegions,
}

fn encode_map_and_regions(map: &MapData, regions: &StrategicRegions) -> Vec<u8> {
    let meta = rmp_serde::to_vec(&(
        map.width,
        map.height,
        &map.definitions,
        &map.country_colors,
        regions,
    ))
    .unwrap_or_default();
    let mut out = Vec::with_capacity(meta.len() + 512 * 1024);
    push_bytes(&mut out, &meta);
    encode_rle_u32(&map.province_ids, &mut out);
    out
}

fn decode_map_and_regions(bytes: &[u8]) -> Option<(MapData, StrategicRegions)> {
    let mut cur = Cursor(bytes);
    let meta: MapRegionsMeta = rmp_serde::from_slice(cur.bytes()?).ok()?;
    let province_ids = decode_rle_u32(&mut cur)?;
    cur.is_empty().then_some((
        MapData {
            width: meta.width,
            height: meta.height,
            province_ids,
            definitions: meta.definitions,
            country_colors: meta.country_colors,
        },
        meta.regions,
    ))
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

fn encode_border_mesh(mesh: &BorderMesh, out: &mut Vec<u8>) {
    out.push(encode_border_class(mesh.class));
    mesh.with_vertices(|v| {
        push_u32(out, v.chunks.len() as u32);
        for chunk in &v.chunks {
            push_bytes(out, bytemuck::cast_slice(chunk));
        }
        push_u32(out, v.coarse_chunks.len() as u32);
        for chunk in &v.coarse_chunks {
            push_bytes(out, bytemuck::cast_slice(chunk));
        }
    });
    push_bytes(out, bytemuck::cast_slice(&mesh.draws));
}

fn decode_border_mesh(cur: &mut Cursor<'_>) -> Option<BorderMesh> {
    let class = decode_border_class(cur.u8()?)?;
    let chunk_count = cur.u32()? as usize;
    let mut chunks = Vec::with_capacity(chunk_count);
    for _ in 0..chunk_count {
        chunks.push(cur.pod_vec::<BorderVertex>()?);
    }
    let coarse_count = cur.u32()? as usize;
    let mut coarse_chunks = Vec::with_capacity(coarse_count);
    for _ in 0..coarse_count {
        coarse_chunks.push(cur.pod_vec::<BorderVertex>()?);
    }
    let draws = cur.pod_vec::<BorderDraw>()?;
    Some(BorderMesh::from_parts(class, chunks, coarse_chunks, draws))
}

fn encode_borders(straits: &[StraitVertex], meshes: &BorderMeshes) -> Vec<u8> {
    let mut out = Vec::with_capacity(4 * 1024 * 1024);
    push_bytes(&mut out, bytemuck::cast_slice(straits));
    push_u32(&mut out, meshes.meshes.len() as u32);
    for mesh in &meshes.meshes {
        encode_border_mesh(mesh, &mut out);
    }
    encode_border_mesh(&meshes.hidden, &mut out);
    push_bytes(&mut out, bytemuck::cast_slice(&meshes.indices));
    push_bytes(&mut out, bytemuck::cast_slice(&meshes.one_pixel_provinces));
    out
}

fn decode_borders(bytes: &[u8]) -> Option<(Vec<StraitVertex>, BorderMeshes)> {
    let mut cur = Cursor(bytes);
    let straits = cur.pod_vec::<StraitVertex>()?;
    let mesh_count = cur.u32()? as usize;
    let mut meshes = Vec::with_capacity(mesh_count);
    for _ in 0..mesh_count {
        meshes.push(decode_border_mesh(&mut cur)?);
    }
    let hidden = decode_border_mesh(&mut cur)?;
    let indices = cur.pod_vec::<u16>()?;
    let one_pixel_provinces = cur.pod_vec::<u32>()?;
    cur.is_empty().then_some((
        straits,
        BorderMeshes::from_parts(meshes, hidden, indices, one_pixel_provinces),
    ))
}

fn encode_indexed_raw(img: &IndexedImage, out: &mut Vec<u8>) {
    push_u32(out, img.width);
    push_u32(out, img.height);
    out.extend_from_slice(bytemuck::cast_slice(&img.palette));
    push_bytes(out, &img.indices);
}

fn decode_indexed_raw(cur: &mut Cursor<'_>) -> Option<IndexedImage> {
    let width = cur.u32()?;
    let height = cur.u32()?;
    let (pal_bytes, rest) = cur.0.split_at_checked(256 * 4)?;
    cur.0 = rest;
    let mut palette = [[0u8; 4]; 256];
    bytemuck::cast_slice_mut(&mut palette).copy_from_slice(pal_bytes);
    let indices = cur.bytes()?.to_vec().into();
    Some(IndexedImage {
        width,
        height,
        indices,
        palette,
    })
}

fn encode_indexed_rle(img: &IndexedImage, out: &mut Vec<u8>) {
    push_u32(out, img.width);
    push_u32(out, img.height);
    out.extend_from_slice(bytemuck::cast_slice(&img.palette));
    encode_rle_u8(&img.indices, out);
}

fn decode_indexed_rle(cur: &mut Cursor<'_>) -> Option<IndexedImage> {
    let width = cur.u32()?;
    let height = cur.u32()?;
    let (pal_bytes, rest) = cur.0.split_at_checked(256 * 4)?;
    cur.0 = rest;
    let mut palette = [[0u8; 4]; 256];
    bytemuck::cast_slice_mut(&mut palette).copy_from_slice(pal_bytes);
    let indices = decode_rle_u8(cur)?.into();
    Some(IndexedImage {
        width,
        height,
        indices,
        palette,
    })
}

fn encode_bool_bits(bits: &[bool], out: &mut Vec<u8>) {
    push_u32(out, bits.len() as u32);
    let packed_len = bits.len().div_ceil(8);
    let start = out.len();
    out.resize(start + packed_len, 0);
    for (i, &b) in bits.iter().enumerate() {
        if b {
            out[start + (i >> 3)] |= 1 << (i & 7);
        }
    }
}

fn decode_bool_bits(cur: &mut Cursor<'_>) -> Option<Vec<bool>> {
    let len = cur.u32()? as usize;
    let packed_len = len.div_ceil(8);
    let (packed, rest) = cur.0.split_at_checked(packed_len)?;
    cur.0 = rest;
    let mut out = vec![false; len];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = (packed[i >> 3] & (1 << (i & 7))) != 0;
    }
    Some(out)
}

fn encode_asset_bitmaps(bitmaps: &viewer_world::map_assets::AssetBitmaps) -> Vec<u8> {
    let mut out = Vec::with_capacity(bitmaps.heightmap.indices.len() + 2 * 1024 * 1024);
    encode_indexed_raw(&bitmaps.heightmap, &mut out);
    encode_indexed_rle(&bitmaps.rivers, &mut out);
    encode_indexed_rle(&bitmaps.trees, &mut out);
    encode_bool_bits(&bitmaps.perm_snow, &mut out);
    push_u32(&mut out, bitmaps.spawn_city.len() as u32);
    out.extend_from_slice(bitmaps.spawn_city.as_bytes());
    out.extend_from_slice(&bitmaps.atlas_of_palette);
    push_bytes(&mut out, &bitmaps.terrain_indices);
    let warnings = rmp_serde::to_vec(&bitmaps.warnings).unwrap_or_default();
    push_bytes(&mut out, &warnings);
    out
}

fn decode_asset_bitmaps(bytes: &[u8]) -> Option<viewer_world::map_assets::AssetBitmaps> {
    let mut cur = Cursor(bytes);
    let heightmap = Arc::new(decode_indexed_raw(&mut cur)?);
    let rivers = Arc::new(decode_indexed_rle(&mut cur)?);
    let trees = Arc::new(decode_indexed_rle(&mut cur)?);
    let perm_snow = Arc::<[bool]>::from(decode_bool_bits(&mut cur)?);
    let spawn_city_len = cur.u32()? as usize;
    let spawn_city_packed = spawn_city_len.div_ceil(8);
    let (spawn_city_bytes, rest) = cur.0.split_at_checked(spawn_city_packed)?;
    cur.0 = rest;
    let spawn_city = Arc::new(viewer_gpu::province_map::BitMask::from_packed(
        spawn_city_bytes.to_vec(),
        spawn_city_len,
    )?);
    let (atlas_slice, rest) = cur.0.split_at_checked(256)?;
    cur.0 = rest;
    let atlas_of_palette: [u8; 256] = atlas_slice.try_into().ok()?;
    let terrain_indices = cur.bytes()?.into();
    let warnings: Vec<String> = rmp_serde::from_slice(cur.bytes()?).ok()?;
    cur.is_empty().then_some(viewer_world::map_assets::AssetBitmaps {
        heightmap,
        rivers,
        trees,
        perm_snow,
        spawn_city,
        atlas_of_palette,
        terrain_indices,
        warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use content_reader_map::map::ProvinceKind;
    use content_reader_regions::regions::StrategicRegion;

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
        let encoded = encode_map_and_regions(&map, &regions);
        let (decoded_map, decoded_regions) = decode_map_and_regions(&encoded).unwrap();
        assert_eq!(decoded_map, map);
        assert_eq!(decoded_regions, regions);

        let geometry = ProvinceGeometry::build(&map);
        let gbuf = rmp_serde::to_vec(&geometry).unwrap();
        let decoded_geom: ProvinceGeometry = rmp_serde::from_slice(&gbuf).unwrap();
        assert_eq!(decoded_geom, geometry);

        let straits = vec![StraitVertex {
            position: [1.0, 2.0, 3.0],
            uv: [0.25, 0.75],
        }];
        let borders = BorderMeshes::from_parts(
            vec![BorderMesh::from_parts(
                BorderClass::Country,
                vec![vec![BorderVertex {
                    position: [4.0, 5.0, 6.0],
                    uv: [-12, 34],
                }]],
                vec![Vec::new()],
                vec![BorderDraw {
                    province_a: 1,
                    province_b: 2,
                    chunk: 0,
                    base_vertex: 0,
                    vertex_count: 1,
                    index_count: 6,
                    coarse_base_vertex: 0,
                    coarse_vertex_count: 0,
                }],
            )],
            BorderMesh::from_parts(
                BorderClass::Province,
                vec![Vec::new()],
                vec![Vec::new()],
                Vec::new(),
            ),
            vec![0, 1, 2, 2, 1, 3],
            vec![99],
        );
        let bbuf = encode_borders(&straits, &borders);
        let (decoded_straits, decoded_borders) = decode_borders(&bbuf).unwrap();
        assert_eq!(decoded_straits, straits);
        assert_eq!(decoded_borders, borders);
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
            heightmap: Arc::new(IndexedImage {
                width: 4,
                height: 2,
                indices: vec![1, 2, 3, 4, 5, 6, 7, 8].into(),
                palette: hm_pal,
            }),
            rivers: Arc::new(IndexedImage {
                width: 4,
                height: 2,
                indices: vec![255, 255, 255, 0, 1, 1, 255, 255].into(),
                palette: rv_pal,
            }),
            trees: Arc::new(IndexedImage {
                width: 4,
                height: 2,
                indices: vec![0, 0, 3, 3, 3, 3, 0, 2].into(),
                palette: tr_pal,
            }),
            perm_snow: Arc::from(vec![true, false, false, true, false, true, true, false]),
            spawn_city: Arc::new(viewer_gpu::province_map::BitMask::from_bools(&[
                false, true, false, false, true, false, false, true,
            ])),
            atlas_of_palette: std::array::from_fn(|i| (i % 16) as u8),
            terrain_indices: vec![0, 1, 2, 3, 4, 5, 6, 7].into(),
            warnings: vec!["mod-warning".into()],
        };
        let bytes = encode_asset_bitmaps(&bitmaps);
        let decoded = decode_asset_bitmaps(&bytes).unwrap();
        assert_eq!(decoded.heightmap.indices, bitmaps.heightmap.indices);
        assert_eq!(decoded.rivers.indices, bitmaps.rivers.indices);
        assert_eq!(decoded.trees.indices, bitmaps.trees.indices);
        assert_eq!(decoded.perm_snow, bitmaps.perm_snow);
        assert_eq!(decoded.spawn_city, bitmaps.spawn_city);
        assert_eq!(decoded.atlas_of_palette, bitmaps.atlas_of_palette);
        assert_eq!(decoded.terrain_indices, bitmaps.terrain_indices);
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
        let clone_bm = || viewer_world::map_assets::AssetBitmaps {
            heightmap: Arc::clone(&bitmaps.heightmap),
            rivers: Arc::clone(&bitmaps.rivers),
            trees: Arc::clone(&bitmaps.trees),
            perm_snow: Arc::clone(&bitmaps.perm_snow),
            spawn_city: Arc::clone(&bitmaps.spawn_city),
            atlas_of_palette: bitmaps.atlas_of_palette,
            terrain_indices: bitmaps.terrain_indices.clone(),
            warnings: bitmaps.warnings.clone(),
        };
        let mut builds = 0usize;
        let first = cache
            .asset_bitmaps(|| {
                builds += 1;
                Ok(clone_bm())
            })
            .unwrap();
        assert_eq!(builds, 1);
        assert_eq!(first.terrain_indices, bitmaps.terrain_indices);
        disk_cache::flush_async();

        let second = cache
            .asset_bitmaps(|| {
                builds += 1;
                Err(io::Error::other("cache should have hit"))
            })
            .unwrap();
        assert_eq!(builds, 1);
        assert_eq!(second.terrain_indices, bitmaps.terrain_indices);

        let path = disk_cache::entry_path(&dir, NAMESPACE, "asset_bitmaps");
        let mut raw = std::fs::read(&path).unwrap();
        let last = raw.len() - 1;
        raw[last] ^= 0xff;
        std::fs::write(&path, raw).unwrap();

        let third = cache
            .asset_bitmaps(|| {
                builds += 1;
                Ok(clone_bm())
            })
            .unwrap();
        assert_eq!(builds, 2);
        assert_eq!(third.terrain_indices, bitmaps.terrain_indices);
        disk_cache::flush_async();
        let _ = std::fs::remove_dir_all(&dir);
    }
}

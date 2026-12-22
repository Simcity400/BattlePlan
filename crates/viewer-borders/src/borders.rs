use std::{collections::BTreeMap, io};

use viewer_gpu::line_lod;

use viewer_gpu::province_map::{HeightField, ProvinceMap};

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) const WIDE_SMOOTHING_RADIUS: usize = 6;
pub(crate) const MAX_CHUNK_VERTICES: usize = 65536;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BorderClass {
    Province,
    State,
    Country,
    Impassable,
    Sea,
    SeaRegion,
}

impl BorderClass {
    pub const ALL: [BorderClass; 6] = [
        BorderClass::Province,
        BorderClass::State,
        BorderClass::Country,
        BorderClass::Impassable,
        BorderClass::Sea,
        BorderClass::SeaRegion,
    ];

    pub fn bucket(self) -> usize {
        match self {
            BorderClass::Province => 0,
            BorderClass::State => 1,
            BorderClass::Country => 2,
            BorderClass::Impassable => 3,
            BorderClass::Sea => 4,
            BorderClass::SeaRegion => 5,
        }
    }

    pub(crate) fn texture_name(self) -> &'static str {
        match self {
            BorderClass::Province => "province",
            BorderClass::State => "state",
            BorderClass::Country => "country",
            BorderClass::Impassable => "impassable",
            BorderClass::Sea => "sea",
            BorderClass::SeaRegion => "sea_region",
        }
    }
}

pub(crate) fn class_alpha(
    class: BorderClass,
    camera_height: f32,
    fades: [[f32; 2]; 2],
    province_borders: bool,
) -> f32 {
    match class {
        BorderClass::Province if !province_borders => 0.0,
        BorderClass::Province => fade(camera_height, fades[0][0], fades[0][1]),
        BorderClass::State => fade(camera_height, fades[1][0], fades[1][1]),
        _ => 1.0,
    }
}

fn fade(height: f32, near: f32, far: f32) -> f32 {
    if height.is_nan() || height <= near {
        return 1.0;
    }
    if height >= far {
        return 0.0;
    }
    1.0 - (height - near) / (far - near)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Polyline {
    pub province_a: u32,
    pub province_b: u32,
    pub class: BorderClass,
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
    pub wide: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Trace {
    pub polylines: Vec<Polyline>,
    pub hidden: Vec<Polyline>,
    pub one_pixel_provinces: Vec<u32>,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub uv: [i16; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct BorderDraw {
    pub province_a: u32,
    pub province_b: u32,
    pub chunk: u32,
    pub base_vertex: u32,
    pub vertex_count: u32,
    pub index_count: u32,
    pub coarse_base_vertex: u32,
    pub coarse_vertex_count: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BorderMeshVertices {
    pub chunks: Vec<Vec<Vertex>>,
    pub coarse_chunks: Vec<Vec<Vertex>>,
}

pub struct BorderMesh {
    pub class: BorderClass,
    chunk_count: usize,
    vertices: std::sync::Mutex<BorderMeshVertices>,
    pub draws: Vec<BorderDraw>,
}

impl Clone for BorderMesh {
    fn clone(&self) -> Self {
        let vertices = self.vertices.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Self {
            class: self.class,
            chunk_count: self.chunk_count,
            vertices: std::sync::Mutex::new(vertices),
            draws: self.draws.clone(),
        }
    }
}

impl std::fmt::Debug for BorderMesh {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BorderMesh")
            .field("class", &self.class)
            .field("chunk_count", &self.chunk_count)
            .field("draws", &self.draws.len())
            .finish()
    }
}

impl PartialEq for BorderMesh {
    fn eq(&self, other: &Self) -> bool {
        self.class == other.class
            && self.chunk_count == other.chunk_count
            && self.draws == other.draws
            && *self.vertices.lock().unwrap_or_else(|e| e.into_inner())
                == *other.vertices.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl BorderMesh {
    fn new(class: BorderClass) -> Self {
        Self::from_parts(class, vec![Vec::new()], vec![Vec::new()], Vec::new())
    }

    pub fn from_parts(
        class: BorderClass,
        chunks: Vec<Vec<Vertex>>,
        coarse_chunks: Vec<Vec<Vertex>>,
        draws: Vec<BorderDraw>,
    ) -> Self {
        let chunk_count = chunks.len();
        Self {
            class,
            chunk_count,
            vertices: std::sync::Mutex::new(BorderMeshVertices { chunks, coarse_chunks }),
            draws,
        }
    }

    pub fn chunk_count(&self) -> usize {
        self.chunk_count
    }

    pub fn with_vertices<R>(&self, f: impl FnOnce(&BorderMeshVertices) -> R) -> R {
        let guard = self.vertices.lock().unwrap_or_else(|e| e.into_inner());
        f(&guard)
    }

    pub fn release_vertices(&self) {
        let mut guard = self.vertices.lock().unwrap_or_else(|e| e.into_inner());
        guard.chunks = Vec::new();
        guard.coarse_chunks = Vec::new();
    }

    pub(crate) fn vertices_released(&self) -> bool {
        self.chunk_count > 0 && self.with_vertices(|v| v.chunks.is_empty())
    }

    pub fn vertex_count(&self) -> usize {
        self.with_vertices(|v| v.chunks.iter().map(Vec::len).sum())
    }
}

type BorderReload = std::sync::Arc<dyn Fn() -> io::Result<BorderMeshes> + Send + Sync>;

pub struct BorderMeshes {
    pub meshes: Vec<BorderMesh>,
    pub hidden: BorderMesh,
    pub indices: Vec<u16>,
    pub one_pixel_provinces: Vec<u32>,
    reload: Option<BorderReload>,
}

impl Clone for BorderMeshes {
    fn clone(&self) -> Self {
        Self {
            meshes: self.meshes.clone(),
            hidden: self.hidden.clone(),
            indices: self.indices.clone(),
            one_pixel_provinces: self.one_pixel_provinces.clone(),
            reload: self.reload.clone(),
        }
    }
}

impl std::fmt::Debug for BorderMeshes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BorderMeshes")
            .field("meshes", &self.meshes)
            .field("hidden", &self.hidden)
            .field("indices", &self.indices.len())
            .field("one_pixel_provinces", &self.one_pixel_provinces.len())
            .finish()
    }
}

impl PartialEq for BorderMeshes {
    fn eq(&self, other: &Self) -> bool {
        self.meshes == other.meshes
            && self.hidden == other.hidden
            && self.indices == other.indices
            && self.one_pixel_provinces == other.one_pixel_provinces
    }
}

impl BorderMeshes {
    pub fn from_parts(
        meshes: Vec<BorderMesh>,
        hidden: BorderMesh,
        indices: Vec<u16>,
        one_pixel_provinces: Vec<u32>,
    ) -> Self {
        Self {
            meshes,
            hidden,
            indices,
            one_pixel_provinces,
            reload: None,
        }
    }

    pub fn with_reload(
        mut self,
        reload: impl Fn() -> io::Result<BorderMeshes> + Send + Sync + 'static,
    ) -> Self {
        self.reload = Some(std::sync::Arc::new(reload));
        self
    }

    pub fn mesh(&self, class: BorderClass) -> &BorderMesh {
        &self.meshes[class.bucket()]
    }

    pub fn release_vertices(&self) {
        if self.reload.is_none() {
            return;
        }
        for mesh in &self.meshes {
            mesh.release_vertices();
        }
        self.hidden.release_vertices();
    }

    pub(crate) fn vertices_released(&self) -> bool {
        self.meshes.iter().any(BorderMesh::vertices_released) || self.hidden.vertices_released()
    }

    pub(crate) fn reload_if_released(&self) -> io::Result<Option<BorderMeshes>> {
        if !self.vertices_released() {
            return Ok(None);
        }
        let Some(reload) = &self.reload else {
            return Err(invalid("border vertices were released without a reload source"));
        };
        reload().map(Some)
    }
}

pub fn trace(
    map: &ProvinceMap,
    classify: &dyn Fn(u32, u32) -> Option<BorderClass>,
    water: &dyn Fn(u32) -> bool,
) -> io::Result<Trace> {
    map.validate()?;
    let components = BoundaryComponents::new(map);
    let mut done = vec![false; components.regions.len() + 1];
    let mut polylines = Vec::new();
    let offsets = [[-1, 0], [0, -1], [1, 0], [0, 1]];
    let width = map.width as i32;
    let height = map.height as i32;
    let index = |x: i32, z: i32| ((height - 1 - z) * width + x) as usize;
    let inside = |x: i32, z: i32| x >= 0 && x < width && z >= 0 && z < height;
    for run in &components.runs {
        let (component, z) = (run.component, run.z as i32);
        if done[component as usize] {
            continue;
        }
        for x in run.start as i32..run.end as i32 {
            let Some(start_direction) = [1, 2, 3, 0].into_iter().find(|&d| {
                let [dx, dz] = offsets[d];
                inside(x + dx, z + dz) && components.components[index(x + dx, z + dz)] != component
            }) else {
                continue;
            };
            done[component as usize] = true;
            let province = map.ids[index(x, z)];
            let mut runs: Vec<(u32, Vec<[f32; 2]>)> = Vec::new();
            let mut active = false;
            let mut starts_emitting = false;
            let mut starts_at_junction = false;
            let mut first_step = true;
            let mut position = [x, z];
            let mut direction = start_direction;
            loop {
                let [px, pz] = position;
                let [dx, dz] = offsets[direction];
                let [tx, tz] = [-dz, dx];
                let nx = (px + dx).rem_euclid(width);
                let nz = pz + dz;
                if nz >= 0 && nz < height && components.components[index(nx, nz)] <= component {
                    let other = map.ids[index(nx, nz)];
                    if !active || runs.last().unwrap().0 != other {
                        runs.push((other, Vec::new()));
                    }
                    active = true;
                    if first_step {
                        starts_emitting = true;
                    }
                    let mut midpoint = [px as f32 + dx as f32 * 0.5, pz as f32 + dz as f32 * 0.5];
                    if midpoint[0] < 0.0 {
                        midpoint[0] += width as f32;
                    }
                    let points = &mut runs.last_mut().unwrap().1;
                    for (sign, is_before) in [(-1.0, true), (1.0, false)] {
                        let corner = [
                            midpoint[0] + sign * tx as f32 * 0.5,
                            midpoint[1] + sign * tz as f32 * 0.5,
                        ];
                        let cx = (corner[0] + 0.5) as u32;
                        let cy = (height as f32 - 0.5 - corner[1]) as u32;
                        if components.is_junction([cx, cy]) {
                            points.push(corner);
                            if first_step && is_before {
                                starts_at_junction = true;
                            }
                        }
                        if is_before {
                            points.push(midpoint);
                        }
                    }
                } else {
                    active = false;
                }
                first_step = false;
                let diagonal = [px + dx + tx, pz + dz + tz];
                let tangent = [px + tx, pz + tz];
                if inside(diagonal[0], diagonal[1])
                    && components.components[index(diagonal[0], diagonal[1])] == component
                {
                    position = diagonal;
                    direction = (direction + 3) % 4;
                } else if inside(tangent[0], tangent[1])
                    && components.components[index(tangent[0], tangent[1])] == component
                {
                    position = tangent;
                } else {
                    direction = (direction + 1) % 4;
                }
                if position == [x, z] && direction == start_direction {
                    break;
                }
            }
            if starts_emitting
                && !starts_at_junction
                && active
                && !runs.is_empty()
                && runs[0].0 == runs.last().unwrap().0
            {
                if runs.len() == 1 {
                    let points = &mut runs[0].1;
                    if points.first() != points.last() {
                        points.push(points[0]);
                    }
                } else {
                    let mut last = runs.pop().unwrap();
                    last.1.extend(std::mem::take(&mut runs[0].1));
                    runs[0] = last;
                }
            }
            for (other, points) in runs {
                if other == province {
                    continue;
                }
                let class = classify(province.min(other), province.max(other));
                let closed = points.first() == points.last();
                polylines.push((
                    (province, other),
                    class.is_none(),
                    Polyline {
                        province_a: province.min(other),
                        province_b: province.max(other),
                        class: class.unwrap_or(BorderClass::Province),
                        points,
                        closed,
                        wide: water(province) && water(other),
                    },
                ));
            }
            break;
        }
    }
    polylines.reverse();
    polylines.sort_by_key(|(key, _, _)| *key);
    let mut hidden = Vec::new();
    let polylines = polylines
        .into_iter()
        .filter_map(|(_, unclassified, line)| {
            if unclassified {
                hidden.push(line);
                None
            } else {
                Some(line)
            }
        })
        .collect();
    Ok(Trace {
        polylines,
        hidden,
        one_pixel_provinces: components.one_pixel_provinces(),
    })
}

pub fn smooth(points: &[[f32; 2]], wide: bool) -> Vec<[f32; 2]> {
    let count = points.len();
    if count < 3 {
        return points.to_vec();
    }
    let mut source = points.to_vec();
    for pass in 0..2 {
        if pass == 1 && !wide {
            break;
        }
        let mut out = source.clone();
        for (index, point) in out.iter_mut().enumerate().take(count - 1).skip(1) {
            let radius = if wide {
                index.min(count - 1 - index).min(WIDE_SMOOTHING_RADIUS)
            } else {
                1
            };
            let window = &source[index - radius..=index + radius];
            let mut sum = [0.0_f32; 2];
            for tap in window {
                sum[0] += tap[0];
                sum[1] += tap[1];
            }
            let taps = window.len() as f32;
            *point = [sum[0] / taps, sum[1] / taps];
        }
        source = out;
    }
    source
}

fn extend(points: &[[f32; 2]], index: isize, closed: bool) -> [f32; 2] {
    let count = points.len() as isize;
    if closed {
        return points[index.rem_euclid(count) as usize];
    }
    if index < 0 {
        let [first, second] = [points[0], points[1]];
        let steps = (-index) as f32;
        return [
            first[0] + (first[0] - second[0]) * steps,
            first[1] + (first[1] - second[1]) * steps,
        ];
    }
    if index >= count {
        let last = points[count as usize - 1];
        let before = points[count as usize - 2];
        let steps = (index - count + 1) as f32;
        return [
            last[0] + (last[0] - before[0]) * steps,
            last[1] + (last[1] - before[1]) * steps,
        ];
    }
    points[index as usize]
}

pub fn build(
    map: &ProvinceMap,
    classify: &dyn Fn(u32, u32) -> Option<BorderClass>,
    water: &dyn Fn(u32) -> bool,
    heights: &HeightField,
    width: f32,
) -> io::Result<BorderMeshes> {
    build_with_limit(map, classify, water, heights, width, MAX_CHUNK_VERTICES)
}

fn build_with_limit(
    map: &ProvinceMap,
    classify: &dyn Fn(u32, u32) -> Option<BorderClass>,
    water: &dyn Fn(u32) -> bool,
    heights: &HeightField,
    width: f32,
    limit: usize,
) -> io::Result<BorderMeshes> {
    heights.validate()?;
    if heights.width != map.width || heights.height != map.height {
        return Err(invalid(format!(
            "height field is {} x {} but the province map is {} x {}",
            heights.width, heights.height, map.width, map.height
        )));
    }
    if limit < 4 {
        return Err(invalid("a border chunk must hold at least two points"));
    }
    let traced = trace(map, classify, water)?;
    let prepare_all = |polylines: &[Polyline]| -> Vec<Vec<PreparedRun>> {
        if polylines.len() < 32 {
            return polylines
                .iter()
                .map(|polyline| prepare_polyline(polyline, heights, width, limit))
                .collect();
        }
        let threads = std::thread::available_parallelism()
            .map_or(1, usize::from)
            .min(12)
            .min(polylines.len());
        let chunk_size = polylines.len().div_ceil(threads);
        std::thread::scope(|scope| {
            let mut handles = Vec::new();
            for chunk in polylines.chunks(chunk_size) {
                handles.push(scope.spawn(move || {
                    chunk
                        .iter()
                        .map(|polyline| prepare_polyline(polyline, heights, width, limit))
                        .collect::<Vec<_>>()
                }));
            }
            handles
                .into_iter()
                .flat_map(|handle| handle.join().expect("border polyline worker panicked"))
                .collect()
        })
    };
    let prepared_visible = prepare_all(&traced.polylines);
    let prepared_hidden = prepare_all(&traced.hidden);
    let mut meshes: Vec<BorderMesh> = BorderClass::ALL.iter().map(|&class| BorderMesh::new(class)).collect();
    let mut longest_run = 0_usize;
    for (polyline, runs) in traced.polylines.iter().zip(prepared_visible) {
        if runs.is_empty() {
            continue;
        }
        append_prepared(
            polyline,
            runs,
            limit,
            &mut meshes[polyline.class.bucket()],
            &mut longest_run,
        );
    }
    let mut hidden = BorderMesh::new(BorderClass::Province);
    for (polyline, runs) in traced.hidden.iter().zip(prepared_hidden) {
        if runs.is_empty() {
            continue;
        }
        append_prepared(polyline, runs, limit, &mut hidden, &mut longest_run);
    }
    let mut indices = Vec::with_capacity(longest_run.saturating_sub(1) * 6);
    for segment in 0..longest_run.saturating_sub(1) {
        let base = (segment * 2) as u16;
        indices.extend_from_slice(&[base, base + 2, base + 1, base + 2, base + 3, base + 1]);
    }
    Ok(BorderMeshes::from_parts(
        meshes,
        hidden,
        indices,
        traced.one_pixel_provinces,
    ))
}

struct PreparedRun {
    take: usize,
    fine: Vec<Vertex>,
    coarse: Vec<Vertex>,
}

fn prepare_polyline(
    polyline: &Polyline,
    heights: &HeightField,
    width: f32,
    limit: usize,
) -> Vec<PreparedRun> {
    let strip = smooth(&polyline.points, polyline.wide);
    if strip.len() < 2 {
        return Vec::new();
    }
    let closed = polyline.closed;
    let total = strip.len();
    let run_points = limit / 2;
    let mut runs = Vec::new();
    let mut start = 0_usize;
    while start + 1 < total {
        let take = (total - start).min(run_points);
        runs.push((start, take));
        if start + take == total {
            break;
        }
        start += take - 1;
    }
    let kept = coarse_points(&strip, closed, heights, &runs);
    let coarse: Vec<[f32; 2]> = kept.iter().map(|&index| strip[index]).collect();
    let mut first_kept = 0_usize;
    let mut out = Vec::with_capacity(runs.len());
    for (start, take) in runs {
        let mut fine = Vec::with_capacity(take * 2);
        for index in start..start + take {
            rails(&strip, index, index, closed, heights, width, &mut fine);
        }
        let last_kept = first_kept
            + kept[first_kept..]
                .iter()
                .position(|&index| index == start + take - 1)
                .expect("run ends are kept");
        let mut coarse_verts = Vec::with_capacity((last_kept - first_kept + 1) * 2);
        for at_coarse in first_kept..=last_kept {
            rails(&coarse, at_coarse, kept[at_coarse], closed, heights, width, &mut coarse_verts);
        }
        out.push(PreparedRun {
            take,
            fine,
            coarse: coarse_verts,
        });
        first_kept = last_kept;
    }
    out
}

fn append_prepared(
    polyline: &Polyline,
    runs: Vec<PreparedRun>,
    limit: usize,
    mesh: &mut BorderMesh,
    longest_run: &mut usize,
) {
    let mut vertices = mesh.vertices.lock().unwrap_or_else(|e| e.into_inner());
    for run in runs {
        let chunk = vertices.chunks.last().map(Vec::len).unwrap_or(0);
        if (chunk + run.fine.len() > limit && chunk > 0) || vertices.chunks.is_empty() {
            vertices.chunks.push(Vec::new());
        }
        let count = vertices.chunks.len();
        vertices.coarse_chunks.resize_with(count, Vec::new);
        let at = vertices.chunks.len() - 1;
        let base_vertex = vertices.chunks[at].len() as u32;
        vertices.chunks[at].extend_from_slice(&run.fine);
        let coarse_base_vertex = vertices.coarse_chunks[at].len() as u32;
        let coarse_vertex_count = run.coarse.len() as u32;
        vertices.coarse_chunks[at].extend_from_slice(&run.coarse);
        mesh.draws.push(BorderDraw {
            province_a: polyline.province_a,
            province_b: polyline.province_b,
            chunk: at as u32,
            base_vertex,
            vertex_count: run.fine.len() as u32,
            index_count: ((run.take - 1) * 6) as u32,
            coarse_base_vertex,
            coarse_vertex_count,
        });
        *longest_run = (*longest_run).max(run.take);
    }
    mesh.chunk_count = vertices.chunks.len();
}

fn rails(
    points: &[[f32; 2]],
    index: usize,
    counter: usize,
    closed: bool,
    heights: &HeightField,
    width: f32,
    out: &mut Vec<Vertex>,
) {
    let point = points[index];
    let previous = neighbour(points, index as isize - 1, closed);
    let next = neighbour(points, index as isize + 1, closed);
    let direction = [next[0] - previous[0], next[1] - previous[1]];
    let length = (direction[0] * direction[0] + direction[1] * direction[1]).sqrt();
    let rail_offset = if length > 0.0 {
        [
            (width * 0.5 * direction[1]) / length,
            (width * 0.5 * -direction[0]) / length,
        ]
    } else {
        [0.0, 0.0]
    };
    let counter = counter as i16;
    for (side, sign) in [(0_i16, 1.0_f32), (1, -1.0)] {
        let x = point[0] + rail_offset[0] * sign;
        let z = point[1] + rail_offset[1] * sign;
        out.push(Vertex {
            position: [x, heights.border_height_at_world(x, z), z],
            uv: [side, counter],
        });
    }
}

fn coarse_points(
    strip: &[[f32; 2]],
    closed: bool,
    heights: &HeightField,
    runs: &[(usize, usize)],
) -> Vec<usize> {
    let height: Vec<f32> = strip
        .iter()
        .map(|point| heights.border_height_at_world(point[0], point[1]))
        .collect();
    let mut anchors: Vec<usize> = runs.iter().map(|&(start, take)| start + take - 1).collect();
    if closed {
        let last = strip.len().saturating_sub(1);
        anchors.extend([last / 3, last * 2 / 3]);
    }
    line_lod::simplify(strip.len(), &anchors, |a, b, index| {
        let (off, t) = line_lod::offset(strip[a], strip[b], strip[index]);
        let rise = height[index] - line_lod::lerp(height[a], height[b], t);
        (off / line_lod::TOLERANCE).max(rise.abs() / line_lod::HEIGHT_TOLERANCE)
    })
}

fn neighbour(strip: &[[f32; 2]], index: isize, closed: bool) -> [f32; 2] {
    let count = strip.len() as isize;
    if closed && count >= 3 {
        if index < 0 {
            return strip[(count - 2) as usize];
        }
        if index >= count {
            return strip[1];
        }
        return strip[index as usize];
    }
    extend(strip, index, false)
}

struct Run {
    z: u32,
    start: u32,
    end: u32,
    component: u32,
}

struct Region {
    province: u32,
    pixels: u64,
}

struct BoundaryComponents {
    components: Vec<u32>,
    runs: Vec<Run>,
    regions: Vec<Region>,
    width: usize,
    height: usize,
}

impl BoundaryComponents {
    fn new(map: &ProvinceMap) -> Self {
        let (width, height) = (map.width as usize, map.height as usize);
        let province = |run: &Run| map.ids[(height - 1 - run.z as usize) * width + run.start as usize];
        let mut runs: Vec<Run> = Vec::new();
        let mut parents: Vec<u32> = Vec::new();
        let mut below = 0..0;
        for z in 0..height {
            let first = runs.len();
            let mut under = below.clone();
            for (span, id) in map.row_runs(height - 1 - z) {
                let at = runs.len() as u32;
                parents.push(at);
                while under.start < under.end && runs[under.start].end as usize <= span.start {
                    under.start += 1;
                }
                for other in under.clone() {
                    if runs[other].start as usize >= span.end {
                        break;
                    }
                    if province(&runs[other]) == id {
                        join(&mut parents, at, other as u32);
                    }
                }
                runs.push(Run { z: z as u32, start: span.start as u32, end: span.end as u32, component: 0 });
            }
            below = first..runs.len();
        }
        let mut components = vec![0; width * height];
        let mut regions: Vec<Region> = Vec::new();
        for at in 0..runs.len() {
            let root = root_of(&mut parents, at as u32) as usize;
            let (z, start, end) = (runs[at].z as usize, runs[at].start as usize, runs[at].end as usize);
            if root == at {
                regions.push(Region { province: province(&runs[at]), pixels: 0 });
                runs[at].component = regions.len() as u32;
            } else {
                runs[at].component = runs[root].component;
            }
            let component = runs[at].component;
            regions[component as usize - 1].pixels += (end - start) as u64;
            let line = (height - 1 - z) * width;
            components[line + start..line + end].fill(component);
        }
        Self { components, runs, regions, width, height }
    }

    fn one_pixel_provinces(&self) -> Vec<u32> {
        let mut pixels: BTreeMap<u32, u64> = BTreeMap::new();
        for region in &self.regions {
            *pixels.entry(region.province).or_default() += region.pixels;
        }
        pixels.into_iter().filter(|&(_, count)| count == 1).map(|(id, _)| id).collect()
    }

    fn is_junction(&self, corner: [u32; 2]) -> bool {
        let [x, y] = [corner[0] as usize, corner[1] as usize];
        let left = (x + self.width - 1) % self.width;
        let right = x % self.width;
        let top = y.saturating_sub(1).min(self.height - 1);
        let bottom = y.min(self.height - 1);
        let at = |row: usize, column: usize| self.components[row * self.width + column];
        let block = [
            at(top, left),
            at(top, right),
            at(bottom, left),
            at(bottom, right),
        ];
        let mut distinct = 0_usize;
        for index in 0..4 {
            if !block[..index].contains(&block[index]) {
                distinct += 1;
            }
        }
        distinct > 2
    }
}

fn root_of(parents: &mut [u32], mut at: u32) -> u32 {
    while parents[at as usize] != at {
        parents[at as usize] = parents[parents[at as usize] as usize];
        at = parents[at as usize];
    }
    at
}

fn join(parents: &mut [u32], a: u32, b: u32) {
    let (a, b) = (root_of(parents, a), root_of(parents, b));
    parents[a.max(b) as usize] = a.min(b);
}


#[path = "province_graph/terrain_cost.rs"]
mod terrain_cost;

use std::{
    collections::{BTreeMap, HashMap},
    io,
    sync::Arc,
};

pub use crate::adjacencies::{IMPASSABLE, SEA_CROSSING};
use content_reader_layers::{ResolvedLayers, content::normalize_relative};
use crate::{adjacencies::{self, Adjacency}, adjacency_rules::AdjacencyRule, movement::geometry, province_geometry::{EngineMap, ProvinceGeometry, engine_map}};
use content_reader_parser::fields::invalid;
use content_reader_script::key_names::KeyNamesSource;
use terrain_cost::TerrainCosts;

#[derive(Clone, Debug, Default)]
pub struct ProvinceGraph {
    pub edges: BTreeMap<u32, Vec<(u32, Option<i64>)>>,
    pub unavailable: BTreeMap<(u32, u32), String>,
    pub crossings: BTreeMap<(u32, u32), Crossing>,
    pub rules: Vec<AdjacencyRule>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Crossing {
    pub kind: u8,
    pub through: i32,
    pub rule: Option<String>,
}

impl ProvinceGraph {
    pub fn read(layers: &ResolvedLayers, names: KeyNamesSource<'_, ResolvedLayers>) -> io::Result<(Self, ProvinceGeometry)> {
        Self::read_shared(layers, names).map(|(graph, geometry)| (graph, geometry.as_ref().clone()))
    }

    pub fn read_shared(layers: &ResolvedLayers, names: KeyNamesSource<'_, ResolvedLayers>) -> io::Result<(Self, Arc<ProvinceGeometry>)> {
        let mut hasher = content_reader_layers::disk_cache::KeyHasher::new();
        hasher.update_str("province_graph/v1");
        hasher.update_fixed(&layers.context_digest());
        let key = hasher.finish();
        let files = crate::terrain::read_default_map(layers)?;
        let rules = crate::adjacency_rules::read_map(layers, &files, names)?;
        #[derive(serde::Serialize, serde::Deserialize)]
        struct CachedGraph {
            edges: BTreeMap<u32, Vec<(u32, Option<i64>)>>,
            unavailable: BTreeMap<(u32, u32), String>,
            crossings: BTreeMap<(u32, u32), Crossing>,
            geometry: ProvinceGeometry,
        }
        let cached: CachedGraph = layers.cached_serde(
            "map",
            "province_graph",
            1,
            key,
            |layers| {
                let map = engine_map(
                    &layers.read(&files.file("definitions")?)?,
                    &layers.read(&files.file("provinces")?)?,
                )?;
                let path = crate::adjacency_rules::map_file(&files, "adjacencies")?;
                let rows = adjacencies::parse(
                    &layers
                        .read(&path)
                        .map_err(|error| io::Error::new(error.kind(), format!("{path}: {error}")))?,
                )
                .map_err(|error| invalid(format!("{path}: {error}")))?;
                let geometry = ProvinceGeometry::from_map(&map);
                let terrain_path = normalize_relative(&files.file("terrain")?)?;
                let terrain_bytes = layers.read(&terrain_path)?;
                let terrain = TerrainCosts::read(layers, &terrain_path, &terrain_bytes)?;
                let mut graph = derive(&map, &rows, &terrain)?;
                graph.crossings = authored_crossings(&rows, &rules)
                    .map_err(|error| invalid(format!("{path}: {error}")))?;
                Ok(CachedGraph {
                    edges: graph.edges,
                    unavailable: graph.unavailable,
                    crossings: graph.crossings,
                    geometry,
                })
            },
        )?;
        let geometry = ProvinceGeometry::keep(layers, || Ok(cached.geometry))?;
        Ok((
            Self {
                edges: cached.edges,
                unavailable: cached.unavailable,
                crossings: cached.crossings,
                rules,
            },
            geometry,
        ))
    }

    pub fn crossing(&self, from: u32, to: u32) -> Option<&Crossing> {
        self.crossings.get(&(from, to))
    }

    pub fn unavailable_reason(&self, a: u32, b: u32) -> &str {
        self.unavailable
            .get(&(a.min(b), a.max(b)))
            .map_or("its terrain cost is unavailable", String::as_str)
    }

    pub fn neighbor_states(
        &self,
        members: &BTreeMap<u32, Vec<u32>>,
    ) -> io::Result<BTreeMap<u32, Vec<u32>>> {
        let mut state_of: HashMap<u32, u32> = HashMap::new();
        for (&state, provinces) in members {
            if state == 0 || state > i16::MAX as u32 {
                return Err(invalid(format!(
                    "state id {state} does not fit the engine's 16-bit province state table"
                )));
            }
            for &province in provinces {
                if !self.edges.contains_key(&province) {
                    return Err(invalid(format!(
                        "state {state} lists province {province}, which the map does not define"
                    )));
                }
                state_of.insert(province, state);
            }
        }
        Ok(members
            .iter()
            .map(|(&state, provinces)| {
                let mut neighbours = Vec::new();
                for province in provinces {
                    for (next, _) in &self.edges[province] {
                        if let Some(&other) = state_of.get(next)
                            && other != state
                            && !neighbours.contains(&other)
                        {
                            neighbours.push(other);
                        }
                    }
                }
                (state, neighbours)
            })
            .collect())
    }

    pub fn distance(&self, from: u32, to: u32) -> Option<i64> {
        match self.edges.get(&from)?.iter().find(|(id, _)| *id == to) {
            Some((_, distance)) => *distance,
            None => Some(100_000),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RaidPath {
    Naval,
    Land,
}

#[derive(Clone, Copy)]
struct Node {
    f: i64,
    g: i64,
}

pub fn raid_distance(
    graph: &ProvinceGraph,
    geometry: &ProvinceGeometry,
    from: u32,
    to: u32,
    path: RaidPath,
) -> Result<Option<i64>, String> {
    raid_search(graph, geometry, from, to, path, None)
}

pub fn raid_route(
    graph: &ProvinceGraph,
    geometry: &ProvinceGeometry,
    from: u32,
    to: u32,
    path: RaidPath,
) -> Result<Option<(i64, Vec<u32>)>, String> {
    let mut parents = HashMap::new();
    let Some(distance) = raid_search(graph, geometry, from, to, path, Some(&mut parents))? else {
        return Ok(None);
    };
    let mut route = vec![to];
    let mut at = to;
    while at != from {
        at = *parents
            .get(&at)
            .ok_or_else(|| format!("raid path province {at} has no predecessor"))?;
        route.push(at);
    }
    route.reverse();
    Ok(Some((distance, route)))
}

fn raid_search(
    graph: &ProvinceGraph,
    geometry: &ProvinceGeometry,
    from: u32,
    to: u32,
    path: RaidPath,
    mut parents: Option<&mut HashMap<u32, u32>>,
) -> Result<Option<i64>, String> {
    const UNSEEN: i64 = 0x53e2_d620_fb40;
    let width = geometry.width;
    let target = geometry
        .centroids
        .get(&to)
        .copied()
        .ok_or_else(|| format!("raid path target {to} has no centroid"))?;
    let flag = |id: u32| {
        geometry
            .kind_flags(id)
            .ok_or_else(|| format!("province {id} is not defined"))
    };
    let mut nodes: HashMap<u32, Node> = HashMap::new();
    let mut closed = std::collections::HashSet::new();
    let mut heap: Vec<(i64, u32)> = Vec::new();
    closed.insert(from);
    nodes.insert(from, Node { f: 0, g: 0 });
    heap_push(&mut heap, (0, from));
    while !heap.is_empty() {
        let id = heap_pop(&mut heap);
        let current = nodes[&id];
        if id == to {
            return Ok(Some(current.g));
        }
        closed.insert(id);
        let neighbours = graph
            .edges
            .get(&id)
            .ok_or_else(|| format!("raid path province {id} has no neighbour table"))?;
        for &(next, _) in neighbours {
            if closed.contains(&next) {
                continue;
            }
            let admitted = match path {
                RaidPath::Naval => next == to || flag(next)? & 3 == 0,
                RaidPath::Land => flag(next)? & 1 != 0,
            };
            if !admitted {
                continue;
            }
            let cost = graph.distance(id, next).ok_or_else(|| {
                format!(
                    "raid path edge {id}->{next} distance is unavailable: {}",
                    graph.unavailable_reason(id, next)
                )
            })?;
            if cost < 0 {
                continue;
            }
            let first = !nodes.contains_key(&next);
            let node = nodes.entry(next).or_insert(Node {
                f: UNSEEN,
                g: UNSEEN,
            });
            let g = current.g.wrapping_add(cost);
            if g < node.g {
                let h = if first {
                    let [x, y] = geometry.centroids.get(&next).copied().unwrap_or_default();
                    let mut dx = target[0].wrapping_sub(x);
                    if dx < -(width / 2) {
                        dx += width;
                    }
                    if width / 2 < dx {
                        dx -= width;
                    }
                    let dy = target[1].wrapping_sub(y);
                    i64::from(isqrt(dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx))))
                        .wrapping_mul(100_000)
                } else {
                    node.f.wrapping_sub(node.g)
                };
                *node = Node {
                    f: h.wrapping_add(g),
                    g,
                };
                if let Some(parents) = parents.as_deref_mut() {
                    parents.insert(next, id);
                }
                heap_push(&mut heap, (node.f, next));
            }
        }
    }
    Ok(None)
}

fn isqrt(squared: i32) -> i32 {
    let mut root = squared;
    let mut next = squared / 2;
    if squared > 1 {
        loop {
            root = next;
            next = (squared / root + root) / 2;
            if next >= root {
                break;
            }
        }
    }
    root
}

pub fn heap_pop(heap: &mut Vec<(i64, u32)>) -> u32 {
    let id = heap[0].1;
    if heap.len() < 2 {
        heap.clear();
    } else {
        let last = heap.pop().expect("a heap of two or more");
        heap[0] = last;
        sift_down(heap);
    }
    id
}

pub fn heap_push(heap: &mut Vec<(i64, u32)>, entry: (i64, u32)) {
    heap.push(entry);
    let mut index = heap.len() - 1;
    while index > 0 {
        let parent = (index - 1) / 2;
        if heap[parent].0 < heap[index].0 {
            break;
        }
        heap.swap(parent, index);
        index = parent;
    }
}

fn sift_down(heap: &mut [(i64, u32)]) {
    let mut index = 0;
    loop {
        let (left, right) = (2 * index + 1, 2 * index + 2);
        if left >= heap.len() {
            return;
        }
        if right >= heap.len() {
            if heap[left].0 <= heap[index].0 {
                heap.swap(left, index);
            }
            return;
        }
        if heap[index].0 < heap[left].0 && heap[index].0 < heap[right].0 {
            return;
        }
        let child = if heap[left].0 < heap[right].0 {
            left
        } else {
            right
        };
        heap.swap(child, index);
        index = child;
    }
}

fn add_authored_targets(targets: &mut [Vec<u32>], rows: &[Adjacency]) -> io::Result<()> {
    let defined = 1..targets.len();
    for row in rows {
        let (source, target) = (row.from as usize, row.to as usize);
        if !defined.contains(&source) || !defined.contains(&target) {
            return Err(invalid(format!(
                "authored adjacency {source};{target} names an unavailable province"
            )));
        }
        for (from, to) in [(source, row.to), (target, row.from)] {
            if !targets[from].contains(&to) {
                targets[from].push(to);
            }
        }
    }
    Ok(())
}

fn authored_crossings(
    rows: &[Adjacency],
    rules: &[AdjacencyRule],
) -> io::Result<BTreeMap<(u32, u32), Crossing>> {
    let mut out = BTreeMap::new();
    for row in rows.iter().filter(|row| row.to > 0) {
        let rule = match &row.rule {
            None => None,
            Some(bytes) => match rules.iter().position(|rule| rule.identity == *bytes) {
                None => None,
                Some(at) => {
                    let name = &rules[at].name;
                    if rules.iter().position(|rule| rule.name == *name) != Some(at) {
                        return Err(invalid(format!(
                            "adjacency {};{} names rule {name}, which an earlier rule's name text cannot be told apart from",
                            row.from, row.to
                        )));
                    }
                    Some(name.clone())
                }
            },
        };
        let crossing = Crossing {
            kind: row.kind,
            through: row.through,
            rule,
        };
        let (source, target) = (row.from, row.to);
        out.insert((source, target), crossing.clone());
        out.insert((target, source), crossing);
    }
    Ok(out)
}

fn derive(map: &EngineMap, rows: &[Adjacency], terrain: &TerrainCosts<'_>) -> io::Result<ProvinceGraph> {
    let raster = &map.raster;
    let (width, height) = (raster.runs.width, raster.runs.height);
    crate::raster::require_native_side(width, height)?;
    let anchors = raster.anchors();
    let mut targets = raster.neighbours().to_vec();
    add_authored_targets(&mut targets, rows)?;
    let mut points = Vec::new();
    let mut distance = |a: u32, b: u32| -> io::Result<i64> {
        let (from, to) = (anchors[a as usize], anchors[b as usize]);
        let crossing = raster.crossing(a, b).unwrap_or_else(|| geometry::midpoint(from, to, width as i32));
        geometry::route_points(from, to, crossing, width, height, &mut points)?;
        points
            .iter()
            .try_fold(0_i64, |sum, &[x, y]| {
                Ok(sum.wrapping_add(terrain.cost(x.wrapping_add(width as i32) % width as i32, y)?))
            })
            .map(geometry::native_distance_scale)
    };
    let mut unavailable = BTreeMap::new();
    let mut edges: Vec<Vec<(u32, Option<i64>)>> = Vec::with_capacity(targets.len());
    for (source, neighbours) in (0..).zip(&targets) {
        let entries = neighbours
            .iter()
            .map(|&to| {
                if to < source {
                    let known = edges[to as usize].iter().find(|(id, _)| *id == source).expect("neighbours are mutual");
                    return (to, known.1);
                }
                let found = distance(source, to).map_err(|error| unavailable.insert((source, to), error.to_string()));
                (to, found.ok())
            })
            .collect();
        edges.push(entries);
    }
    Ok(ProvinceGraph {
        edges: (0..).zip(edges).skip(1).collect(),
        unavailable,
        ..ProvinceGraph::default()
    })
}

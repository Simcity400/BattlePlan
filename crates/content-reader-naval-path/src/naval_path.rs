use crate::{province_geometry::ProvinceGeometry, province_graph::ProvinceGraph};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

#[derive(Clone, Debug, Default)]
pub struct RegionEdge {
    pub to: u32,
    pub unrestricted: bool,
    pub rules: Vec<Option<String>>,
}

pub fn region_edges(
    graph: &ProvinceGraph,
    geometry: &ProvinceGeometry,
    members: &BTreeMap<u32, Vec<u32>>,
    region_of: &BTreeMap<u32, u32>,
) -> BTreeMap<u32, Vec<RegionEdge>> {
    members
        .iter()
        .map(|(&region, provinces)| {
            let mut edges: Vec<RegionEdge> = Vec::new();
            for province in provinces {
                for &(to, _) in graph.edges.get(province).into_iter().flatten() {
                    let Some(&next) = region_of.get(&to).filter(|&&next| next != region) else {
                        continue;
                    };
                    let at = edges
                        .iter()
                        .position(|edge| edge.to == next)
                        .unwrap_or_else(|| {
                            edges.push(RegionEdge {
                                to: next,
                                ..Default::default()
                            });
                            edges.len() - 1
                        });
                    let edge = &mut edges[at];
                    if geometry.kind_flags(*province) == Some(0)
                        && geometry.kind_flags(to) == Some(0)
                    {
                        let crossing = graph.crossing(*province, to);
                        if crossing.is_some_and(|crossing| {
                            crossing.kind == crate::adjacencies::SEA_CROSSING
                                || crossing.rule.is_some()
                        }) {
                            if !edge.unrestricted {
                                edge.rules
                                    .push(crossing.and_then(|crossing| crossing.rule.clone()));
                            }
                        } else {
                            edge.unrestricted = true;
                            edge.rules.clear();
                        }
                    }
                }
            }
            (region, edges)
        })
        .collect()
}

pub fn region_reaches(
    edges: &BTreeMap<u32, Vec<RegionEdge>>,
    sea: &BTreeSet<u32>,
    from: u32,
    to: u32,
    mut admits: impl FnMut(&str) -> Result<bool, String>,
) -> Result<bool, String> {
    if from == to {
        return Ok(true);
    }
    let mut seen = BTreeSet::from([from]);
    let mut queue = VecDeque::from([from]);
    while let Some(at) = queue.pop_front() {
        for edge in edges.get(&at).into_iter().flatten() {
            if !seen.insert(edge.to) || !sea.contains(&edge.to) {
                continue;
            }
            let mut pass = edge.unrestricted;
            if !pass {
                for rule in &edge.rules {
                    if match rule {
                        None => true,
                        Some(rule) => admits(rule)?,
                    } {
                        pass = true;
                        break;
                    }
                }
            }
            if pass {
                if edge.to == to {
                    return Ok(true);
                }
                queue.push_back(edge.to);
            }
        }
    }
    Ok(false)
}

pub struct Distances {
    ports: BTreeMap<u32, u32>,
    indexed: Vec<u32>,
    rows: BTreeMap<u32, Result<BTreeMap<u32, i64>, String>>,
}
impl Distances {
    pub fn new(geometry: &ProvinceGeometry, ports: &BTreeMap<u32, u32>) -> Self {
        let indexed = geometry
            .centroids
            .keys()
            .copied()
            .filter(|&id| {
                id != 0
                    && (geometry.kind_flags(id) == Some(0)
                        || ports.get(&id).is_some_and(|&port| port != 0))
            })
            .collect();
        Self {
            ports: ports.clone(),
            indexed,
            rows: BTreeMap::new(),
        }
    }
    pub fn distance(
        &mut self,
        graph: &ProvinceGraph,
        geometry: &ProvinceGeometry,
        from: u32,
        to: u32,
    ) -> Result<i64, String> {
        let sea = |id| match geometry.kind_flags(id) {
            Some(0) => Some(id),
            Some(_) => self.ports.get(&id).copied().filter(|&id| id != 0),
            None => None,
        };
        let (Some(source), Some(target)) = (sea(from), sea(to)) else {
            return geometry
                .wrapped_distance(from, to)
                .ok_or_else(|| format!("naval distance province {from}/{to} is undefined"));
        };
        self.mapped_distance(graph, geometry, source, target)
    }

    pub(crate) fn mapped_distance(
        &mut self,
        graph: &ProvinceGraph,
        geometry: &ProvinceGeometry,
        from: u32,
        to: u32,
    ) -> Result<i64, String> {
        if from == to {
            return Ok(0);
        }
        let index = |id| {
            self.indexed
                .binary_search(&id)
                .ok()
                .map(|at| at as i16)
                .filter(|&at| at >= 0)
                .map(|at| self.indexed[at as usize])
        };
        let (Some(source), Some(target)) = (index(from), index(to)) else {
            return Ok(6_553_500_000);
        };
        if !self.rows.contains_key(&source) {
            self.rows
                .insert(source, self.relax(graph, geometry, source));
        }
        Ok(*self.rows[&source]
            .as_ref()
            .map_err(Clone::clone)?
            .get(&target)
            .unwrap_or(&6_553_500_000))
    }
    fn relax(
        &self,
        graph: &ProvinceGraph,
        geometry: &ProvinceGeometry,
        source: u32,
    ) -> Result<BTreeMap<u32, i64>, String> {
        let mut distances = BTreeMap::from([(source, 0_i64)]);
        let mut queue = VecDeque::from([source]);
        while let Some(from) = queue.pop_front() {
            let distance = distances[&from];
            let neighbours = graph.edges.get(&from).map(Vec::as_slice).unwrap_or(&[]);
            let count = (neighbours.len() as i16).max(0) as usize;
            for &(to, raw) in &neighbours[..count] {
                if self.indexed.binary_search(&to).is_err() {
                    continue;
                }
                let land = |id| geometry.kind_flags(id).is_some_and(|flags| flags & 1 != 0);
                if (land(from) && self.ports.get(&from) != Some(&to))
                    || (land(to) && self.ports.get(&to) != Some(&from))
                {
                    continue;
                }
                if geometry.kind_flags(to).is_none() {
                    return Err(format!("naval distance neighbour {to} is undefined"));
                }
                let raw = raw.ok_or_else(|| {
                    format!(
                        "naval distance edge {from}/{to}: {}",
                        graph.unavailable_reason(from, to)
                    )
                })? as i32;
                if raw < 0 {
                    return Err(format!(
                        "naval distance edge {from}/{to} has negative narrowed distance {raw}"
                    ));
                }
                let next = distance.wrapping_add(i64::from(raw));
                if distances.get(&to).is_none_or(|&old| old < 0 || next < old) {
                    distances.insert(to, next);
                    queue.push_back(to);
                }
            }
        }
        Ok(distances
            .into_iter()
            .map(|(id, value)| (id, i64::from((value / 100_000) as u16) * 100_000))
            .collect())
    }
}

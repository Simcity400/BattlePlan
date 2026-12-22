
pub mod adjacency;
pub(crate) mod bitmap;
pub(crate) mod geometry;
pub(crate) mod records;
pub mod terrain;

use std::{
    collections::{BTreeMap, HashMap},
    io,
};

use self::{
    bitmap::NativeBitmap,
    geometry::{Crossing, Raster},
    records::{Kind, Provinces},
    terrain::TerrainDatabase,
};
use content_reader_layers::ResolvedLayers;
use content_reader_define_values::Defines;
use content_reader_parser::fields::invalid;

pub fn raster_neighbours(
    width: usize,
    height: usize,
    top_down: &[u32],
) -> io::Result<Vec<Vec<u32>>> {
    if width == 0 || width.checked_mul(height) != Some(top_down.len()) {
        return Err(invalid("the province raster does not match its dimensions"));
    }
    let bottom_up: Vec<u32> = top_down
        .chunks_exact(width)
        .rev()
        .flatten()
        .copied()
        .collect();
    let count = bottom_up.iter().max().map_or(1, |&id| id as usize + 1);
    adjacency::raster(width, height, &bottom_up, count)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProvinceTerrain {
    pub flags: u8,
    pub index: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MovementDefines {
    pub embark_distance: i64,
    pub transport_scale: i64,
    pub invasion_speed: i64,
    pub outer_scale: i64,
    pub river_crossing_two: i64,
    pub river_crossing_three: i64,
    pub organisation: Result<(i64, i64), String>,
    pub noncore_supply: [Result<i64, String>; 2],
    pub combat_movement: Result<i64, String>,
    pub rail: Result<RailMovementDefines, String>,
    pub naval: Result<NavalMovementDefines, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NavalMovementDefines {
    pub range_scale: i64,
    pub use_home_base: Result<bool, String>,
}

impl NavalMovementDefines {
    fn read(defines: &Defines) -> io::Result<Self> {
        Ok(Self {
            range_scale: defines.fixed5("NNavy", "NAVAL_RANGE_TO_INGAME_DISTANCE")?,
            use_home_base: defines
                .boolean("NCountry", "NAVY_USE_HOME_BASE_FOR_RANGE")
                .map_err(|error| error.to_string()),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RailMovementDefines {
    pub speed: [i64; 4],
    pub maximum_level: i32,
}

impl RailMovementDefines {
    fn read(defines: &Defines) -> io::Result<Self> {
        Ok(Self {
            speed: [
                defines.fixed5("NMilitary", "STRATEGIC_SPEED_INFRA_BASE")?,
                defines.fixed5("NMilitary", "STRATEGIC_SPEED_INFRA_MAX")?,
                defines.fixed5("NMilitary", "STRATEGIC_SPEED_RAIL_BASE")?,
                defines.fixed5("NMilitary", "STRATEGIC_SPEED_RAIL_MAX")?,
            ],
            maximum_level: defines.int32("NSupply", "MAX_RAILWAY_LEVEL")?,
        })
    }
}

impl MovementDefines {
    pub fn read(defines: &Defines) -> io::Result<Self> {
        Ok(Self {
            embark_distance: defines.fixed5("NMilitary", "AMPHIBIOUS_INVADE_MOVEMENT_COST")?,
            transport_scale: defines.fixed5("NNavy", "NAVAL_SPEED_MODIFIER")?,
            invasion_speed: defines.fixed5("NNavy", "AMPHIBIOUS_INVADE_SPEED_BASE")?,
            outer_scale: defines.fixed5("NMilitary", "LAND_SPEED_MODIFIER")?,
            river_crossing_two: defines.fixed5("NMilitary", "RIVER_CROSSING_SPEED_PENALTY")?,
            river_crossing_three: defines
                .fixed5("NMilitary", "RIVER_CROSSING_SPEED_PENALTY_LARGE")?,
            organisation: defines
                .fixed5("NMilitary", "LOW_ORG_FOR_ATTACK")
                .and_then(|threshold| {
                    Ok((
                        threshold,
                        defines.fixed5("NMilitary", "ZERO_ORG_MOVEMENT_MODIFIER")?,
                    ))
                })
                .map_err(|error| error.to_string()),
            noncore_supply: ["NON_CORE_SUPPLY_SPEED", "NON_CORE_SUPPLY_AIR_SPEED"].map(|name| {
                defines
                    .fixed5("NMilitary", name)
                    .map_err(|error| error.to_string())
            }),
            combat_movement: defines
                .fixed5("NMilitary", "COMBAT_MOVEMENT_SPEED")
                .map_err(|error| error.to_string()),
            rail: RailMovementDefines::read(defines).map_err(|error| error.to_string()),
            naval: NavalMovementDefines::read(defines).map_err(|error| error.to_string()),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Edge {
    distance: Option<i64>,
    kind: Option<u8>,
    sea_through: Option<i32>,
    crossing: Crossing,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct MovementMap {
    terrain: Vec<Option<ProvinceTerrain>>,
    neighbours: Vec<Vec<u32>>,
    edges: Vec<Vec<Edge>>,
    unavailable: BTreeMap<(u32, u32), String>,
    unavailable_kinds: BTreeMap<(u32, u32), String>,
}

fn context(what: &str) -> impl FnOnce(io::Error) -> io::Error + '_ {
    move |error| io::Error::new(error.kind(), format!("{what}: {error}"))
}

impl MovementMap {
    pub fn read(layers: &ResolvedLayers, defines: &Defines) -> io::Result<Self> {
        Self::read_map(layers, defines, None)
    }

    pub fn read_with_terrain(
        layers: &ResolvedLayers,
        defines: &Defines,
        terrain: &crate::terrain::TerrainDefinitions,
    ) -> io::Result<Self> {
        Self::read_map(layers, defines, Some(terrain))
    }

    fn read_map(
        layers: &ResolvedLayers,
        defines: &Defines,
        terrain: Option<&crate::terrain::TerrainDefinitions>,
    ) -> io::Result<Self> {
        let default_map = crate::terrain::read_default_map(layers)?;
        let file = |key: &str| -> io::Result<(String, content_reader_layers::content::Bytes)> {
            let path = default_map.file(key)?;
            let bytes = layers.read(&path).map_err(context(&path))?;
            Ok((path, bytes))
        };
        let (definitions_path, definitions) = file("definitions")?;
        let (provinces_path, provinces) = file("provinces")?;
        let provinces = records::read(&definitions, &provinces).map_err(context(&format!(
            "{definitions_path} with {provinces_path}"
        )))?;
        let database = match terrain {
            Some(definitions) => TerrainDatabase::from_definitions(definitions),
            None => TerrainDatabase::read(layers)?,
        };
        let (terrain_path, terrain) = file("terrain")?;
        let terrain = NativeBitmap::decode(&terrain).map_err(context(&terrain_path))?;
        let (rivers_path, rivers) = file("rivers")?;
        let rivers = Rivers::read(&rivers, defines, &provinces).map_err(context(&rivers_path))?;
        let authored = adjacency::read_authored(layers, &default_map)?;
        Self::derive(
            &provinces,
            &database,
            &terrain,
            &rivers,
            authored.as_deref().unwrap_or_default(),
        )
        .map_err(context("movement map"))
    }

    fn derive(
        provinces: &Provinces,
        database: &TerrainDatabase<'_>,
        terrain_bitmap: &NativeBitmap,
        rivers: &Rivers,
        authored: &[u8],
    ) -> io::Result<Self> {
        let (width, height) = (provinces.width, provinces.height);
        let mut lists = adjacency::raster(width, height, &provinces.ids, provinces.count)?;
        let terrain = province_terrain(provinces, &lists, database);
        let mut kinds = HashMap::new();
        adjacency::append_authored(&mut lists, &mut kinds, authored)?;
        let raster = Raster {
            width,
            height,
            ids: &provinces.ids,
        };
        let anchors = geometry::anchors(&raster, provinces.count);
        let land = |id: u32| provinces.kind(id) == Kind::Land;
        let crossings = geometry::crossings(&raster, &lists, &anchors, land)?;
        type PairInputs = (Result<i64, String>, Result<u8, String>);
        let mut unique_pairs: Vec<(u32, u32)> = Vec::new();
        for (source, targets) in lists.iter().enumerate() {
            for &target in targets {
                unique_pairs.push((target.min(source as u32), target.max(source as u32)));
            }
        }
        unique_pairs.sort_unstable();
        unique_pairs.dedup();
        let eval_pair = |pair: (u32, u32)| -> ((u32, u32), PairInputs) {
            let authored_kind = kinds.get(&pair).map_or(0, |&(kind, _)| kind);
            let points = geometry::route_points(
                anchors[pair.0 as usize],
                anchors[pair.1 as usize],
                crossings[&pair].point,
                width,
                height,
            )
            .map_err(|error| error.to_string());
            let kind = if authored_kind == 0 && land(pair.0) && land(pair.1) {
                points.as_ref().map_err(Clone::clone).and_then(|points| {
                    rivers.first_crossing(points).map(|kind| kind.unwrap_or(0))
                })
            } else {
                Ok(authored_kind)
            };
            let distance = points
                .and_then(|points| native_distance(&points, width, terrain_bitmap, database))
                .and_then(|distance| kind.as_ref().map(|_| distance).map_err(Clone::clone));
            (pair, (distance, kind))
        };
        let pairs: HashMap<(u32, u32), PairInputs> = if unique_pairs.len() >= 128 {
            let threads = std::thread::available_parallelism()
                .map_or(1, usize::from)
                .min(12)
                .min(unique_pairs.len());
            let chunk_size = unique_pairs.len().div_ceil(threads);
            let eval = &eval_pair;
            let entries: Vec<((u32, u32), PairInputs)> = std::thread::scope(|scope| {
                let mut handles = Vec::new();
                for chunk in unique_pairs.chunks(chunk_size) {
                    handles.push(scope.spawn(move || chunk.iter().copied().map(eval).collect::<Vec<_>>()));
                }
                handles
                    .into_iter()
                    .flat_map(|handle| handle.join().expect("movement pair worker panicked"))
                    .collect()
            });
            entries.into_iter().collect()
        } else {
            unique_pairs.into_iter().map(eval_pair).collect()
        };
        let unavailable = pairs
            .iter()
            .filter_map(|(&pair, (distance, _))| Some((pair, distance.as_ref().err()?.clone())))
            .collect();
        let unavailable_kinds = pairs
            .iter()
            .filter_map(|(&pair, (_, kind))| Some((pair, kind.as_ref().err()?.clone())))
            .collect();
        let edges = lists
            .iter()
            .enumerate()
            .map(|(source, targets)| {
                targets
                    .iter()
                    .map(|&target| {
                        let pair = (target.min(source as u32), target.max(source as u32));
                        let (distance, kind) = &pairs[&pair];
                        Edge {
                            distance: distance.as_ref().ok().copied(),
                            kind: kind.as_ref().ok().copied(),
                            sea_through: kinds.get(&pair).and_then(|&(kind, through)| {
                                (kind == crate::adjacencies::SEA_CROSSING).then_some(through)
                            }),
                            crossing: crossings[&pair],
                        }
                    })
                    .collect()
            })
            .collect();
        Ok(Self {
            terrain,
            neighbours: lists,
            edges,
            unavailable,
            unavailable_kinds,
        })
    }

    fn known(&self, province: u32) -> bool {
        self.neighbours(province).is_some()
    }

    fn edge(&self, from: u32, to: u32) -> Option<&Edge> {
        let at = self
            .neighbours
            .get(from as usize)?
            .iter()
            .position(|&target| target == to)?;
        self.edges.get(from as usize)?.get(at)
    }

    pub fn terrain(&self, province: u32) -> Option<ProvinceTerrain> {
        self.terrain.get(province as usize).copied().flatten()
    }

    pub fn neighbours(&self, province: u32) -> Option<&[u32]> {
        self.neighbours
            .get(province as usize)
            .filter(|_| province != 0)
            .map(Vec::as_slice)
    }

    pub fn distance(&self, from: u32, to: u32) -> Option<i64> {
        if !self.known(from) || !self.known(to) {
            return None;
        }
        self.edge(from, to)
            .map_or(Some(100_000), |edge| edge.distance)
    }

    pub fn crossing_kind(&self, from: u32, to: u32) -> Option<u8> {
        self.distance(from, to)?;
        self.edge(from, to).map_or(Some(0), |edge| edge.kind)
    }

    pub fn neighbour_kind(&self, from: u32, to: u32) -> Result<Option<u8>, String> {
        for province in [from, to] {
            if !self.known(province) {
                return Err(format!(
                    "province {province} has no native neighbour domain"
                ));
            }
        }
        let Some(edge) = self.edge(from, to) else {
            return Ok(None);
        };
        edge.kind.map(Some).ok_or_else(|| {
            let pair = (from.min(to), from.max(to));
            let reason = self
                .unavailable_kinds
                .get(&pair)
                .map_or("no kind refusal reason recorded", String::as_str);
            format!("province neighbour {from}->{to} crossing kind is unavailable: {reason}")
        })
    }

    pub fn front_border_target(&self, from: u32, to: u32) -> Option<u32> {
        let edge = self.edge(from, to)?;
        let Some(through) = edge.sea_through else {
            return Some(to);
        };
        let target = through as u32;
        self.edge(from, target).map(|_| target)
    }

    pub fn route_crossing(&self, from: u32, to: u32) -> Option<Option<[i32; 2]>> {
        let crossing = self.edge(from, to)?.crossing;
        Some((!crossing.no_midpoint && crossing.point[0] != -1).then_some(crossing.point))
    }

    pub fn neighbour_crossing(&self, from: u32, to: u32) -> Option<[i32; 2]> {
        Some(self.edge(from, to)?.crossing.point)
    }

    pub fn unavailable_edges(&self) -> &BTreeMap<(u32, u32), String> {
        &self.unavailable
    }

    pub fn records(&self) -> usize {
        self.neighbours.len()
    }

    pub fn neighbour_records(
        &self,
        province: u32,
    ) -> Option<impl ExactSizeIterator<Item = NeighbourRecord> + '_> {
        let index = province as usize;
        self.known(province).then(|| {
            self.neighbours[index]
                .iter()
                .zip(&self.edges[index])
                .map(|(&to, edge)| NeighbourRecord {
                    to,
                    distance: edge.distance,
                    kind: edge.kind,
                    no_midpoint: edge.crossing.no_midpoint,
                    crossing: edge.crossing.point,
                })
        })
    }

}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NeighbourRecord {
    pub to: u32,
    pub distance: Option<i64>,
    pub kind: Option<u8>,
    pub no_midpoint: bool,
    pub crossing: [i32; 2],
}


fn province_terrain(
    provinces: &Provinces,
    raster_lists: &[Vec<u32>],
    database: &TerrainDatabase<'_>,
) -> Vec<Option<ProvinceTerrain>> {
    let mut terrain: Vec<Option<ProvinceTerrain>> = provinces
        .rows
        .iter()
        .map(|row| {
            let row = row.as_ref()?;
            let flags = match (row.kind, row.coastal) {
                (Kind::Land, _) => 1 | 4,
                (Kind::Lake, coastal) => 2 | if coastal { 8 } else { 0 },
                (Kind::Sea, coastal) => {
                    if coastal {
                        16
                    } else {
                        0
                    }
                }
            };
            Some(ProvinceTerrain {
                flags,
                index: database.ordinal(&row.terrain),
            })
        })
        .collect();
    let mut update = |id: u32, change: fn(&mut u8)| {
        if let Some(Some(entry)) = terrain.get_mut(id as usize) {
            change(&mut entry.flags);
        }
    };
    for (a, targets) in raster_lists.iter().enumerate() {
        let a = a as u32;
        for &b in targets.iter().filter(|&&b| a < b) {
            match (provinces.kind(a), provinces.kind(b)) {
                (Kind::Land, Kind::Land) => {
                    update(a, |flags| *flags &= !4);
                    update(b, |flags| *flags &= !4);
                }
                (Kind::Land, Kind::Sea) => update(a, |flags| *flags |= 8),
                (Kind::Sea, Kind::Land) => update(b, |flags| *flags |= 8),
                _ => {}
            }
        }
    }
    terrain
}

fn native_distance_scale(sum: i64) -> i64 {
    if (sum as u64).wrapping_add(0x7fff_ffff_ffff_fffe) <= 0xffff_ffff_ffff_fffc {
        sum.wrapping_mul(100_000) / 300_000
    } else {
        0xffff_ffff
    }
}

fn native_distance(
    points: &[[i32; 2]],
    width: usize,
    bitmap: &NativeBitmap,
    database: &TerrainDatabase<'_>,
) -> Result<i64, String> {
    let width = width as i32;
    let mut sum = 0_i64;
    for &[x, y] in points {
        let x = x.wrapping_add(width) % width;
        if x < 0 || y < 0 {
            return Err("terrain pixel is outside the written bitmap".into());
        }
        let index = if x as usize >= bitmap.width || y as usize >= bitmap.height {
            0
        } else {
            bitmap
                .byte(x as usize, y as usize)
                .map_err(|error| error.to_string())?
        };
        sum = sum.wrapping_add(database.cost(index));
    }
    Ok(native_distance_scale(sum))
}

struct Rivers {
    bitmap: NativeBitmap,
    small_start: i32,
    small_stop: i32,
    large_stop: i32,
}

impl Rivers {
    fn read(bytes: &[u8], defines: &Defines, provinces: &Provinces) -> io::Result<Self> {
        let bitmap = NativeBitmap::decode(bytes)?;
        if bitmap.bits != 8 {
            return Err(invalid(format!(
                "a {}-bit river bitmap is unsupported; river kinds are 8-bit palette indices",
                bitmap.bits
            )));
        }
        if (bitmap.width, bitmap.height) != (provinces.width, provinces.height) {
            return Err(invalid(format!(
                "the {}x{} river bitmap does not match the {}x{} province bitmap",
                bitmap.width, bitmap.height, provinces.width, provinces.height
            )));
        }
        Ok(Self {
            bitmap,
            small_start: defines.int32("NMilitary", "RIVER_SMALL_START_INDEX")?,
            small_stop: defines.int32("NMilitary", "RIVER_SMALL_STOP_INDEX")?,
            large_stop: defines.int32("NMilitary", "RIVER_LARGE_STOP_INDEX")?,
        })
    }

    fn first_crossing(&self, points: &[[i32; 2]]) -> Result<Option<u8>, String> {
        let (width, height) = (self.bitmap.width as i32, self.bitmap.height as i32);
        for &[x, y] in points {
            let x = x.wrapping_add(width) % width;
            if !(0..height).contains(&y) || x < 0 {
                return Err("river movement point is outside the map".into());
            }
            let index = i32::from(
                self.bitmap
                    .byte(x as usize, y as usize)
                    .map_err(|error| error.to_string())?,
            );
            if (self.small_start..=self.large_stop).contains(&index) {
                return Ok(Some(2 + u8::from(index > self.small_stop)));
            }
        }
        Ok(None)
    }
}

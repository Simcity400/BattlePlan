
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
    geometry::Crossing,
    records::{Kind, Provinces},
    terrain::TerrainDatabase,
};
use content_reader_layers::ResolvedLayers;
use content_reader_define_values::Defines;
use content_reader_parser::fields::invalid;
use crate::raster::{ProvinceRuns, Stretches};

pub fn raster_neighbours(
    width: usize,
    height: usize,
    top_down: &[u32],
) -> io::Result<Vec<Vec<u32>>> {
    let runs = ProvinceRuns::of(width, height, top_down)?;
    Ok(runs.neighbours(runs.largest() as usize + 1))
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
        terrain_bitmap: &NativeBitmap<'_>,
        rivers: &Rivers<'_>,
        authored: &[u8],
    ) -> io::Result<Self> {
        let raster = &provinces.raster;
        let (width, height) = (raster.runs.width, raster.runs.height);
        let mut lists = raster.neighbours().to_vec();
        let terrain = province_terrain(provinces, &lists, database);
        let mut kinds = HashMap::new();
        adjacency::append_authored(&mut lists, &mut kinds, authored)?;
        let anchors = raster.anchors();
        let pixels = raster.runs.pixels();
        let costs = database.costs();
        let mut pairs: Vec<Pair> = lists
            .iter()
            .enumerate()
            .flat_map(|(source, targets)| targets.iter().map(move |&target| (source as u32, target)))
            .filter(|(source, target)| source <= target)
            .map(Pair::of)
            .collect();
        pairs.sort_unstable_by_key(|pair| pair.provinces);
        pairs.dedup_by_key(|pair| pair.provinces);
        let mut points = Vec::new();
        let mut stretches = Stretches::default();
        for pair in &mut pairs {
            let (source, target) = pair.provinces;
            let (a, b) = (anchors[source as usize], anchors[target as usize]);
            let border = if source == target {
                self_border(&pixels, width, source, &mut stretches)
            } else {
                raster.crossing(source, target)
            };
            let (land_a, land_b) = (provinces.kind(source) == Kind::Land, provinces.kind(target) == Kind::Land);
            pair.crossing = Crossing {
                point: border.unwrap_or_else(|| geometry::midpoint(a, b, width as i32)),
                no_midpoint: land_a != land_b || (land_a && joined(&pixels, width, a, b, pair.provinces)),
            };
            let authored_kind = kinds.get(&pair.provinces).map_or(0, |&(kind, _)| kind);
            let routed = geometry::route_points(a, b, pair.crossing.point, width, height, &mut points)
                .map_err(|error| error.to_string());
            pair.kind = if authored_kind == 0 && land_a && land_b {
                routed.clone().and_then(|()| rivers.first_crossing(&points).map(|kind| kind.unwrap_or(0)))
            } else {
                Ok(authored_kind)
            };
            pair.distance = routed
                .and_then(|()| native_distance(&points, width, terrain_bitmap, &costs))
                .and_then(|distance| pair.kind.as_ref().map(|_| distance).map_err(Clone::clone));
        }
        let unavailable = pairs
            .iter()
            .filter_map(|pair| Some((pair.provinces, pair.distance.as_ref().err()?.clone())))
            .collect();
        let unavailable_kinds = pairs
            .iter()
            .filter_map(|pair| Some((pair.provinces, pair.kind.as_ref().err()?.clone())))
            .collect();
        let edges = lists
            .iter()
            .enumerate()
            .map(|(source, targets)| {
                targets
                    .iter()
                    .map(|&target| {
                        let pair = (target.min(source as u32), target.max(source as u32));
                        let at = pairs.binary_search_by_key(&pair, |pair| pair.provinces).expect("every listed pair is derived");
                        let found = &pairs[at];
                        Edge {
                            distance: found.distance.as_ref().ok().copied(),
                            kind: found.kind.as_ref().ok().copied(),
                            sea_through: kinds.get(&pair).and_then(|&(kind, through)| {
                                (kind == crate::adjacencies::SEA_CROSSING).then_some(through)
                            }),
                            crossing: found.crossing,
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


struct Pair {
    provinces: (u32, u32),
    crossing: Crossing,
    distance: Result<i64, String>,
    kind: Result<u8, String>,
}

impl Pair {
    fn of(provinces: (u32, u32)) -> Self {
        Self { provinces, crossing: Crossing { point: [0, 0], no_midpoint: false }, distance: Ok(0), kind: Ok(0) }
    }
}

fn at(pixels: &[u16], width: usize, [x, y]: [i32; 2]) -> u32 {
    if x < 0 || y < 0 || x as usize >= width {
        return 0;
    }
    pixels.get(y as usize * width + x as usize).map_or(0, |&id| u32::from(id))
}

fn joined(pixels: &[u16], width: usize, a: [i32; 2], b: [i32; 2], (source, target): (u32, u32)) -> bool {
    let height = pixels.len() / width;
    let side = width as i32;
    let mut inside = true;
    geometry::native_line(a, geometry::unwrap_towards(a, b, side), width + height, |[x, y]| {
        let id = at(pixels, width, [x.wrapping_add(side) % side, y]);
        inside = id == source || id == target;
        inside
    });
    inside
}

fn self_border(pixels: &[u16], width: usize, id: u32, stretches: &mut Stretches) -> Option<[i32; 2]> {
    let side = width as i32;
    let border: Vec<[i32; 2]> = pixels
        .iter()
        .enumerate()
        .filter(|&(_, &held)| u32::from(held) == id)
        .map(|(index, _)| [(index % width) as i32, (index / width) as i32])
        .filter(|&[x, y]| {
            [[x, y - 1], [(x + side - 1) % side, y], [(x + 1) % side, y], [x, y + 1]]
                .into_iter()
                .any(|point| at(pixels, width, point) == id)
        })
        .collect();
    (!border.is_empty()).then(|| stretches.middle(&border))
}

fn province_terrain(
    provinces: &Provinces,
    raster_lists: &[Vec<u32>],
    database: &TerrainDatabase<'_>,
) -> Vec<Option<ProvinceTerrain>> {
    let mut terrain: Vec<Option<ProvinceTerrain>> = provinces
        .rows
        .iter()
        .enumerate()
        .map(|(id, row)| {
            if id == 0 {
                return None;
            }
            let flags = match (provinces.kind(id as u32), row.coastal) {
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

fn native_distance(
    points: &[[i32; 2]],
    width: usize,
    bitmap: &NativeBitmap<'_>,
    costs: &[i64; 256],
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
        sum = sum.wrapping_add(costs[usize::from(index)]);
    }
    Ok(geometry::native_distance_scale(sum))
}

struct Rivers<'a> {
    bitmap: NativeBitmap<'a>,
    small_start: i32,
    small_stop: i32,
    large_stop: i32,
}

impl<'a> Rivers<'a> {
    fn read(bytes: &'a [u8], defines: &Defines, provinces: &Provinces) -> io::Result<Self> {
        let bitmap = NativeBitmap::decode(bytes)?;
        if bitmap.bits != 8 {
            return Err(invalid(format!(
                "a {}-bit river bitmap is unsupported; river kinds are 8-bit palette indices",
                bitmap.bits
            )));
        }
        let runs = &provinces.raster.runs;
        if (bitmap.width, bitmap.height) != (runs.width, runs.height) {
            return Err(invalid(format!(
                "the {}x{} river bitmap does not match the {}x{} province bitmap",
                bitmap.width, bitmap.height, runs.width, runs.height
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

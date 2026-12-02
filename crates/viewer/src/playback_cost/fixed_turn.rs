use crate::playback_cost::flight::{Flight, SHORT_FLIGHT_TURNS};
use content_reader_map::map::{CountryColors, MapData, ProvinceDefinition, ProvinceKind};
use playhead::{
    Settings as PlayheadSettings, Timeline,
    pages::{Pages, Run},
};
use replay_columnar::{
    manifest::Status,
    state::{Cell, Kind},
    store::Store,
    unit::{BLOCK, BlockPage, Encoder, PartSink, Settings as Writing, reader::Extents},
};
use replay_data::{BranchId, Hour, rows::TableId};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    sync::Arc,
};
use viewer_borders::borders::{BorderClass, BorderDraw, BorderMesh, BorderMeshes, Vertex};
use viewer_buildings::map_buildings::BuildingHistory;
use viewer_foundation::visibility::{Defines as VisionDefines, FogContent, Topology};
use viewer_gpu::{
    camera::{Camera, MapDefines, MapSize, Placement, Pose},
    gradient_math::FieldDefines,
    textures::IntelCells,
};
use viewer_layer_core::{
    layers::{Layer, Settling, View},
    playhead_host::{
        LayerParts, MapSide, NoProducts, OverlayStep, Overlaying, Side,
        fixed_turn::{
            FixedTurnRequest, FixedTurnTrace, ForcedExtraUnit, LaneTrace, LayerAllowanceOverride,
            OverlayTurnOutcome, OverlayTurnStamp, PublicationStamp, TurnFailure,
        },
        open_private,
        units::Units,
    },
    vision::{self, Vision},
};
use viewer_layers_infrastructure::{intel, radar::Radar, weather::Weather};
use viewer_layers_political::political::{self, Political};
use viewer_models::ModelInstance;
use viewer_runtime::frame_budget::{ActorTurnStats, TurnAllowance, begin_fixed};
use viewer_unit_history::unit_history::{History as UnitHistory, Kind as UnitKind, Target as UnitTarget};
use viewer_unit_reads::model_admission::Gates;

pub const GENERATOR_VERSION: &str = "viewer-fixed-turn-v1";
pub const SYNTHETIC_COUNTRIES: u32 = 1_500;
pub const SYNTHETIC_PROVINCES: u32 = 64;
pub const SYNTHETIC_LAND_PROVINCES: u32 = 60;
pub const SYNTHETIC_STATES: u32 = 16;
pub const SYNTHETIC_WEATHER_REGIONS: u32 = 8;
pub const SYNTHETIC_RADAR_GROUPS: u32 = 4;
pub const SYNTHETIC_HOURS: u32 = 1_440;
pub const START_HOUR: Hour = 240;
pub const STRIDE_HOURS: Hour = 24;
pub const FIXED_TURNS: u32 = SHORT_FLIGHT_TURNS;
pub const MAP_WIDTH: u32 = 32;
pub const MAP_HEIGHT: u32 = 32;
pub const VIEWPORT: [u32; 2] = [1920, 1080];
pub const DEFAULT_BRANCH: BranchId = 1;
pub const DEFAULT_GENERATION: u64 = 1;
pub const REQUIRED_LAYERS: [&str; 5] = ["political", "vision", "intel", "weather", "radar"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScenarioKind {
    MapTopSpeed,
    MapFlightPaused,
    MapFlightPlaying,
}

impl ScenarioKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::MapTopSpeed => "map-top-speed",
            Self::MapFlightPaused => "map-flight-paused",
            Self::MapFlightPlaying => "map-flight-playing",
        }
    }

    pub fn paused(self) -> bool {
        matches!(self, Self::MapFlightPaused)
    }

    pub fn stride_hours(self) -> Hour {
        if self.paused() { 0 } else { STRIDE_HOURS }
    }

    pub fn max_lag_hours(self) -> i32 {
        if self.paused() { 0 } else { 24 }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum OverlayFault {
    #[default]
    None,
    StaleLag(i32),
    WrongBranch(BranchId),
    StaleGeneration(u64),
    Missing(String),
}

#[derive(Clone, Debug)]
pub struct RunConfig {
    pub scenario: ScenarioKind,
    pub turns: u32,
    pub start_hour: Hour,
    pub branch: BranchId,
    pub generation: u64,
    pub allowance: TurnAllowance,
    pub required_layers: Vec<String>,
    pub require_overlay: bool,
    pub per_turn_overrides: BTreeMap<u64, BTreeMap<String, LayerAllowanceOverride>>,
    pub per_turn_forced_extra: BTreeMap<u64, Vec<ForcedExtraUnit>>,
    pub overlay_fault: OverlayFault,
    pub overlay_fault_from_hour: Hour,
}

impl RunConfig {
    pub fn for_scenario(scenario: ScenarioKind) -> Self {
        Self {
            scenario,
            turns: FIXED_TURNS,
            start_hour: START_HOUR,
            branch: DEFAULT_BRANCH,
            generation: DEFAULT_GENERATION,
            allowance: TurnAllowance::DEFAULT_SHORT_FIXTURE,
            required_layers: REQUIRED_LAYERS.iter().map(|&name| name.to_owned()).collect(),
            require_overlay: true,
            per_turn_overrides: BTreeMap::new(),
            per_turn_forced_extra: BTreeMap::new(),
            overlay_fault: OverlayFault::None,
            overlay_fault_from_hour: START_HOUR + STRIDE_HOURS,
        }
    }
}

#[derive(Default)]
struct MemorySink {
    bytes: Vec<u8>,
    pages: Vec<BlockPage>,
}

impl PartSink for MemorySink {
    fn frame(&mut self, stored: &[u8]) -> io::Result<u64> {
        let offset = self.bytes.len() as u64;
        self.bytes.extend_from_slice(stored);
        Ok(offset)
    }

    fn block(&mut self, page: BlockPage) -> io::Result<()> {
        self.pages.push(page);
        Ok(())
    }

    fn read_back(&mut self, offset: u64, stored: u32, out: &mut Vec<u8>) -> io::Result<()> {
        out.clear();
        out.extend_from_slice(&self.bytes[offset as usize..offset as usize + stored as usize]);
        Ok(())
    }
}

struct MemoryRecording {
    bytes: Vec<u8>,
    runs: Vec<Run>,
    kinds: Vec<Vec<Kind>>,
}

impl Pages for MemoryRecording {
    fn extents(&self, _run: usize) -> &dyn Extents {
        &self.bytes
    }

    fn runs(&self) -> &[Run] {
        &self.runs
    }

    fn kinds(&self, table: usize) -> Option<&[Kind]> {
        self.kinds.get(table).map(Vec::as_slice)
    }
}

fn col(table: TableId, name: &str) -> usize {
    (0..64)
        .find(|&at| table.field_name(at) == Some(name))
        .unwrap_or_else(|| panic!("missing column {table:?}.{name}"))
}

fn invented_tag(index: u32) -> String {
    if index < 1_000 {
        format!("K{index:03}")
    } else {
        format!("L{:03}", index - 1_000)
    }
}

fn synthetic_map_and_borders() -> (MapData, BorderMeshes, Arc<BTreeMap<u32, [f32; 4]>>) {
    let mut province_ids = vec![0u32; (MAP_WIDTH * MAP_HEIGHT) as usize];
    let mut definitions = BTreeMap::new();
    let mut bounds = BTreeMap::new();
    for id in 1..=SYNTHETIC_PROVINCES {
        let tile_x = (id - 1) % 8;
        let tile_y = (id - 1) / 8;
        let x0 = tile_x * 4;
        let y0 = tile_y * 4;
        for dy in 0..4 {
            for dx in 0..4 {
                let px = x0 + dx;
                let py = y0 + dy;
                province_ids[(py * MAP_WIDTH + px) as usize] = id;
            }
        }
        let kind = if id <= SYNTHETIC_LAND_PROVINCES {
            ProvinceKind::Land
        } else {
            ProvinceKind::Sea
        };
        definitions.insert(
            id,
            ProvinceDefinition {
                id,
                rgb: [(id * 3) as u8, (id * 7) as u8, (id * 11) as u8],
                kind,
                continent: 1,
            },
        );
        bounds.insert(
            id,
            [x0 as f32, y0 as f32, (x0 + 4) as f32, (y0 + 4) as f32],
        );
    }

    let mut draws = Vec::new();
    for id in 1..=SYNTHETIC_PROVINCES {
        let tx = (id - 1) % 8;
        let ty = (id - 1) / 8;
        let chunk = (id - 1) / 16;
        if tx + 1 < 8 {
            let right = id + 1;
            let local = (draws.len() as u32) % 32;
            draws.push(BorderDraw {
                province_a: id,
                province_b: right,
                chunk,
                base_vertex: local * 4,
                vertex_count: 4,
                index_count: 6,
                coarse_base_vertex: local * 4,
                coarse_vertex_count: 4,
            });
        }
        if ty + 1 < 8 {
            let down = id + 8;
            let local = (draws.len() as u32) % 32;
            draws.push(BorderDraw {
                province_a: id,
                province_b: down,
                chunk,
                base_vertex: local * 4,
                vertex_count: 4,
                index_count: 6,
                coarse_base_vertex: local * 4,
                coarse_vertex_count: 4,
            });
        }
    }
    let vertex = Vertex { position: [0.0; 3], uv: [0; 2] };
    let chunks: Vec<Vec<Vertex>> = (0..4).map(|_| vec![vertex; 128]).collect();
    let mesh = |class| BorderMesh {
        class,
        chunks: if class == BorderClass::Province { chunks.clone() } else { Vec::new() },
        coarse_chunks: if class == BorderClass::Province { chunks.clone() } else { Vec::new() },
        draws: if class == BorderClass::Province { draws.clone() } else { Vec::new() },
    };
    let meshes = BorderMeshes {
        meshes: BorderClass::ALL.iter().map(|&class| mesh(class)).collect(),
        hidden: BorderMesh {
            class: BorderClass::Province,
            chunks: Vec::new(),
            coarse_chunks: Vec::new(),
            draws: Vec::new(),
        },
        indices: vec![0, 2, 1, 2, 3, 1],
        one_pixel_provinces: Vec::new(),
    };
    let map = MapData {
        width: MAP_WIDTH,
        height: MAP_HEIGHT,
        province_ids,
        definitions,
        country_colors: CountryColors::default(),
    };
    (map, meshes, Arc::new(bounds))
}

fn synthetic_fog_content() -> Arc<vision::Content> {
    let land: BTreeSet<u32> = (1..=SYNTHETIC_LAND_PROVINCES).collect();
    let sea: BTreeSet<u32> = ((SYNTHETIC_LAND_PROVINCES + 1)..=SYNTHETIC_PROVINCES).collect();
    let mut neighbors: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for id in 1..=SYNTHETIC_PROVINCES {
        let tx = (id - 1) % 8;
        let ty = (id - 1) / 8;
        let mut adj = Vec::new();
        if tx > 0 {
            adj.push(id - 1);
        }
        if tx + 1 < 8 {
            adj.push(id + 1);
        }
        if ty > 0 {
            adj.push(id - 8);
        }
        if ty + 1 < 8 {
            adj.push(id + 8);
        }
        neighbors.insert(id, adj);
    }
    let defines = VisionDefines {
        intel_maximums: [100_000; 4],
        radar_effect: 50_000,
        map_cutoffs: vec![10_000, 30_000, 60_000, 90_000],
        air_icon_threshold: 10_000,
        air_detail_thresholds: [10_000, 30_000, 60_000, 90_000],
        air_plane_fuzzy_range: 10_000,
        naval_detail_thresholds: [10_000, 25_000, 50_000, 75_000, 95_000],
    };
    Arc::new(vision::Content::new(Ok(FogContent {
        topology: Topology { land, sea, neighbors },
        defines,
    })))
}

fn synthetic_tables() -> Vec<TableId> {
    let mut tables = vec![
        TableId::Provinces,
        TableId::Countries,
        TableId::CountryLinks,
        TableId::CountryAppearance,
        TableId::Subjects,
        TableId::Autonomy,
        TableId::StateFlags,
        TableId::States,
        TableId::LocalPlayer,
        TableId::Divisions,
        TableId::WeatherRegions,
        TableId::RadarCoverage,
        TableId::FactionMembers,
        TableId::WarRelations,
        TableId::RelationLinks,
        TableId::UnitIntel,
        TableId::CountryVisibility,
        TableId::CountryIntel,
        TableId::CountryCounterInputs,
        TableId::ReservedCountryNaming,
        TableId::DivisionMovement,
        TableId::SimulationFeatures,
        TableId::StateVisibility,
        TableId::Fleets,
        TableId::TaskForces,
        TableId::StationedUnits,
        TableId::LandTheatres,
        TableId::TheatreAreas,
        TableId::VolunteerHosts,
    ];
    for &vision_table in viewer_foundation::perspective::VISION_TABLES {
        if !tables.contains(&vision_table) {
            tables.push(vision_table);
        }
    }
    tables
}

fn build_synthetic_recording(name: &str) -> io::Result<Units> {
    let kinds = replay_recording::schema::schema()?;
    let tables = synthetic_tables();
    let mut store = Store::new(kinds.clone(), vec![false; kinds.len()]);
    store.attach(Encoder::new(&kinds, Writing::at(3))?);
    let mut sink = MemorySink::default();

    let tag_strings: Vec<Vec<u8>> = (0..SYNTHETIC_COUNTRIES)
        .map(|i| invented_tag(i).into_bytes())
        .collect();
    let tag_slices: Vec<&[u8]> = tag_strings.iter().map(Vec::as_slice).collect();

    let c_prov_state = col(TableId::Provinces, "state");
    let c_prov_owner = col(TableId::Provinces, "owner");
    let c_prov_ctrl = col(TableId::Provinces, "controller");
    let c_country_slot = col(TableId::Countries, "canonical_slot");
    let c_country_tag = col(TableId::Countries, "tag");
    let c_link_slot = col(TableId::CountryLinks, "canonical_slot");
    let c_red = col(TableId::CountryAppearance, "red");
    let c_green = col(TableId::CountryAppearance, "green");
    let c_blue = col(TableId::CountryAppearance, "blue");
    let c_demil = col(TableId::StateFlags, "demilitarized");
    let c_lp_country = col(TableId::LocalPlayer, "country");
    let c_div_roster = col(TableId::Divisions, "roster_owner");
    let c_div_logical = col(TableId::Divisions, "logical_owner");
    let c_div_prov = col(TableId::Divisions, "province");
    let c_div_skip = col(TableId::Divisions, "reveal_skip");
    let c_weather_flags = [
        col(TableId::WeatherRegions, "light_rain"),
        col(TableId::WeatherRegions, "heavy_rain"),
        col(TableId::WeatherRegions, "snow"),
        col(TableId::WeatherRegions, "blizzard"),
        col(TableId::WeatherRegions, "sandstorm"),
    ];
    let c_radar_state = col(TableId::RadarCoverage, "state");
    let c_radar_radius = col(TableId::RadarCoverage, "radius");

    store.begin_run(0);
    for at in 0..SYNTHETIC_HOURS {
        let texts: &[&[u8]] = if at == 0 { &tag_slices } else { &[] };
        store.begin_hour(at as i32, texts)?;
        if at == 0 {
            for idx in 0..SYNTHETIC_COUNTRIES {
                let raw = 1_000 + idx;
                let canonical = idx + 1;
                {
                    let mut links = store.table(TableId::CountryLinks.index())?;
                    links.insert_at(idx, u128::from(raw))?;
                    links.write(idx, c_link_slot, Cell::U32(canonical))?;
                }
                {
                    let mut countries = store.table(TableId::Countries.index())?;
                    countries.insert_at(idx, u128::from(raw))?;
                    countries.write(idx, c_country_slot, Cell::U32(canonical))?;
                    countries.write(idx, c_country_tag, Cell::Bytes(idx))?;
                }
                {
                    let mut appearance = store.table(TableId::CountryAppearance.index())?;
                    appearance.insert_at(idx, u128::from(raw))?;
                    appearance.write(idx, c_red, Cell::U32((idx * 37) % 220 + 20))?;
                    appearance.write(idx, c_green, Cell::U32((idx * 61) % 220 + 20))?;
                    appearance.write(idx, c_blue, Cell::U32((idx * 97) % 220 + 20))?;
                }
            }
            {
                let mut lp = store.table(TableId::LocalPlayer.index())?;
                lp.insert_at(0, 0)?;
                lp.write(0, c_lp_country, Cell::U32(1_000))?;
            }
            {
                let mut states = store.table(TableId::States.index())?;
                for s in 1..=SYNTHETIC_STATES {
                    states.insert_at(s - 1, u128::from(s))?;
                }
            }
            {
                let mut flags = store.table(TableId::StateFlags.index())?;
                for s in 1..=SYNTHETIC_STATES {
                    flags.insert_at(s - 1, u128::from(s))?;
                    flags.write(s - 1, c_demil, Cell::U8(0))?;
                }
            }
            {
                let mut provinces = store.table(TableId::Provinces.index())?;
                for p in 1..=SYNTHETIC_PROVINCES {
                    provinces.insert_at(p - 1, u128::from(p))?;
                    let state = ((p - 1) / 4) + 1;
                    let owner = if p <= SYNTHETIC_LAND_PROVINCES {
                        1_000 + ((p - 1) % 8)
                    } else {
                        0
                    };
                    provinces.write(p - 1, c_prov_state, Cell::U32(state))?;
                    provinces.write(p - 1, c_prov_owner, Cell::U32(owner))?;
                    provinces.write(p - 1, c_prov_ctrl, Cell::U32(owner))?;
                }
            }
            {
                let mut divisions = store.table(TableId::Divisions.index())?;
                for d in 0..4u32 {
                    divisions.insert_at(d, u128::from(5_000 + d))?;
                    divisions.write(d, c_div_roster, Cell::U32(1_000))?;
                    divisions.write(d, c_div_logical, Cell::U32(1_000))?;
                    divisions.write(d, c_div_prov, Cell::U32(1 + d * 4))?;
                    divisions.write(d, c_div_skip, Cell::U8(0))?;
                }
            }
            {
                let mut wars = store.table(TableId::WarRelations.index())?;
                wars.insert_at(0, (1_000u128 << 32) | 1_001u128)?;
            }
            {
                let mut weather = store.table(TableId::WeatherRegions.index())?;
                for r in 1..=SYNTHETIC_WEATHER_REGIONS {
                    weather.insert_at(r - 1, u128::from(r))?;
                    for (flag_idx, &flag_col) in c_weather_flags.iter().enumerate() {
                        let on = u8::from(flag_idx == (r as usize % 5));
                        weather.write(r - 1, flag_col, Cell::U8(on))?;
                    }
                }
            }
            {
                let mut radar = store.table(TableId::RadarCoverage.index())?;
                for g in 0..SYNTHETIC_RADAR_GROUPS {
                    let key = (1_000u128 << 32) | u128::from(g + 1);
                    radar.insert_at(g, key)?;
                    radar.write(g, c_radar_state, Cell::OptionalU32(Some(g + 1)))?;
                    radar.write(g, c_radar_radius, Cell::OptionalI64(Some(120 + i64::from(g) * 10)))?;
                }
            }
        } else if at % 24 == 0 && at != 600 {
            let step = at / 24;
            let moved_prov = (step % SYNTHETIC_LAND_PROVINCES) + 1;
            let new_ctrl = 1_000 + ((step * 17) % SYNTHETIC_COUNTRIES);
            {
                let mut provinces = store.table(TableId::Provinces.index())?;
                provinces.write(moved_prov - 1, c_prov_ctrl, Cell::U32(new_ctrl))?;
                if step % 2 == 0 {
                    provinces.write(moved_prov - 1, c_prov_owner, Cell::U32(new_ctrl))?;
                }
            }
            if step % 3 == 0 {
                let state_slot = step % SYNTHETIC_STATES;
                let mut flags = store.table(TableId::StateFlags.index())?;
                flags.write(state_slot, c_demil, Cell::U8(((step / 3) % 2) as u8))?;
            }
            {
                let mut divisions = store.table(TableId::Divisions.index())?;
                let next_prov = ((step * 3) % SYNTHETIC_LAND_PROVINCES) + 1;
                divisions.write(0, c_div_prov, Cell::U32(next_prov))?;
            }
            {
                let mut weather = store.table(TableId::WeatherRegions.index())?;
                let region_slot = step % SYNTHETIC_WEATHER_REGIONS;
                let active_flag = (step as usize) % c_weather_flags.len();
                for (flag_idx, &flag_col) in c_weather_flags.iter().enumerate() {
                    weather.write(region_slot, flag_col, Cell::U8(u8::from(flag_idx == active_flag)))?;
                }
            }
            {
                let mut radar = store.table(TableId::RadarCoverage.index())?;
                let group_slot = step % SYNTHETIC_RADAR_GROUPS;
                radar.write(group_slot, c_radar_radius, Cell::OptionalI64(Some(120 + i64::from(step % 12) * 15)))?;
            }
        }

        for &table in &tables {
            store.status(table.index(), Status::Complete, true, Some(at as i32), true)?;
        }
        store.end_hour(&mut sink)?;
        if at % BLOCK == BLOCK - 1 {
            store.end_block();
        }
    }
    if !SYNTHETIC_HOURS.is_multiple_of(BLOCK) {
        store.end_run(&mut sink)?;
    }
    let run = Run::new(0, sink.pages)?;
    let recording = Arc::new(MemoryRecording {
        bytes: sink.bytes,
        runs: vec![run],
        kinds: kinds.clone(),
    });
    let pages: Arc<dyn Pages> = recording;
    let timeline = Timeline::whole(&*pages)?;
    Ok(Units {
        name: name.to_owned(),
        pages,
        timeline,
        kinds: Arc::new(kinds),
    })
}

fn synthetic_unit_targets(turn: u32) -> Vec<UnitTarget> {
    let mut targets = Vec::with_capacity(64);
    for province in 1..=16u32 {
        let tx = (province - 1) % 8;
        let ty = (province - 1) / 8;
        let base_x = (tx * 4 + 2) as f32;
        let base_z = (ty * 4 + 2) as f32;
        for order in 0..4u32 {
            let slot_id = u64::from(province * 100 + order + if turn > 0 && turn % 8 == 0 && order == 3 { 10_000 + turn } else { 0 });
            let mesh = (province * 100 + order) as usize;
            let pos = [base_x + order as f32 * 0.25, 0.0, base_z];
            targets.push(UnitTarget {
                province,
                identity: slot_id,
                part: 0,
                order,
                occupant: slot_id,
                kind: UnitKind::Land,
                mesh,
                instance: ModelInstance {
                    position: pos,
                    scale: 1.0,
                    ..ModelInstance::default()
                },
                origin: pos,
            });
        }
    }
    targets
}

fn synthetic_gates() -> Gates {
    Gates {
        units: 450.0,
        ships: 450.0,
        arrows: 350.0,
        transport_scale: 1.0,
        scale_up: 4.0,
        scale_down: 4.0,
        ship_scale_down: 4.0,
        naval_movement_speed: 1.0,
        land_movement_speed: 1.0,
    }
}

fn synthetic_map_defines() -> MapDefines {
    MapDefines {
        tilt_lead: 30.0,
        heights: [50.0, 3000.0],
        outside: [200.0, 200.0],
        sun: [600.0, 848.0, 5000.0],
        moon: [600.0, 550.0],
        second_latitude: [100.0, 100.0],
        gradient_borders: [1.0, 0.0, 0.98, 0.973],
        shadows: [400.0, 50.0],
        fog: [400.0, 350.0],
        tree_fade: [250.0, 350.0],
        ambient: [[0.2, 0.2, 0.2]; 6],
        sun_diffuse: [1.0, 1.0, 1.0, 1.0],
        moon_diffuse: [0.5, 0.5, 1.0, 2.5],
        raid_icons: [10.0, 500.0],
        raid_icons_raid_mode: 1450.0,
        sun_specular: 1.0,
        cubemap: 1.0,
        country_names_cutoff: 275.0,
        gradient_field: FieldDefines {
            center: 2.0,
            country_thickness: [1.0, 4.0],
            country_area: [10.0, 100.0],
            strategic_thickness: 2.0,
            optimization_range: 10.0,
            navy_neutral: [128, 128, 128],
            mode_thickness_max: 4.0,
        },
        border_width: 1.75,
        border_fades: [[200.0, 300.0], [400.0, 500.0]],
        sprawl_cutoff: 235.0,
        map_objects_cutoff: 1050.0,
        railway_cutoff: 315.0,
        railway_cutoff_speed: 3.5,
    }
}

struct FixedTurnOverlay {
    fault: OverlayFault,
    fault_from_hour: Hour,
    last_built: Option<(BranchId, u64, Hour, u64)>,
    last_installed: Option<(BranchId, u64, Hour, Hour, u64)>,
}

impl FixedTurnOverlay {
    fn new(fault: OverlayFault, fault_from_hour: Hour) -> Self {
        Self {
            fault,
            fault_from_hour,
            last_built: None,
            last_installed: None,
        }
    }
}

impl Overlaying<NoProducts> for FixedTurnOverlay {
    fn ask(&mut self, ask: std::convert::Infallible) {
        match ask {}
    }

    fn ask_step(
        &mut self,
        _side: OverlayStep<'_>,
        _whole: bool,
        _lay: bool,
        _moved: Arc<viewer_unit_reads::counter_move::MovedHours>,
    ) -> bool {
        true
    }

    fn join(
        &mut self,
        _layers: &[Box<dyn Layer>],
        _perspective: &viewer_foundation::perspective::Choice,
        _branch: Option<BranchId>,
        _settling: Settling,
    ) -> bool {
        true
    }

    fn stepped(&mut self) {}

    fn stands_at(&self, hour: Hour) -> bool {
        self.last_installed.is_some_and(|(_, _, _, through, _)| through >= hour)
    }

    fn take(&mut self) -> Option<viewer_runtime::landed::Landed<std::convert::Infallible>> {
        None
    }

    fn reset(&mut self) {
        self.last_built = None;
        self.last_installed = None;
    }

    fn generation(&self) -> u64 {
        self.last_installed.map_or(0, |(_, gen_id, ..)| gen_id)
    }

    fn hour(&self) -> Option<Hour> {
        self.last_installed.map(|(_, _, _, through, _)| through)
    }

    fn loading(&self) -> &[String] {
        &[]
    }

    fn missed(&self) -> &[TableId] {
        &[]
    }

    fn refused(&self) -> bool {
        false
    }

    fn needs_reask(&self) -> bool {
        false
    }

    fn offered_stale(&self, _layers: LayerParts<'_>, _branch: Option<BranchId>) -> bool {
        false
    }

    fn fixed_turn_step(
        &mut self,
        step: OverlayStep<'_>,
        build_allowance: u32,
        install_allowance: u32,
    ) -> OverlayTurnOutcome {
        let Some(applied_hour) = step.applied else {
            return OverlayTurnOutcome {
                supported: true,
                stamp: OverlayTurnStamp {
                    branch: step.branch,
                    generation: Some(step.seek),
                    withheld_reason: Some("no applied hour yet".to_owned()),
                    ..OverlayTurnStamp::default()
                },
                ..OverlayTurnOutcome::default()
            };
        };

        let active_fault = if applied_hour >= self.fault_from_hour {
            self.fault.clone()
        } else {
            OverlayFault::None
        };

        if let OverlayFault::Missing(reason) = active_fault {
            return OverlayTurnOutcome {
                supported: true,
                stamp: OverlayTurnStamp {
                    branch: step.branch,
                    generation: Some(step.seek),
                    installed_hour: None,
                    drawn_hour: None,
                    valid_from: None,
                    valid_through: None,
                    withheld_reason: Some(reason),
                },
                ..OverlayTurnOutcome::default()
            };
        }

        let branch = match active_fault {
            OverlayFault::WrongBranch(wrong) => wrong,
            _ => step.branch.unwrap_or(DEFAULT_BRANCH),
        };
        let generation = match active_fault {
            OverlayFault::StaleGeneration(stale) => stale,
            _ => step.seek,
        };
        let effective_hour = match active_fault {
            OverlayFault::StaleLag(lag) => applied_hour.saturating_sub(lag),
            _ => applied_hour,
        };

        let drawn_layers = REQUIRED_LAYERS
            .iter()
            .filter(|&&name| step.layers.draws(name))
            .count() as u64;
        let plate_count = 16u64 + drawn_layers * 4;
        let plate_bytes = plate_count * 48;

        let mut outcome = OverlayTurnOutcome {
            supported: true,
            ..OverlayTurnOutcome::default()
        };

        if build_allowance > 0 {
            outcome.builds_admitted = 1;
            outcome.builds_completed = 1;
            self.last_built = Some((branch, generation, effective_hour, plate_count));
        } else {
            outcome.builds_carried = 1;
        }

        if install_allowance > 0 {
            if let Some((built_branch, built_gen, built_hour, plates)) = self.last_built {
                outcome.installs_admitted = 1;
                outcome.installs_completed = 1;
                outcome.draws = 1;
                outcome.instances = plates;
                outcome.uploads = 1;
                outcome.upload_bytes = plate_bytes;
                let valid_from = self
                    .last_installed
                    .filter(|&(b, g, _, prev_h, _)| b == built_branch && g == built_gen && prev_h == built_hour)
                    .map_or(built_hour, |(_, _, from, ..)| from);
                self.last_installed = Some((built_branch, built_gen, valid_from, built_hour, plates));
            }
        } else {
            outcome.installs_carried = 1;
        }

        if let Some((inst_branch, inst_gen, valid_from, inst_hour, _)) = self.last_installed {
            outcome.stamp = OverlayTurnStamp {
                branch: Some(inst_branch),
                generation: Some(inst_gen),
                installed_hour: Some(inst_hour),
                drawn_hour: Some(inst_hour),
                valid_from: Some(valid_from),
                valid_through: Some(inst_hour),
                withheld_reason: None,
            };
        }

        outcome
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameRecord {
    pub leg: Option<&'static str>,
    pub turn: FixedTurnTrace,
    pub actors: ActorTurnStats,
    pub placed_actors: usize,
}

#[derive(Clone, Debug)]
pub struct FixedTurnReport {
    pub scenario: String,
    pub fixture_hash: String,
    pub generator_version: &'static str,
    pub branch: BranchId,
    pub generation: u64,
    pub start_hour: Hour,
    pub paused: bool,
    pub stride_hours: Hour,
    pub max_lag_hours: i32,
    pub allowance: TurnAllowance,
    pub required_layers: Vec<String>,
    pub require_overlay: bool,
    pub frames: Vec<FrameRecord>,
}

impl FixedTurnReport {
    pub fn worst_layer_lag_hours(&self) -> Option<i32> {
        self.frames
            .iter()
            .filter_map(|frame| frame.turn.worst_layer_lag_hours)
            .max()
    }

    pub fn worst_overlay_lag_hours(&self) -> Option<i32> {
        self.frames
            .iter()
            .filter_map(|frame| frame.turn.worst_overlay_lag_hours)
            .max()
    }

    pub fn all_failures(&self) -> Vec<&TurnFailure> {
        self.frames
            .iter()
            .flat_map(|frame| frame.turn.failures.iter())
            .collect()
    }

    pub fn passed(&self) -> bool {
        self.frames.iter().all(|frame| frame.turn.failures.is_empty())
    }

    pub fn max_frame_draws(&self) -> u64 {
        self.frames
            .iter()
            .map(|frame| frame.turn.total_draws)
            .max()
            .unwrap_or(0)
    }

    pub fn total_draws(&self) -> u64 {
        self.frames.iter().map(|frame| frame.turn.total_draws).sum()
    }

    pub fn max_frame_upload_bytes(&self) -> u64 {
        self.frames
            .iter()
            .map(|frame| frame.turn.total_upload_bytes)
            .max()
            .unwrap_or(0)
    }

    pub fn total_upload_bytes(&self) -> u64 {
        self.frames
            .iter()
            .map(|frame| frame.turn.total_upload_bytes)
            .sum()
    }

    pub fn total_uploads(&self) -> u64 {
        self.frames
            .iter()
            .map(|frame| frame.turn.total_uploads)
            .sum()
    }

    pub fn actor_totals(&self) -> (usize, usize, usize) {
        let admitted = self.frames.iter().map(|frame| frame.actors.admitted).sum();
        let completed = self.frames.iter().map(|frame| frame.actors.completed).sum();
        let max_carried = self
            .frames
            .iter()
            .map(|frame| frame.actors.carried)
            .max()
            .unwrap_or(0);
        (admitted, completed, max_carried)
    }

    pub fn to_jsonl(&self) -> String {
        let mut lines = Vec::with_capacity(self.frames.len() + 2);
        let header = json!({
            "type": "header",
            "schema": 1,
            "scenario": self.scenario,
            "platform": std::env::consts::OS,
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "generator_version": self.generator_version,
            "fixture_hash": self.fixture_hash,
            "branch": self.branch,
            "generation": self.generation,
            "start_hour": self.start_hour,
            "turns": self.frames.len(),
            "paused": self.paused,
            "stride_hours": self.stride_hours,
            "max_lag_hours": self.max_lag_hours,
            "allowance": {
                "replay_advances": self.allowance.replay_advances,
                "compose_steps": self.allowance.compose_steps,
                "layer_builds": self.allowance.layer_builds,
                "layer_installs": self.allowance.layer_installs,
                "overlay_builds": self.allowance.overlay_builds,
                "overlay_installs": self.allowance.overlay_installs,
                "actor_candidate_visits": self.allowance.actor_candidate_visits,
                "layer_entity_limit": self.allowance.layer_entity_limit,
            },
            "required_layers": self.required_layers,
            "require_overlay": self.require_overlay,
        });
        lines.push(header.to_string());

        for frame in &self.frames {
            let t = &frame.turn;
            let row = json!({
                "type": "frame",
                "frame": t.frame,
                "leg": frame.leg,
                "branch": t.branch,
                "generation": t.generation,
                "requested_hour": t.requested_hour,
                "queue_head": t.queue_head,
                "last_step": t.last_step,
                "replay": lane_json(&t.replay),
                "compose": lane_json(&t.compose),
                "layers": t.layers.iter().map(lane_json).collect::<Vec<_>>(),
                "layer_installs": t.layer_installs.iter().map(lane_json).collect::<Vec<_>>(),
                "overlay": lane_json(&t.overlay),
                "overlay_install": lane_json(&t.overlay_install),
                "actors": {
                    "allowance": frame.actors.allowance,
                    "admitted": frame.actors.admitted,
                    "completed": frame.actors.completed,
                    "carried": frame.actors.carried,
                    "exhausted": frame.actors.exhausted,
                    "placed": frame.placed_actors,
                },
                "layer_stamps": t.layer_stamps.iter().map(stamp_json).collect::<Vec<_>>(),
                "overlay_stamp": t.overlay_stamp.as_ref().map(stamp_json),
                "worst_layer_lag_hours": t.worst_layer_lag_hours,
                "worst_overlay_lag_hours": t.worst_overlay_lag_hours,
                "worst_offending": t.worst_offending,
                "total_draws": t.total_draws,
                "total_instances": t.total_instances,
                "total_uploads": t.total_uploads,
                "total_upload_bytes": t.total_upload_bytes,
                "failures": t.failures.iter().map(failure_json).collect::<Vec<_>>(),
            });
            lines.push(row.to_string());
        }

        let (actor_admitted, actor_completed, actor_max_carried) = self.actor_totals();
        let summary = json!({
            "type": "summary",
            "scenario": self.scenario,
            "frames": self.frames.len(),
            "worst_layer_lag_hours": self.worst_layer_lag_hours(),
            "worst_overlay_lag_hours": self.worst_overlay_lag_hours(),
            "total_draws": self.total_draws(),
            "max_frame_draws": self.max_frame_draws(),
            "total_uploads": self.total_uploads(),
            "total_upload_bytes": self.total_upload_bytes(),
            "max_frame_upload_bytes": self.max_frame_upload_bytes(),
            "actor_total_admitted": actor_admitted,
            "actor_total_completed": actor_completed,
            "actor_max_carried": actor_max_carried,
            "failures_count": self.all_failures().len(),
            "passed": self.passed(),
        });
        lines.push(summary.to_string());
        lines.join("\n")
    }

    pub fn digest(&self) -> String {
        let mut hasher = Sha256::new();
        hasher.update(self.to_jsonl().as_bytes());
        format!("{:x}", hasher.finalize())
    }
}

fn lane_json(lane: &LaneTrace) -> Value {
    json!({
        "lane": lane.lane,
        "allowance": lane.allowance,
        "admitted": lane.admitted,
        "completed": lane.completed,
        "carried": lane.carried,
        "superseded": lane.superseded,
        "draws": lane.draws,
        "instances": lane.instances,
        "uploads": lane.uploads,
        "upload_bytes": lane.upload_bytes,
    })
}

fn stamp_json(stamp: &PublicationStamp) -> Value {
    json!({
        "name": stamp.name,
        "is_overlay": stamp.is_overlay,
        "branch": stamp.branch,
        "generation": stamp.generation,
        "requested_hour": stamp.requested_hour,
        "installed_hour": stamp.installed_hour,
        "drawn_hour": stamp.drawn_hour,
        "valid_from": stamp.valid_from,
        "valid_through": stamp.valid_through,
        "lag_hours": stamp.lag_hours,
        "withheld_reason": stamp.withheld_reason,
        "carried": stamp.carried,
    })
}

fn failure_json(failure: &TurnFailure) -> Value {
    json!({
        "kind": failure.kind.as_str(),
        "frame": failure.frame,
        "name": failure.name,
        "branch": failure.branch,
        "requested_hour": failure.requested_hour,
        "installed_hour": failure.installed_hour,
        "drawn_hour": failure.drawn_hour,
        "lag_hours": failure.lag_hours,
        "allowance": failure.allowance,
        "admitted": failure.admitted,
        "carried": failure.carried,
        "withheld_reason": failure.withheld_reason,
        "detail": failure.detail,
    })
}

pub fn fixture_hash(config: &RunConfig) -> String {
    let canonical = json!({
        "generator_version": GENERATOR_VERSION,
        "scenario": config.scenario.name(),
        "countries": SYNTHETIC_COUNTRIES,
        "provinces": SYNTHETIC_PROVINCES,
        "land_provinces": SYNTHETIC_LAND_PROVINCES,
        "states": SYNTHETIC_STATES,
        "weather_regions": SYNTHETIC_WEATHER_REGIONS,
        "radar_groups": SYNTHETIC_RADAR_GROUPS,
        "hours": SYNTHETIC_HOURS,
        "start_hour": config.start_hour,
        "turns": config.turns,
        "stride_hours": config.scenario.stride_hours(),
        "branch": config.branch,
        "generation": config.generation,
        "map_size": [MAP_WIDTH, MAP_HEIGHT],
        "viewport": VIEWPORT,
    });
    let mut hasher = Sha256::new();
    hasher.update(canonical.to_string().as_bytes());
    format!("{:x}", hasher.finalize())
}

pub fn run_fixed_turn_scenario(config: &RunConfig) -> io::Result<FixedTurnReport> {
    let (map, meshes, bounds) = synthetic_map_and_borders();
    let map = Arc::new(map);
    let meshes = Arc::new(meshes);
    let intel_cells = IntelCells::new(&map).map(|cells| Arc::new(intel::Content::new(cells, SYNTHETIC_PROVINCES))).map_err(|error| error.to_string());
    let fog_content = synthetic_fog_content();
    let political_content = Arc::new(political::Content::new(Arc::clone(&map), Arc::clone(&meshes)));

    let units = build_synthetic_recording(config.scenario.name())?;
    let playhead_settings = PlayheadSettings {
        step_threads: 1,
        fetch_threads: 1,
        ahead: 2,
        ring: 4,
        speed: 1440.0,
        rate: 60.0,
        entering: None,
    };
    let entry = open_private(units, playhead_settings, Side::Map)?;

    let map_size = MapSize { width: MAP_WIDTH, height: MAP_HEIGHT };
    let map_defines = synthetic_map_defines();
    let default_placement = Placement {
        center: [MAP_WIDTH as f32 * 0.5, MAP_HEIGHT as f32 * 0.5],
        height: 80.0,
        pose: Pose::Map,
    };
    let flight = Flight { start: [24.0, 16.0], height: 80.0 };

    let initial_view = View {
        camera_height: default_placement.height,
        camera: Some(default_placement),
        viewport: VIEWPORT,
        ..View::default()
    };

    let layers: Vec<Box<dyn Layer>> = vec![
        Box::new(Political::new(political_content)),
        Box::new(Vision::new(fog_content)),
        Box::new(intel::Intel::new(intel_cells)),
        Box::new(Weather::for_branch(config.branch)),
        Box::new(Radar::new()),
    ];

    let mut side: MapSide<NoProducts> = MapSide::new(Arc::clone(&entry), layers, initial_view)?;
    side.set_branch(config.branch);
    let mut installers = side.take_installs();
    side.set_overlay(Box::new(FixedTurnOverlay::new(
        config.overlay_fault.clone(),
        config.overlay_fault_from_hour,
    )));

    let warm_required: Vec<String> = REQUIRED_LAYERS.iter().map(|&name| name.to_owned()).collect();
    let warm = side.warm_up_fixed_turn(
        config.branch,
        config.generation,
        config.start_hour,
        &mut installers,
        warm_required,
        true,
    )?;
    if !warm.failures.is_empty() {
        return Err(io::Error::other(format!(
            "warm-up failed to reach exact coverage at hour {}: {:?}",
            config.start_hour, warm.failures
        )));
    }

    let mut unit_history = UnitHistory::default();
    unit_history.set(synthetic_unit_targets(0), Arc::clone(&bounds), false);
    let mut buildings = BuildingHistory::default();
    let gates = synthetic_gates();
    let mut standing_actors = 0usize;

    let mut frames = Vec::with_capacity(config.turns as usize);
    for frame_idx in 0..u64::from(config.turns) {
        let requested_hour = config.start_hour + config.scenario.stride_hours() * frame_idx as i32;
        let (leg, placement) = match config.scenario {
            ScenarioKind::MapTopSpeed => (None, default_placement),
            ScenarioKind::MapFlightPaused | ScenarioKind::MapFlightPlaying => {
                let (leg, placement) = flight.at_turn(frame_idx as u32, config.turns, MAP_WIDTH as f32);
                (Some(leg), placement)
            }
        };

        let mut view = side.view().clone();
        view.camera = Some(placement);
        view.camera_height = placement.height;
        view.viewport = VIEWPORT;
        side.set_view(view)?;

        if frame_idx > 0 && frame_idx % 8 == 0 {
            unit_history.set(synthetic_unit_targets(frame_idx as u32), Arc::clone(&bounds), false);
        }

        let request = FixedTurnRequest {
            frame: frame_idx,
            branch: config.branch,
            generation: config.generation,
            requested_hour,
            paused: config.scenario.paused(),
            max_lag_hours: config.scenario.max_lag_hours(),
            allowance: config.allowance,
            layer_overrides: config
                .per_turn_overrides
                .get(&frame_idx)
                .cloned()
                .unwrap_or_default(),
            required_layers: config.required_layers.clone(),
            require_overlay: config.require_overlay,
            forced_extra_units: config
                .per_turn_forced_extra
                .get(&frame_idx)
                .cloned()
                .unwrap_or_default(),
        };

        let turn_trace = side.step_fixed_turn(&request, &mut installers)?;

        let camera = Camera {
            center: placement.center,
            height: placement.height,
            map: map_size,
            defines: map_defines,
            pose: placement.pose,
        };
        let actor_guard = begin_fixed(config.allowance);
        let models = unit_history.update_models(
            camera,
            VIEWPORT,
            frame_idx as f32 * (1.0 / 60.0),
            gates,
            i32::MAX,
            &mut buildings,
            false,
        );
        let actors = actor_guard.finish().unwrap_or(ActorTurnStats {
            allowance: config.allowance.actor_candidate_visits,
            ..ActorTurnStats::default()
        });
        if let Some(standing) = &models.units.standing {
            standing_actors = standing.len();
        }
        let placed_actors = standing_actors.max(models.units.moved.len());

        frames.push(FrameRecord {
            leg,
            turn: turn_trace,
            actors,
            placed_actors,
        });
    }

    Ok(FixedTurnReport {
        scenario: config.scenario.name().to_owned(),
        fixture_hash: fixture_hash(config),
        generator_version: GENERATOR_VERSION,
        branch: config.branch,
        generation: config.generation,
        start_hour: config.start_hour,
        paused: config.scenario.paused(),
        stride_hours: config.scenario.stride_hours(),
        max_lag_hours: config.scenario.max_lag_hours(),
        allowance: config.allowance,
        required_layers: config.required_layers.clone(),
        require_overlay: config.require_overlay,
        frames,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::{ffi::OsString, path::Path};
    use viewer_layer_core::playhead_host::fixed_turn::TurnFailureKind;

    const PERF_INPUT: &str = "BATTLEPLAN_PERF_INPUT";
    const PERF_OUTPUT: &str = "BATTLEPLAN_PERF_OUTPUT";
    const PERF_SCHEMA: u32 = 1;
    const TOP_SPEED_TEST: &str = "playback_cost::fixed_turn::tests::map_top_speed_repeated_trace_is_identical_and_within_24h_ceiling";
    const FLIGHT_TEST: &str = "playback_cost::fixed_turn::tests::map_flight_paused_and_playing_traces_are_identical_and_cover_all_legs";

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PerfFixture {
        generator_version: String,
        profile: String,
        countries: u32,
        provinces: u32,
        land_provinces: u32,
        states: u32,
        weather_regions: u32,
        radar_groups: u32,
        hours: u32,
        start_hour: Hour,
        branch: BranchId,
        generation: u64,
        map_width: u32,
        map_height: u32,
        viewport: [u32; 2],
        actor_targets: u32,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PerfAllowances {
        replay_advances: u32,
        compose_steps: u32,
        layer_builds: u32,
        layer_installs: u32,
        overlay_builds: u32,
        overlay_installs: u32,
        actor_candidate_visits: usize,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PerfItemBoundaries {
        replay: String,
        compose: String,
        layer_build: String,
        layer_install: String,
        overlay_build: String,
        overlay_install: String,
        actors: String,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct TopSpeedSchedule {
        turns: u32,
        paused: bool,
        stride_hours: Hour,
        clock_hz: u32,
        dependency_order: Vec<String>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct TopSpeedCoverage {
        required_layers: Vec<String>,
        require_overlay: bool,
        require_all_lanes_traversed: bool,
        max_layer_lag_hours: i32,
        max_overlay_lag_hours: i32,
        reject_missing_required: bool,
        reject_cross_branch: bool,
        reject_stale_generation: bool,
        reject_future_only: bool,
        reject_carried_layer: bool,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct TopSpeedCase {
        schema: u32,
        scenario: String,
        fixture_hash: String,
        run: String,
        revision: String,
        profile: String,
        fixture: PerfFixture,
        schedule: TopSpeedSchedule,
        allowances: PerfAllowances,
        item_boundaries: PerfItemBoundaries,
        coverage: TopSpeedCoverage,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PerfFlight {
        start: [f32; 2],
        height: f32,
        climb_to: f32,
        short_turns: u32,
        legs: Vec<String>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FlightSchedule {
        turns: u32,
        clock_hz: u32,
        dependency_order: Vec<String>,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FlightVariant {
        paused: bool,
        stride_hours: Hour,
        max_layer_lag_hours: i32,
        max_overlay_lag_hours: i32,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FlightCoverage {
        required_layers: Vec<String>,
        require_overlay: bool,
        require_all_legs: bool,
        require_high_altitude_actor_cull: bool,
        reject_missing_required: bool,
        reject_cross_branch: bool,
        reject_stale_generation: bool,
        reject_future_only: bool,
        reject_carried_layer: bool,
    }

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct FlightCase {
        schema: u32,
        scenario: String,
        fixture_hash: String,
        run: String,
        revision: String,
        profile: String,
        fixture: PerfFixture,
        flight: PerfFlight,
        schedule: FlightSchedule,
        variants: BTreeMap<String, FlightVariant>,
        allowances: PerfAllowances,
        item_boundaries: PerfItemBoundaries,
        coverage: FlightCoverage,
    }

    fn perf_env_var(name: &str) -> Option<OsString> {
        std::env::var_os(name).filter(|value| !value.is_empty())
    }

    fn validate_fixture(fixture: &PerfFixture) {
        assert_eq!(
            fixture.generator_version, GENERATOR_VERSION,
            "unsupported fixture generator_version {}",
            fixture.generator_version
        );
        assert_eq!(fixture.profile, "mod-synthetic", "unsupported fixture profile {}", fixture.profile);
        assert_eq!(fixture.countries, SYNTHETIC_COUNTRIES, "unsupported fixture countries {}", fixture.countries);
        assert_eq!(fixture.provinces, SYNTHETIC_PROVINCES, "unsupported fixture provinces {}", fixture.provinces);
        assert_eq!(
            fixture.land_provinces, SYNTHETIC_LAND_PROVINCES,
            "unsupported fixture land_provinces {}",
            fixture.land_provinces
        );
        assert_eq!(fixture.states, SYNTHETIC_STATES, "unsupported fixture states {}", fixture.states);
        assert_eq!(
            fixture.weather_regions, SYNTHETIC_WEATHER_REGIONS,
            "unsupported fixture weather_regions {}",
            fixture.weather_regions
        );
        assert_eq!(
            fixture.radar_groups, SYNTHETIC_RADAR_GROUPS,
            "unsupported fixture radar_groups {}",
            fixture.radar_groups
        );
        assert_eq!(fixture.hours, SYNTHETIC_HOURS, "unsupported fixture hours {}", fixture.hours);
        assert_eq!(fixture.map_width, MAP_WIDTH, "unsupported fixture map_width {}", fixture.map_width);
        assert_eq!(fixture.map_height, MAP_HEIGHT, "unsupported fixture map_height {}", fixture.map_height);
        assert_eq!(fixture.viewport, VIEWPORT, "unsupported fixture viewport {:?}", fixture.viewport);
        assert_eq!(fixture.actor_targets, 64, "unsupported fixture actor_targets {}", fixture.actor_targets);
    }

    fn validate_boundaries(boundaries: &PerfItemBoundaries) {
        for (name, text) in [
            ("replay", &boundaries.replay),
            ("compose", &boundaries.compose),
            ("layer_build", &boundaries.layer_build),
            ("layer_install", &boundaries.layer_install),
            ("overlay_build", &boundaries.overlay_build),
            ("overlay_install", &boundaries.overlay_install),
            ("actors", &boundaries.actors),
        ] {
            assert!(!text.trim().is_empty(), "item_boundaries.{name} must be declared");
        }
    }

    fn to_turn_allowance(allowances: &PerfAllowances) -> TurnAllowance {
        TurnAllowance {
            replay_advances: allowances.replay_advances,
            compose_steps: allowances.compose_steps,
            layer_builds: allowances.layer_builds,
            layer_installs: allowances.layer_installs,
            overlay_builds: allowances.overlay_builds,
            overlay_installs: allowances.overlay_installs,
            actor_candidate_visits: allowances.actor_candidate_visits,
            layer_entity_limit: None,
        }
    }

    fn runner_lanes_json(frame: &FrameRecord) -> Vec<Value> {
        let t = &frame.turn;
        let mut lanes = Vec::with_capacity(t.layers.len() + 5);
        lanes.push(json!({
            "name": "replay",
            "allowance": t.replay.allowance,
            "admitted": t.replay.admitted,
            "completed": t.replay.completed,
            "carried": t.replay.carried,
            "superseded": t.replay.superseded,
        }));
        lanes.push(json!({
            "name": "compose",
            "allowance": t.compose.allowance,
            "admitted": t.compose.admitted,
            "completed": t.compose.completed,
            "carried": t.compose.carried,
            "superseded": t.compose.superseded,
        }));
        for (build, install) in t.layers.iter().zip(&t.layer_installs) {
            let layer_name = build.lane.strip_prefix("layer:").unwrap_or(&build.lane);
            let stamp = t.layer_stamps.iter().find(|s| s.name == layer_name);
            let mut entry = serde_json::Map::new();
            entry.insert("name".to_owned(), json!(build.lane));
            entry.insert("draws".to_owned(), json!(install.draws));
            entry.insert("upload_bytes".to_owned(), json!(install.upload_bytes));
            entry.insert("uploads".to_owned(), json!(install.uploads));
            entry.insert("instances".to_owned(), json!(install.instances));
            if let Some(lag) = stamp.and_then(|s| s.lag_hours) {
                entry.insert("worst_layer_lag_hours".to_owned(), json!(lag));
            }
            entry.insert("admitted".to_owned(), json!(build.admitted));
            entry.insert("completed".to_owned(), json!(build.completed));
            entry.insert("carried".to_owned(), json!(build.carried.saturating_add(install.carried)));
            entry.insert("install_admitted".to_owned(), json!(install.admitted));
            entry.insert("install_completed".to_owned(), json!(install.completed));
            entry.insert("drawn_hour".to_owned(), json!(stamp.and_then(|s| s.drawn_hour)));
            entry.insert("installed_hour".to_owned(), json!(stamp.and_then(|s| s.installed_hour)));
            lanes.push(Value::Object(entry));
        }
        lanes.push(json!({
            "name": t.overlay.lane,
            "allowance": t.overlay.allowance,
            "admitted": t.overlay.admitted,
            "completed": t.overlay.completed,
            "carried": t.overlay.carried,
            "superseded": t.overlay.superseded,
        }));
        {
            let mut entry = serde_json::Map::new();
            entry.insert("name".to_owned(), json!(t.overlay_install.lane));
            entry.insert("draws".to_owned(), json!(t.overlay_install.draws));
            entry.insert("upload_bytes".to_owned(), json!(t.overlay_install.upload_bytes));
            entry.insert("uploads".to_owned(), json!(t.overlay_install.uploads));
            entry.insert("instances".to_owned(), json!(t.overlay_install.instances));
            if let Some(lag) = t.overlay_stamp.as_ref().and_then(|s| s.lag_hours) {
                entry.insert("worst_overlay_lag_hours".to_owned(), json!(lag));
            }
            entry.insert("admitted".to_owned(), json!(t.overlay_install.admitted));
            entry.insert("completed".to_owned(), json!(t.overlay_install.completed));
            entry.insert("carried".to_owned(), json!(t.overlay_install.carried));
            entry.insert("drawn_hour".to_owned(), json!(t.overlay_stamp.as_ref().and_then(|s| s.drawn_hour)));
            entry.insert("installed_hour".to_owned(), json!(t.overlay_stamp.as_ref().and_then(|s| s.installed_hour)));
            lanes.push(Value::Object(entry));
        }
        lanes.push(json!({
            "name": "actors",
            "allowance": frame.actors.allowance,
            "admitted": frame.actors.admitted,
            "completed": frame.actors.completed,
            "carried": frame.actors.carried,
            "exhausted": frame.actors.exhausted,
            "placed": frame.placed_actors,
        }));
        lanes
    }

    fn runner_frame_json(variant: Option<&str>, frame: &FrameRecord) -> Value {
        let t = &frame.turn;
        let worst_layer_lag = t
            .worst_layer_lag_hours
            .expect("passed fixed-turn frame must record worst_layer_lag_hours");
        let worst_overlay_lag = t
            .worst_overlay_lag_hours
            .expect("passed fixed-turn frame must record worst_overlay_lag_hours");
        let mut record = serde_json::Map::new();
        record.insert("record".to_owned(), json!("frame"));
        if let Some(variant) = variant {
            record.insert("variant".to_owned(), json!(variant));
        }
        record.insert("phase".to_owned(), json!("turn"));
        record.insert("ordinal".to_owned(), json!(t.frame));
        if let Some(leg) = frame.leg {
            record.insert("leg".to_owned(), json!(leg));
        }
        record.insert("requested_hour".to_owned(), json!(t.requested_hour));
        record.insert("branch".to_owned(), json!(t.branch));
        record.insert("generation".to_owned(), json!(t.generation));
        record.insert("queue_head".to_owned(), json!(t.queue_head));
        record.insert("last_step".to_owned(), json!(t.last_step));
        record.insert("worst_offending".to_owned(), json!(t.worst_offending));
        record.insert(
            "counts".to_owned(),
            json!({
                "draws": t.total_draws,
                "upload_bytes": t.total_upload_bytes,
                "worst_layer_lag_hours": worst_layer_lag,
                "worst_overlay_lag_hours": worst_overlay_lag,
                "uploads": t.total_uploads,
                "instances": t.total_instances,
                "actor_admitted": frame.actors.admitted,
                "actor_completed": frame.actors.completed,
                "actor_carried": frame.actors.carried,
            }),
        );
        record.insert("lanes".to_owned(), Value::Array(runner_lanes_json(frame)));
        Value::Object(record)
    }

    fn variant_summary_json(report: &FixedTurnReport) -> Value {
        let (actor_admitted, actor_completed, actor_max_carried) = report.actor_totals();
        json!({
            "turns": report.frames.len(),
            "worst_layer_lag_hours": report.worst_layer_lag_hours(),
            "worst_overlay_lag_hours": report.worst_overlay_lag_hours(),
            "total_draws": report.total_draws(),
            "max_frame_draws": report.max_frame_draws(),
            "total_uploads": report.total_uploads(),
            "total_upload_bytes": report.total_upload_bytes(),
            "max_frame_upload_bytes": report.max_frame_upload_bytes(),
            "actor_total_admitted": actor_admitted,
            "actor_total_completed": actor_completed,
            "actor_max_carried": actor_max_carried,
        })
    }

    fn write_runner_report(output: &OsString, records: &[Value]) {
        let lines: String = records.iter().map(|record| format!("{record}\n")).collect();
        std::fs::write(output, lines).unwrap_or_else(|error| {
            panic!(
                "{PERF_OUTPUT} {} cannot be written: {error}",
                Path::new(output).display()
            )
        });
    }

    fn assert_top_speed_report(report: &FixedTurnReport, expected_turns: usize, max_layer_lag: i32, max_overlay_lag: i32) {
        assert_eq!(report.frames.len(), expected_turns);
        assert!(report.passed(), "unexpected failures: {:?}", report.all_failures());
        assert!(report.worst_layer_lag_hours().unwrap() <= max_layer_lag);
        assert!(report.worst_overlay_lag_hours().unwrap() <= max_overlay_lag);

        let replay_steps: u64 = report.frames.iter().map(|f| f.turn.replay.admitted).sum();
        assert!(
            replay_steps >= expected_turns.saturating_sub(1) as u64,
            "replay lane must advance across top-speed frames"
        );
        for layer_name in &report.required_layers {
            let builds: u64 = report
                .frames
                .iter()
                .flat_map(|f| &f.turn.layers)
                .filter(|l| l.lane == format!("layer:{layer_name}"))
                .map(|l| l.admitted)
                .sum();
            assert!(builds >= expected_turns as u64, "layer {layer_name} must be traversed");
        }
        assert!(report.total_uploads() > 0, "required layers must publish uploads");
        assert!(report.total_upload_bytes() > 0, "required layers must report upload bytes");
        assert!(report.total_draws() > 0, "required layers must report draw commands");

        let (actor_admitted, actor_completed, actor_max_carried) = report.actor_totals();
        assert!(actor_admitted >= 64, "actor lane must visit candidates across turns");
        assert!(actor_completed >= 64, "actor lane must complete creations");
        assert!(actor_max_carried > 0, "32-candidate cap must carry unfinished actors on turn 0");
        assert!(
            report.frames.iter().all(|f| f.actors.admitted <= report.allowance.actor_candidate_visits),
            "no turn may exceed the actor-candidate visit allowance"
        );
    }

    fn assert_flight_variant_report(
        report: &FixedTurnReport,
        expected_turns: usize,
        paused: bool,
        max_layer_lag: i32,
        max_overlay_lag: i32,
    ) {
        assert_eq!(report.frames.len(), expected_turns);
        assert!(report.passed(), "{} unexpected failures: {:?}", report.scenario, report.all_failures());

        let mut legs = Vec::new();
        for frame in &report.frames {
            let leg = frame.leg.expect("flight frame carries leg name");
            if legs.last() != Some(&leg) {
                legs.push(leg);
            }
        }
        assert_eq!(legs, ["tilted", "pan", "turn", "climb", "high"]);

        if paused {
            assert_eq!(report.worst_layer_lag_hours(), Some(0));
            assert_eq!(report.worst_overlay_lag_hours(), Some(0));
        } else {
            assert!(report.worst_layer_lag_hours().unwrap() <= max_layer_lag);
            assert!(report.worst_overlay_lag_hours().unwrap() <= max_overlay_lag);
        }

        let high_frames: Vec<_> = report.frames.iter().filter(|f| f.leg == Some("high")).collect();
        assert!(!high_frames.is_empty());
        assert!(
            high_frames.iter().all(|f| f.actors.admitted == 0),
            "high-altitude cull leg must admit zero unit candidates"
        );
    }

    #[test]
    fn map_top_speed_repeated_trace_is_identical_and_within_24h_ceiling() {
        match (perf_env_var(PERF_INPUT), perf_env_var(PERF_OUTPUT)) {
            (Some(_), None) => panic!("{PERF_OUTPUT} is not set: a perf run passes both {PERF_INPUT} and {PERF_OUTPUT}"),
            (None, Some(_)) => panic!("{PERF_INPUT} is not set: a perf run passes both {PERF_INPUT} and {PERF_OUTPUT}"),
            (Some(input), Some(output)) => {
                let input = input.into_string().unwrap_or_else(|_| panic!("{PERF_INPUT} is not UTF-8"));
                let case: TopSpeedCase = serde_json::from_str(&input)
                    .unwrap_or_else(|error| panic!("{PERF_INPUT} is not a map-top-speed perf case: {error}"));
                assert_eq!(case.schema, PERF_SCHEMA, "perf case schema {} != {PERF_SCHEMA}", case.schema);
                assert_eq!(case.scenario, "map-top-speed", "wrong scenario {}", case.scenario);
                validate_fixture(&case.fixture);
                validate_boundaries(&case.item_boundaries);
                assert!(case.schedule.turns > 0, "schedule.turns must be positive");
                assert!(!case.schedule.paused, "map-top-speed must not be paused");
                assert_eq!(case.schedule.stride_hours, STRIDE_HOURS, "unsupported stride_hours {}", case.schedule.stride_hours);
                assert_eq!(case.schedule.clock_hz, 60, "unsupported clock_hz {}", case.schedule.clock_hz);
                assert_eq!(
                    case.schedule.dependency_order,
                    ["replay", "compose", "layers", "overlay", "install_draw", "actors"]
                );
                assert!(case.coverage.require_all_lanes_traversed);
                assert!(case.coverage.reject_missing_required);
                assert!(case.coverage.reject_cross_branch);
                assert!(case.coverage.reject_stale_generation);
                assert!(case.coverage.reject_future_only);
                assert!(case.coverage.reject_carried_layer);

                let mut config = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
                config.turns = case.schedule.turns;
                config.start_hour = case.fixture.start_hour;
                config.branch = case.fixture.branch;
                config.generation = case.fixture.generation;
                config.allowance = to_turn_allowance(&case.allowances);
                config.required_layers = case.coverage.required_layers.clone();
                config.require_overlay = case.coverage.require_overlay;

                let report = run_fixed_turn_scenario(&config).unwrap();
                assert_top_speed_report(
                    &report,
                    case.schedule.turns as usize,
                    case.coverage.max_layer_lag_hours,
                    case.coverage.max_overlay_lag_hours,
                );

                let header = json!({
                    "record": "header",
                    "schema": PERF_SCHEMA,
                    "scenario": case.scenario,
                    "test": TOP_SPEED_TEST,
                    "fixture_hash": case.fixture_hash,
                    "run": case.run,
                    "revision": case.revision,
                    "profile": case.profile,
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "generator_version": GENERATOR_VERSION,
                    "datasets": [],
                });
                let (actor_admitted, actor_completed, actor_max_carried) = report.actor_totals();
                let coverage = json!({
                    "record": "coverage",
                    "complete": true,
                    "frames": { "turn": report.frames.len() },
                    "required_layers": report.required_layers,
                    "require_overlay": report.require_overlay,
                    "worst_layer_lag_hours": report.worst_layer_lag_hours(),
                    "worst_overlay_lag_hours": report.worst_overlay_lag_hours(),
                    "total_draws": report.total_draws(),
                    "total_uploads": report.total_uploads(),
                    "total_upload_bytes": report.total_upload_bytes(),
                    "actor_total_admitted": actor_admitted,
                    "actor_total_completed": actor_completed,
                    "actor_max_carried": actor_max_carried,
                });
                let mut records = Vec::with_capacity(report.frames.len() + 2);
                records.push(header);
                for frame in &report.frames {
                    records.push(runner_frame_json(None, frame));
                }
                records.push(coverage);
                write_runner_report(&output, &records);
            }
            (None, None) => {
                let config = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
                let first = run_fixed_turn_scenario(&config).unwrap();
                let second = run_fixed_turn_scenario(&config).unwrap();

                assert_eq!(first.to_jsonl(), second.to_jsonl(), "repeated fixed-turn traces must be identical");
                assert_eq!(first.digest(), second.digest());
                assert_top_speed_report(&first, FIXED_TURNS as usize, 24, 24);

                let (actor_admitted, actor_completed, actor_max_carried) = first.actor_totals();
                eprintln!(
                    "PERF_COUNT map-top-speed digest={} frames={} worst_layer_lag_h={:?} worst_overlay_lag_h={:?} total_draws={} max_frame_draws={} total_uploads={} total_upload_bytes={} max_frame_upload_bytes={} actor_admitted={} actor_completed={} actor_max_carried={}",
                    first.digest(),
                    first.frames.len(),
                    first.worst_layer_lag_hours(),
                    first.worst_overlay_lag_hours(),
                    first.total_draws(),
                    first.max_frame_draws(),
                    first.total_uploads(),
                    first.total_upload_bytes(),
                    first.max_frame_upload_bytes(),
                    actor_admitted,
                    actor_completed,
                    actor_max_carried,
                );
            }
        }
    }

    #[test]
    fn map_flight_paused_and_playing_traces_are_identical_and_cover_all_legs() {
        match (perf_env_var(PERF_INPUT), perf_env_var(PERF_OUTPUT)) {
            (Some(_), None) => panic!("{PERF_OUTPUT} is not set: a perf run passes both {PERF_INPUT} and {PERF_OUTPUT}"),
            (None, Some(_)) => panic!("{PERF_INPUT} is not set: a perf run passes both {PERF_INPUT} and {PERF_OUTPUT}"),
            (Some(input), Some(output)) => {
                let input = input.into_string().unwrap_or_else(|_| panic!("{PERF_INPUT} is not UTF-8"));
                let case: FlightCase = serde_json::from_str(&input)
                    .unwrap_or_else(|error| panic!("{PERF_INPUT} is not a map-flight perf case: {error}"));
                assert_eq!(case.schema, PERF_SCHEMA, "perf case schema {} != {PERF_SCHEMA}", case.schema);
                assert_eq!(case.scenario, "map-flight", "wrong scenario {}", case.scenario);
                validate_fixture(&case.fixture);
                validate_boundaries(&case.item_boundaries);
                assert_eq!(case.flight.start, [24.0, 16.0], "unsupported flight.start {:?}", case.flight.start);
                assert_eq!(case.flight.height, 80.0, "unsupported flight.height {}", case.flight.height);
                assert_eq!(case.flight.climb_to, 600.0, "unsupported flight.climb_to {}", case.flight.climb_to);
                assert_eq!(case.flight.short_turns, case.schedule.turns, "flight.short_turns must match schedule.turns");
                assert_eq!(case.flight.legs, ["tilted", "pan", "turn", "climb", "high"]);
                assert!(case.schedule.turns > 0, "schedule.turns must be positive");
                assert_eq!(case.schedule.clock_hz, 60, "unsupported clock_hz {}", case.schedule.clock_hz);
                assert_eq!(
                    case.schedule.dependency_order,
                    ["replay", "compose", "layers", "overlay", "install_draw", "actors"]
                );
                assert!(case.coverage.require_all_legs);
                assert!(case.coverage.require_high_altitude_actor_cull);
                assert!(case.coverage.reject_missing_required);
                assert!(case.coverage.reject_cross_branch);
                assert!(case.coverage.reject_stale_generation);
                assert!(case.coverage.reject_future_only);
                assert!(case.coverage.reject_carried_layer);

                let variant_names: Vec<&str> = case.variants.keys().map(String::as_str).collect();
                assert_eq!(variant_names, ["paused", "playing"], "unsupported map-flight variants {variant_names:?}");

                let header = json!({
                    "record": "header",
                    "schema": PERF_SCHEMA,
                    "scenario": case.scenario,
                    "test": FLIGHT_TEST,
                    "fixture_hash": case.fixture_hash,
                    "run": case.run,
                    "revision": case.revision,
                    "profile": case.profile,
                    "os": std::env::consts::OS,
                    "arch": std::env::consts::ARCH,
                    "generator_version": GENERATOR_VERSION,
                    "datasets": [],
                });
                let mut records = Vec::with_capacity(case.schedule.turns as usize * 2 + 2);
                records.push(header);
                let mut coverage_frames = serde_json::Map::new();
                let mut variant_summaries = serde_json::Map::new();

                for (variant_name, kind) in [
                    ("paused", ScenarioKind::MapFlightPaused),
                    ("playing", ScenarioKind::MapFlightPlaying),
                ] {
                    let variant = &case.variants[variant_name];
                    assert_eq!(variant.paused, kind.paused(), "variant {variant_name} paused mismatch");
                    assert_eq!(variant.stride_hours, kind.stride_hours(), "variant {variant_name} stride_hours mismatch");

                    let mut config = RunConfig::for_scenario(kind);
                    config.turns = case.schedule.turns;
                    config.start_hour = case.fixture.start_hour;
                    config.branch = case.fixture.branch;
                    config.generation = case.fixture.generation;
                    config.allowance = to_turn_allowance(&case.allowances);
                    config.required_layers = case.coverage.required_layers.clone();
                    config.require_overlay = case.coverage.require_overlay;

                    let report = run_fixed_turn_scenario(&config).unwrap();
                    assert_flight_variant_report(
                        &report,
                        case.schedule.turns as usize,
                        variant.paused,
                        variant.max_layer_lag_hours,
                        variant.max_overlay_lag_hours,
                    );
                    for frame in &report.frames {
                        records.push(runner_frame_json(Some(variant_name), frame));
                    }
                    coverage_frames.insert(variant_name.to_owned(), json!({ "turn": report.frames.len() }));
                    variant_summaries.insert(variant_name.to_owned(), variant_summary_json(&report));
                }

                records.push(json!({
                    "record": "coverage",
                    "complete": true,
                    "frames": Value::Object(coverage_frames),
                    "required_layers": case.coverage.required_layers,
                    "require_overlay": case.coverage.require_overlay,
                    "legs": case.flight.legs,
                    "variants": Value::Object(variant_summaries),
                }));
                write_runner_report(&output, &records);
            }
            (None, None) => {
                for scenario in [ScenarioKind::MapFlightPaused, ScenarioKind::MapFlightPlaying] {
                    let config = RunConfig::for_scenario(scenario);
                    let first = run_fixed_turn_scenario(&config).unwrap();
                    let second = run_fixed_turn_scenario(&config).unwrap();
                    assert_eq!(first.to_jsonl(), second.to_jsonl(), "{} trace must be identical", scenario.name());
                    assert_flight_variant_report(
                        &first,
                        FIXED_TURNS as usize,
                        scenario.paused(),
                        scenario.max_lag_hours(),
                        scenario.max_lag_hours(),
                    );

                    let (actor_admitted, actor_completed, actor_max_carried) = first.actor_totals();
                    eprintln!(
                        "PERF_COUNT {} digest={} frames={} worst_layer_lag_h={:?} worst_overlay_lag_h={:?} total_draws={} max_frame_draws={} total_uploads={} total_upload_bytes={} max_frame_upload_bytes={} actor_admitted={} actor_completed={} actor_max_carried={}",
                        scenario.name(),
                        first.digest(),
                        first.frames.len(),
                        first.worst_layer_lag_hours(),
                        first.worst_overlay_lag_hours(),
                        first.total_draws(),
                        first.max_frame_draws(),
                        first.total_uploads(),
                        first.total_upload_bytes(),
                        first.max_frame_upload_bytes(),
                        actor_admitted,
                        actor_completed,
                        actor_max_carried,
                    );
                }
            }
        }
    }

    #[test]
    fn carried_layer_and_forced_extra_unit_produce_named_failures() {
        let mut carried_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        carried_cfg.turns = 4;
        carried_cfg.per_turn_overrides.insert(
            1,
            BTreeMap::from([(
                "weather".to_owned(),
                LayerAllowanceOverride { builds: None, installs: Some(0) },
            )]),
        );
        let carried_report = run_fixed_turn_scenario(&carried_cfg).unwrap();
        assert!(!carried_report.passed());
        let carried_fail = carried_report
            .all_failures()
            .into_iter()
            .find(|f| f.kind == TurnFailureKind::CarriedLayer && f.name == "weather")
            .expect("must report CarriedLayer for weather");
        assert_eq!(carried_fail.frame, 1);
        assert_eq!(carried_fail.requested_hour, START_HOUR + STRIDE_HOURS);
        assert_eq!(carried_fail.drawn_hour, Some(START_HOUR));
        assert_eq!(carried_fail.carried, 1);

        let mut extra_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        extra_cfg.turns = 3;
        extra_cfg.per_turn_forced_extra.insert(
            1,
            vec![ForcedExtraUnit { lane: "layer:political".to_owned(), extra: 1 }],
        );
        let extra_report = run_fixed_turn_scenario(&extra_cfg).unwrap();
        assert!(!extra_report.passed());
        let extra_fail = extra_report
            .all_failures()
            .into_iter()
            .find(|f| f.kind == TurnFailureKind::AllowanceExceeded && f.name == "layer:political")
            .expect("must report AllowanceExceeded for layer:political");
        assert_eq!(extra_fail.allowance, 1);
        assert_eq!(extra_fail.admitted, 2);

        let mut entity_cap_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        entity_cap_cfg.turns = 3;
        entity_cap_cfg.allowance.layer_entity_limit = Some(1);
        let entity_report = run_fixed_turn_scenario(&entity_cap_cfg).unwrap();
        assert!(!entity_report.passed());
        assert!(
            entity_report
                .all_failures()
                .iter()
                .any(|f| f.kind == TurnFailureKind::CarriedLayer),
            "bounded Dirty::settle continuation must carry unfinished layer work"
        );
    }

    #[test]
    fn stale_overlay_cross_branch_and_stale_generation_produce_named_failures() {
        let mut stale_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        stale_cfg.turns = 3;
        stale_cfg.overlay_fault = OverlayFault::StaleLag(48);
        let stale_report = run_fixed_turn_scenario(&stale_cfg).unwrap();
        assert!(!stale_report.passed());
        let stale_fail = stale_report
            .all_failures()
            .into_iter()
            .find(|f| f.kind == TurnFailureKind::StaleOverlay && f.name == "overlay")
            .expect("must report StaleOverlay when overlay lags past 24 h");
        assert_eq!(stale_fail.lag_hours, Some(48));

        let mut branch_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        branch_cfg.turns = 3;
        branch_cfg.overlay_fault = OverlayFault::WrongBranch(99);
        let branch_report = run_fixed_turn_scenario(&branch_cfg).unwrap();
        assert!(
            branch_report
                .all_failures()
                .iter()
                .any(|f| f.kind == TurnFailureKind::CrossBranch && f.name == "overlay"),
            "must reject cross-branch overlay stamp"
        );

        let mut gen_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        gen_cfg.turns = 3;
        gen_cfg.overlay_fault = OverlayFault::StaleGeneration(999);
        let gen_report = run_fixed_turn_scenario(&gen_cfg).unwrap();
        assert!(
            gen_report
                .all_failures()
                .iter()
                .any(|f| f.kind == TurnFailureKind::StaleGeneration && f.name == "overlay"),
            "must reject stale-generation overlay stamp"
        );
    }

    #[test]
    fn missing_required_layer_and_missing_overlay_produce_coverage_failures() {
        let mut missing_layer_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        missing_layer_cfg.turns = 2;
        missing_layer_cfg.required_layers.push("missing_layer".to_owned());
        let missing_layer_report = run_fixed_turn_scenario(&missing_layer_cfg).unwrap();
        assert!(!missing_layer_report.passed());
        let layer_fail = missing_layer_report
            .all_failures()
            .into_iter()
            .find(|f| f.kind == TurnFailureKind::MissingRequiredPicture && f.name == "missing_layer")
            .expect("must report MissingRequiredPicture for absent required layer");
        assert!(layer_fail.withheld_reason.is_some());

        let mut missing_overlay_cfg = RunConfig::for_scenario(ScenarioKind::MapTopSpeed);
        missing_overlay_cfg.turns = 3;
        missing_overlay_cfg.overlay_fault = OverlayFault::Missing("overlay intentionally withheld".to_owned());
        let missing_overlay_report = run_fixed_turn_scenario(&missing_overlay_cfg).unwrap();
        assert!(!missing_overlay_report.passed());
        let overlay_fail = missing_overlay_report
            .all_failures()
            .into_iter()
            .find(|f| f.kind == TurnFailureKind::MissingRequiredPicture && f.name == "overlay")
            .expect("must report MissingRequiredPicture for absent overlay stamp");
        assert_eq!(
            overlay_fail.withheld_reason.as_deref(),
            Some("overlay intentionally withheld")
        );
    }

    #[test]
    fn scenario_toml_files_match_fixed_turn_contract() {
        let top_speed = include_str!("../../../../perf/scenarios/map-top-speed.toml");
        let flight = include_str!("../../../../perf/scenarios/map-flight.toml");
        for (name, body) in [("map-top-speed", top_speed), ("map-flight", flight)] {
            assert!(body.contains(&format!("scenario = \"{name}\"")), "{name} scenario header");
            assert!(body.contains(&format!("generator_version = \"{GENERATOR_VERSION}\"")), "{name} generator_version");
            assert!(body.contains(&format!("countries = {SYNTHETIC_COUNTRIES}")), "{name} countries");
            assert!(body.contains(&format!("turns = {FIXED_TURNS}")), "{name} turns");
            assert!(body.contains(&format!("start_hour = {START_HOUR}")), "{name} start_hour");
            assert!(body.contains("actor_candidate_visits = 32"), "{name} actor_candidate_visits");
            assert!(
                body.contains("required_layers = [\"political\", \"vision\", \"intel\", \"weather\", \"radar\"]"),
                "{name} required_layers"
            );
            assert!(body.contains("require_overlay = true"), "{name} require_overlay");
        }
        assert!(flight.contains("legs = [\"tilted\", \"pan\", \"turn\", \"climb\", \"high\"]"));
        assert!(flight.contains("max_layer_lag_hours = 0"));
        assert!(flight.contains("max_layer_lag_hours = 24"));
    }
}

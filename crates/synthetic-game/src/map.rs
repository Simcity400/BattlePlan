use std::fmt::Write as _;

use crate::Installation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Land,
    Sea,
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::Land => "land",
            Kind::Sea => "sea",
        }
    }

    fn terrain(self) -> &'static str {
        match self {
            Kind::Land => "plains",
            Kind::Sea => "ocean",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Province {
    pub id: u16,
    pub rgb: [u8; 3],
    pub kind: Kind,
    pub area: [u32; 4],
}

#[derive(Clone, Debug)]
pub struct Map {
    pub width: u32,
    pub height: u32,
    pub provinces: Vec<Province>,
}

const LAND_TERRAIN: u8 = 0;
const SEA_TERRAIN: u8 = 15;
const LAND_HEIGHT: u8 = 110;
const SEA_HEIGHT: u8 = 80;
const NO_RIVER: u8 = 255;
const NO_TREE: u8 = 0;
const QUALITIES: [u8; 3] = [0, 1, 2];
const BORDERS: [&str; 6] = ["province", "state", "country", "impassable", "sea", "sea_region"];
const UNNAMED_DEFINE: &str = "1";
const COLOUR: &str = "{ 0.4, 0.5, 0.6, 1.0 }";
const LIGHT: &str = "{ 0.1, 0.2, 0.7 }";
const RGB: &str = "{ 0.4, 0.5, 0.6 }";
const COUNTERS_SEEN_BELOW: &str = "1000";
const OFFSET: &str = "{ 0, 1, 0 }";
const RISING: &str = "{ 1, 2, 3, 4, 5, 6, 7, 8, 9, 10 }";
const FOUR_LEVELS: &str = "{ 1, 2, 3, 4 }";
const FIVE_LEVELS: &str = "{ 1, 2, 3, 4, 5 }";
const COLOUR_LIST: &str = "{ { 0.2, 0.3, 0.4, 1.0 }, { 0.5, 0.6, 0.7, 1.0 }, { 0.8, 0.7, 0.6, 1.0 } }";
const COLOUR_STOPS: &str = "{ 0, 0.2, 0.3, 0.4, 1.0, 100, 0.8, 0.7, 0.6, 1.0 }";

const DEFINES: &[(&str, &str, &str)] = &[
    ("NGame", "START_DATE", "\"1936.1.1.1\""),
    ("NGame", "GAME_SPEED_SECONDS", "{ 2.0, 1.0, 0.5, 0.2, 0.1 }"),
    ("NGame", "OIL_RESOURCE", "\"zz_oil\""),
    ("NFrontend", "CAMERA_MIN_HEIGHT", "23"),
    ("NFrontend", "CAMERA_MAX_HEIGHT", "410"),
    ("NGraphics", "AMBIENT_LIGHT_POS_X", LIGHT),
    ("NGraphics", "AMBIENT_LIGHT_NEG_X", LIGHT),
    ("NGraphics", "AMBIENT_LIGHT_POS_Y", LIGHT),
    ("NGraphics", "AMBIENT_LIGHT_NEG_Y", LIGHT),
    ("NGraphics", "AMBIENT_LIGHT_POS_Z", LIGHT),
    ("NGraphics", "AMBIENT_LIGHT_NEG_Z", LIGHT),
    ("NGraphics", "SUN_DIFFUSE_COLOR", LIGHT),
    ("NGraphics", "MOON_DIFFUSE_COLOR", LIGHT),
    ("NGraphics", "UNITS_ICONS_DISTANCE_CUTOFF", COUNTERS_SEEN_BELOW),
    ("NGraphics", "LAND_COMBAT_DISTANCE_CUTOFF", COUNTERS_SEEN_BELOW),
    ("NGraphics", "NAVAL_COMBAT_DISTANCE_CUTOFF", COUNTERS_SEEN_BELOW),
    ("NGraphics", "MAP_ICONS_COARSE_COUNTRY_GROUPING_DISTANCE", COUNTERS_SEEN_BELOW),
    ("NGraphics", "MAP_ICONS_COARSE_COUNTRY_GROUPING_DISTANCE_STRATEGIC", COUNTERS_SEEN_BELOW),
    ("NGraphics", "MAP_ICONS_GROUP_CAM_DISTANCE", COUNTERS_SEEN_BELOW),
    ("NGraphics", "MAP_ICONS_STATE_GROUP_CAM_DISTANCE", COUNTERS_SEEN_BELOW),
    ("NGraphics", "MAP_ICONS_STRATEGIC_GROUP_CAM_DISTANCE", COUNTERS_SEEN_BELOW),
    ("NGraphics", "BORDER_COLOR_CUSTOM_HIGHLIGHTS", COLOUR),
    ("NGraphics", "COUNTER_MODE_ALLEGIANCE_OURS", COLOUR),
    ("NGraphics", "COUNTER_MODE_ALLEGIANCE_ALLIED", COLOUR),
    ("NGraphics", "COUNTER_MODE_ALLEGIANCE_ENEMY", COLOUR),
    ("NGraphics", "COUNTER_MODE_ALLEGIANCE_OTHER", COLOUR),
    ("NGraphics", "FRIEND_COLOR", RGB),
    ("NGraphics", "ENEMY_COLOR", RGB),
    ("NGraphics", "NEUTRAL_COLOR", RGB),
    ("NGraphics", "LAND_COMBAT_WINNING_COLOR", COLOUR),
    ("NGraphics", "LAND_COMBAT_LOSING_COLOR", COLOUR),
    ("NGraphics", "LAND_COMBAT_BALANCED_COLOR", COLOUR),
    ("NGraphics", "VIRTUAL_BATTLEPLANS_COLOR", COLOUR),
    ("NGraphics", "ALLIED_BATTLEPLANS_COLOR", COLOUR),
    ("NGraphics", "OCCUPATION_RESISTANCE_MAP_MODE_COLORS", COLOUR_STOPS),
    ("NGraphics", "OCCUPATION_COMPLIANCE_MAP_MODE_COLORS", COLOUR_STOPS),
    ("NGraphics", "OCCUPATION_RESISTANCE_NON_INITIALIZED_COLOR", COLOUR),
    ("NGraphics", "PRIDE_OF_THE_FLEET_MODULATE", COLOUR),
    ("NGraphics", "RAID_UNIT_ENTITY_OFFSET", OFFSET),
    ("NGraphics", "RAID_ARROW_NAVAL_USE_MIDPOINTS", "false"),
    ("NGraphics", "RAID_ARROW_LAND_USE_MIDPOINTS", "false"),
    ("NGraphics", "RAILWAY_BRIDGE_ENTITY", "\"zz_bridge_entity\""),
    ("NGraphics", "RAILWAY_BRIDGE_LARGE_ENTITY", "\"zz_large_bridge_entity\""),
    ("NGraphics", "STRATEGIC_AIR_COLOR_AVERAGE", COLOUR),
    ("NGraphics", "STRATEGIC_AIR_COLOR_BAD", COLOUR),
    ("NGraphics", "STRATEGIC_AIR_COLOR_GOOD", COLOUR),
    ("NGraphics", "STRATEGIC_AIR_COLOR_NEUTRAL", COLOUR),
    ("NGraphics", "STRATEGIC_NAVY_COLOR_NEUTRAL", COLOUR),
    ("NGraphics", "STRATEGIC_NAVY_COLOR_NEUTRAL_HIGHLIGHTED", COLOUR),
    ("NGraphics", "STRATEGIC_NAVY_COLOR_ON_HOLD_HIGHLIGHTED", COLOUR),
    ("NGraphics", "TUNNELBANA_TIMETABLE", RISING),
    ("NGraphics", "VICTORY_POINT_MAP_ICON_AFTER", RISING),
    ("NAirGfx", "AIRPLANES_ANIMATION_GLOBAL_SPEED_PER_GAMESPEED", "{ 0.2, 0.4, 0.6, 0.8, 1.0 }"),
    ("NAir", "AGGRESSION_THRESHOLD", RISING),
    ("NAir", "AIR_WING_XP_LEVELS", RISING),
    ("NAir", "MISSION_FUEL_COSTS", RISING),
    ("NAir", "USE_SINGLE_NAVAL_ARMAMENT_CATEGORY", "false"),
    ("NCountry", "NAVY_USE_HOME_BASE_FOR_RANGE", "false"),
    ("NIntel", "COUNTRY_LEVEL_INTEL_MAXIMUMS", FOUR_LEVELS),
    ("NIntel", "MAP_INTEL_VISIBILITY_CUTOFFS", RISING),
    ("NIntel", "AIR_MAPICON_AIR_PORT_VISIBILITY_DETAIL_THRESHOLDS", FOUR_LEVELS),
    ("NIntel", "NAVY_MAPICON_NAVAL_PORT_VISIBILITY_DETAIL_THRESHOLDS", FIVE_LEVELS),
    ("NInterface", "COUNTERINTELLIGENCE_ACTIVITY_LEVEL_THRESHOLD_COLORS", COLOUR_LIST),
    ("NInterface", "COUNTERINTELLIGENCE_ACTIVITY_LEVEL_THRESHOLD_VALUES", "{ 1, 2, 3 }"),
    ("NMapIcons", "INTEL_MAP_MODE_MAP_ICON_OFFSET", "{ 0, 1 }"),
    ("NMapMode", "AIR_TRANSFER_ARROW_COLOR", COLOUR),
    ("NMapMode", "AIR_MISSION_ARROW_ACTIVE_COLOR", COLOUR),
    ("NMapMode", "AIR_MISSION_ARROW_NONACTIVE_COLOR", COLOUR),
    ("NMapMode", "AIR_MISSION_ARROW_SELECTED_COLOR", COLOUR),
    ("NMapMode", "AIR_RANGE_CAN_ASSIGN_MISSION_STRIPES_COLOR", COLOUR),
    ("NMapMode", "AIR_RANGE_CANNOT_ASSIGN_MISSION_STRIPES_COLOR", COLOUR),
    ("NMapMode", "NAVAL_HEADQUARTER_OFFSET", OFFSET),
    ("NMapMode", "COASTAL_FACILITY_OFFSET", OFFSET),
    ("NMapMode", "PREPARING_RAID_ARROW_COLOR", COLOUR),
    ("NMapMode", "READY_RAID_ARROW_COLOR", COLOUR),
    ("NMapMode", "ACTIVE_RAID_ARROW_COLOR", COLOUR),
    ("NMapMode", "FACTIONS_COLOR_NOT_MEMBER", COLOUR),
    ("NMapMode", "MAP_MODE_INFRA_RANGE_COLOR_FROM", COLOUR),
    ("NMapMode", "MAP_MODE_INFRA_RANGE_COLOR_TO", COLOUR),
    ("NMapMode", "MAP_MODE_INTEL_NETWORK_STRENGTH_COLOR_HIGH", COLOUR),
    ("NMapMode", "MAP_MODE_INTEL_NETWORK_STRENGTH_COLOR_LOW", COLOUR),
    ("NMapMode", "MAP_MODE_INTEL_NETWORK_STRENGTH_QUIET_COLOR_HIGH", COLOUR),
    ("NMapMode", "MAP_MODE_INTEL_NETWORK_STRENGTH_QUIET_COLOR_LOW", COLOUR),
    ("NMapMode", "MAP_MODE_MANPOWER_RANGE_COLOR_FROM", COLOUR),
    ("NMapMode", "MAP_MODE_MANPOWER_RANGE_COLOR_TO", COLOUR),
    ("NMilitary", "ABILITY_COMMS_SCALING", RISING),
    ("NMilitary", "PIERCING_THRESHOLDS", RISING),
    ("NMilitary", "PIERCING_THRESHOLD_DAMAGE_VALUES", RISING),
    ("NMilitary", "REGIMENTAL_SUPPORT_REQUIRED_BATTALIONS", RISING),
    ("NMilitary", "UNIT_EXP_LEVELS", RISING),
    ("NNavy", "AGGRESSION_SETTINGS_VALUES", RISING),
    ("NNavy", "AIR_MISSION_SPOTTING_FACTORS", RISING),
    ("NNavy", "CARRIER_OFFENSIVE_STANCE_SORTIE_RATIO", RISING),
    ("NNavy", "NAVY_PIERCING_THRESHOLDS", RISING),
    ("NNavy", "NAVY_PIERCING_THRESHOLD_CRITICAL_VALUES", RISING),
    ("NRaids", "ARMY_TRANSFER_AVOID_ENEMY", "false"),
    ("NResistance", "RESISTANCE_DECAY_MODIFIER_FACTORS", RISING),
    ("NResistance", "RESISTANCE_TARGET_MODIFIER_STATE_VP", RISING),
    ("NSound", "BATTLE_SOUND_NAME", "\"zz_battle\""),
    ("NSound", "HEIGHT_SOUND_CATEGORY", "\"zz_height\""),
    ("NSound", "VOICE_OVER_CATEGORY", "\"zz_voice\""),
];

const COUNTER_SPRITE: &str = "GFX_zz_counter";
const COUNTER_TEXTURE: &str = "gfx/interface/zz_counter.dds";
const ACTION_SPRITE: &str = "GFX_zz_counter_action";
const ACTION_TEXTURE: &str = "gfx/interface/zz_counter_action.dds";
const ACTION_FRAMES: u32 = 13;
const COMBAT_FRAME_SPRITE: &str = "GFX_zz_combat_frame";
const COMBAT_FRAME_TEXTURE: &str = "gfx/interface/zz_combat_frame.dds";
const COMBAT_FRAMES: u32 = 3;
const AT: &str = "position = { x = 0 y = 0 }";
const FONT: &str = "zz_font";
const FONT_FILE: &str = "gfx/fonts/zz_font";
const FIRST_GLYPH: u32 = 32;
const GLYPH_COUNT: u32 = 95;
const GLYPH_COLUMNS: u32 = 16;
const GLYPH_CELL: [u32; 2] = [4, 8];
const GLYPH_SIZE: [u32; 2] = [3, 6];
const FONT_PAGE: u32 = 64;

const LAND_ICONS: [&str; 19] = [
    "count_selected",
    "counter_overlay",
    "type",
    "bar_org",
    "bar_str",
    "low_supply",
    "attrition",
    "onmap_digin_icon",
    "onmap_training_icon",
    "onmap_action_icon",
    "no_orders",
    "defending_area",
    "invalid_orders",
    "flag",
    "large_flag",
    "hq_badge",
    "general_portrait",
    "group_marker",
    "leader_enroute",
];

const GUN_ICONS: [&str; 10] = ["count_selected", "group_marker", "counter_overlay", "no_orders", "type", "bar_str", "flag", "large_flag", "low_supply", "onmap_action_icon"];

const TERRAIN_TEXTURES: [&str; 8] = [
    "reflection",
    "colormap_rgb_cityemissivemask_a",
    "snow_normal_rgb_diffuse_a",
    "lean1",
    "lean2",
    "fow_rgb_waterspec_a",
    "naval_dominance_fx",
    "ice_diffuse",
];

const TERRAIN_TEXTURES_BY_QUALITY: [&str; 9] = [
    "atlas",
    "atlas_normal",
    "citylights_rgb_snowmask_a_",
    "mud_diffuse_rgb_gloss_a_",
    "mud_normal_rgb_spec_a_",
    "colormap_water_",
    "underwater_terrain_",
    "ice_noise_",
    "fow_noise_",
];

const FLAG_FOLDERS: [&str; 3] = ["gfx/flags", "gfx/flags/medium", "gfx/flags/small"];
const FLAGGED: [&str; 2] = ["ZZA", "ZZB"];

const WINDOWS: [&str; 29] = [
    "naval_combat_mapicon",
    "strategicairview",
    "air_combat_damage_received",
    "naval_region_modifier_entry",
    "landcombatview",
    "division_combat_attacker_entry",
    "division_combat_defender_entry",
    "reserve_combat_entry",
    "tactics_list_view",
    "tactics_list_entry",
    "global_modifier_icon_entry",
    "modifier_icon_entry",
    "navalcombatview",
    "navalcombat_ship_entry",
    "navalcombatresultswindow",
    "naval_combat_results_attacker_survivor_entry",
    "naval_combat_results_defender_survivor_entry",
    "naval_combat_results_attacker_lost_line_entry",
    "naval_combat_results_defender_lost_line_entry",
    "naval_combat_results_attacker_lost_ship_entry",
    "naval_combat_results_defender_lost_ship_entry",
    "naval_combat_results_attacker_air_entry",
    "naval_combat_results_defender_air_entry",
    "naval_combat_results_attacker_air_lost_line_entry",
    "naval_combat_results_defender_air_lost_line_entry",
    "naval_combat_results_attacker_lost_air_entry",
    "naval_combat_results_defender_lost_air_entry",
    "unit_leader_trait_entry",
    "unit_leader_exile_trait_entry",
];

const MAPARROWS: &str = "effect = \"gfx/FX/zz_arrows.shader\"\narrowText = {\n\teffect = \"gfx/FX/zz_arrow_text.shader\"\n\ttechnique = \"zz_arrow_text\"\n}\narrowType = {\n\tname = \"zz_arrow\"\n}\n";

const SHADER_HEADER: &str = "#define PDX_POSITION SV_Position\n#define PDX_COLOR SV_Target\n";

const SCREEN_EFFECTS: [(&str, &str, &[&str]); 10] = [
    ("mapname", "float3", &["mapname"]),
    ("buttonstate", "float3", &["Up", "Down", "Over", "Disable"]),
    ("text", "float3", &["Text"]),
    ("zz_arrow_text", "float3", &["zz_arrow_text"]),
    ("shadowblur", "float4", &["ShadowBlurHorizontal", "ShadowBlurVertical"]),
    ("bloom", "int4", &["bloom"]),
    ("downsample", "int4", &["downsample"]),
    ("downsample_luminance", "int4", &["LuminanceDownsample", "LuminanceGather"]),
    ("restorescene", "int4", &["RestoreBloom"]),
    ("lut_blender", "int4", &["LutBlend1", "LutBlend2"]),
];

pub const SETTINGS: [(&str, &str); 5] = [("camera_tilt", "70"), ("camera_speed", "40"), ("zoom_speed", "40"), ("scroll_speed", "40"), ("corner_scrolling", "no")];

impl Map {
    pub fn quarters() -> Self {
        let province = |id: u16, rgb: [u8; 3], kind: Kind, area: [u32; 4]| Province { id, rgb, kind, area };
        Self {
            width: 64,
            height: 64,
            provinces: vec![
                province(1, [200, 40, 40], Kind::Land, [0, 0, 32, 32]),
                province(2, [40, 200, 40], Kind::Land, [32, 0, 64, 32]),
                province(3, [40, 40, 200], Kind::Land, [0, 32, 32, 64]),
                province(4, [20, 60, 120], Kind::Sea, [32, 32, 64, 64]),
            ],
        }
    }

    fn at(&self, x: u32, y: u32) -> &Province {
        self.provinces
            .iter()
            .find(|province| {
                let [x0, y0, x1, y1] = province.area;
                (x0..x1).contains(&x) && (y0..y1).contains(&y)
            })
            .expect("the synthetic map's provinces cover every pixel")
    }

    fn checked(&self) {
        assert!(
            self.width > 0 && self.height > 0 && self.width % 64 == 0 && self.height % 64 == 0,
            "the map's terrain wants each side a nonzero multiple of 64, not {}x{}",
            self.width,
            self.height
        );
        for (at, province) in self.provinces.iter().enumerate() {
            assert_eq!(usize::from(province.id), at + 1, "definition.csv records a province at the row of its id");
            assert!(province.rgb != [0, 0, 0], "black is row 0 of definition.csv and no province's colour");
        }
    }

    fn definition_csv(&self) -> Vec<u8> {
        let mut text = String::from("0;0;0;0;land;false;unknown;0\n");
        for province in &self.provinces {
            let [r, g, b] = province.rgb;
            let continent = u8::from(province.kind == Kind::Land);
            writeln!(text, "{};{r};{g};{b};{};false;{};{continent}", province.id, province.kind.word(), province.kind.terrain()).expect("writing to a String cannot fail");
        }
        text.into_bytes()
    }

    fn region(&self, id: u32, name: &str, kind: Kind) -> Vec<u8> {
        let provinces: Vec<String> = self.provinces.iter().filter(|province| province.kind == kind).map(|province| province.id.to_string()).collect();
        format!("strategic_region = {{\n\tid = {id}\n\tname = \"{name}\"\n\tprovinces = {{ {} }}\n}}\n", provinces.join(" ")).into_bytes()
    }

    fn pixels(&self, pick: impl Fn(&Province) -> u8) -> Vec<Vec<u8>> {
        (0..self.height).map(|y| (0..self.width).map(|x| pick(self.at(x, y))).collect()).collect()
    }

    fn province_rows(&self) -> Vec<Vec<[u8; 3]>> {
        (0..self.height).map(|y| (0..self.width).map(|x| self.at(x, y).rgb).collect()).collect()
    }

    pub fn facts(&self) -> Vec<(String, Vec<u8>)> {
        self.checked();
        let flat = |value: u8| self.pixels(|_| value);
        let default_map = "definitions = \"definition.csv\"\nprovinces = \"provinces.bmp\"\nterrain = \"terrain.bmp\"\nrivers = \"rivers.bmp\"\nheightmap = \"heightmap.bmp\"\ntree_definition = \"trees.bmp\"\nadjacencies = \"adjacencies.csv\"\nadjacency_rules = \"adjacency_rules.txt\"\nambient_object = \"ambient_object.txt\"\ntree = { 1 }\n";
        vec![
            ("map/default.map".to_owned(), default_map.as_bytes().to_vec()),
            ("map/definition.csv".to_owned(), self.definition_csv()),
            ("map/provinces.bmp".to_owned(), rgb_bmp(&self.province_rows())),
            ("map/terrain.bmp".to_owned(), indexed_bmp(&self.pixels(|province| if province.kind == Kind::Land { LAND_TERRAIN } else { SEA_TERRAIN }), &spread_palette())),
            ("map/heightmap.bmp".to_owned(), indexed_bmp(&self.pixels(|province| if province.kind == Kind::Land { LAND_HEIGHT } else { SEA_HEIGHT }), &grey_palette())),
            ("map/rivers.bmp".to_owned(), indexed_bmp(&flat(NO_RIVER), &spread_palette())),
            ("map/trees.bmp".to_owned(), indexed_bmp(&flat(NO_TREE), &spread_palette())),
            ("map/adjacencies.csv".to_owned(), b"From;To;Type;Through;start_x;start_y;stop_x;stop_y;adjacency_rule_name;Comment\n-1;-1;;-1;-1;-1;-1;-1;-1;\n".to_vec()),
            ("map/adjacency_rules.txt".to_owned(), Vec::new()),
            ("map/ambient_object.txt".to_owned(), Vec::new()),
            ("map/unitstacks.txt".to_owned(), Vec::new()),
            ("map/strategicregions/1-zz_land.txt".to_owned(), self.region(1, "ZZ_REGION_LAND", Kind::Land)),
            ("map/strategicregions/2-zz_sea.txt".to_owned(), self.region(2, "ZZ_REGION_SEA", Kind::Sea)),
            ("common/terrain/zz_terrain.txt".to_owned(), terrain_txt().into_bytes()),
            ("common/buildings/zz_buildings.txt".to_owned(), b"buildings = {\n\tzz_works = { military_production = 1 }\n}\n".to_vec()),
            ("common/combat_tactics.txt".to_owned(), Vec::new()),
            ("common/weather.txt".to_owned(), Vec::new()),
            ("common/graphicalculturetype.txt".to_owned(), Vec::new()),
            ("common/defines/00_defines.lua".to_owned(), defines_lua().into_bytes()),
            ("interface/zz_map.gui".to_owned(), gui().into_bytes()),
            ("interface/zz_map.gfx".to_owned(), sprites().into_bytes()),
            ("gfx/maparrows/maparrows.txt".to_owned(), MAPARROWS.as_bytes().to_vec()),
        ]
    }

    pub fn art(&self) -> Vec<(String, Vec<u8>)> {
        self.checked();
        let mut files = vec![
            ("map/world_normal.bmp".to_owned(), rgb_bmp(&vec![vec![[128, 128, 255]; self.width as usize]; self.height as usize])),
            ("gfx/posteffect_volumes.txt".to_owned(), Vec::new()),
        ];
        for quality in QUALITIES {
            for class in BORDERS {
                files.push((format!("map/terrain/border_{class}_{quality}.dds"), bgra_dds(4, 4, [255, 255, 255, 255])));
            }
            files.push((format!("map/terrain/RiverSurface_diffuse_{quality}.dds"), bgra_dds(4, 4, [200, 120, 60, 255])));
            files.push((format!("map/terrain/RiverSurface_normal_{quality}.dds"), bgra_dds(4, 4, [255, 128, 128, 255])));
        }
        files.push(("map/terrain/RiverSurface_masks.dds".to_owned(), bgra_dds(4, 4, [0, 0, 0, 255])));
        files.push(("map/terrain/strait.dds".to_owned(), bgra_dds(4, 4, [255, 255, 255, 255])));
        files.push(("gfx/models/supply/railroad.dds".to_owned(), bgra_dds(4, 4, [90, 70, 50, 255])));
        for (_, texture, frames) in STRIPS {
            files.push((texture.to_owned(), bgra_dds(FRAME_TEXELS * frames, FRAME_TEXELS, [200, 200, 200, 255])));
        }
        files.push((format!("{FONT_FILE}.fnt"), font_fnt().into_bytes()));
        files.push((format!("{FONT_FILE}.dds"), dds(FONT_PAGE, FONT_PAGE, font_texel)));
        let terrain = TERRAIN_TEXTURES.iter().map(|name| (*name).to_owned()).chain(QUALITIES.iter().flat_map(|quality| TERRAIN_TEXTURES_BY_QUALITY.iter().map(move |name| format!("{name}{quality}"))));
        files.extend(terrain.map(|name| (format!("map/terrain/{name}.dds"), bgra_dds(4, 4, [128, 128, 128, 255]))));
        for folder in FLAG_FOLDERS {
            for tag in FLAGGED {
                files.push((format!("{folder}/{tag}.tga"), bgra_tga(1, 1, [120, 60, 30, 255])));
            }
        }
        files.push(("gfx/interface/small_flag_overlay.tga".to_owned(), bgra_tga(1, 1, [255, 255, 255, 255])));
        files.push(("gfx/FX/defines_hlsl_dx11.fxh".to_owned(), SHADER_HEADER.as_bytes().to_vec()));
        for (effect, input, techniques) in SCREEN_EFFECTS {
            files.push((format!("gfx/FX/{effect}.shader"), screen_effect(input, techniques).into_bytes()));
        }
        files
    }
}

impl Installation {
    pub fn with_map(self, map: &Map) -> Self {
        let installation = SETTINGS.iter().fold(self, |installation, (key, value)| installation.setting(key, value));
        map.facts().into_iter().chain(map.art()).fold(installation, |installation, (path, bytes)| installation.file(&path, bytes))
    }
}

fn terrain_txt() -> String {
    let mut text = String::from("categories = {\n");
    text.push_str("\tplains = {\n\t\tcolor = { 120 160 80 }\n\t\tmovement_cost = 1\n\t}\n");
    text.push_str("\tocean = {\n\t\tcolor = { 20 60 120 }\n\t\tis_water = yes\n\t}\n");
    text.push_str("}\n\nterrain = {\n");
    writeln!(text, "\tzz_plains = {{ type = plains color = {{ {LAND_TERRAIN} }} texture = {LAND_TERRAIN} }}").expect("writing to a String cannot fail");
    writeln!(text, "\tzz_ocean = {{ type = ocean color = {{ {SEA_TERRAIN} }} texture = {SEA_TERRAIN} }}").expect("writing to a String cannot fail");
    text.push_str("}\n");
    text
}

fn defines_lua() -> String {
    let mut text = format!(
        "local unnamed = {{ __index = function() return {UNNAMED_DEFINE} end }}\n\
         NDefines = setmetatable({{}}, {{ __index = function(defines, section)\n\
         \tlocal made = setmetatable({{}}, unnamed)\n\
         \trawset(defines, section, made)\n\
         \treturn made\n\
         end }})\n"
    );
    for (section, key, value) in DEFINES {
        writeln!(text, "NDefines.{section}.{key} = {value}").expect("writing to a String cannot fail");
    }
    text
}

const STRIPS: [(&str, &str, u32); 3] = [(COUNTER_SPRITE, COUNTER_TEXTURE, 1), (ACTION_SPRITE, ACTION_TEXTURE, ACTION_FRAMES), (COMBAT_FRAME_SPRITE, COMBAT_FRAME_TEXTURE, COMBAT_FRAMES)];
const FRAME_TEXELS: u32 = 4;

fn sprites() -> String {
    let mut text = String::from("spriteTypes = {\n");
    for (name, texture, frames) in STRIPS {
        writeln!(text, "\tspriteType = {{\n\t\tname = \"{name}\"\n\t\ttexturefile = \"{texture}\"\n\t\tnoOfFrames = {frames}\n\t}}").expect("writing to a String cannot fail");
    }
    text.push_str("}\n");
    writeln!(text, "bitmapfonts = {{\n\tbitmapfont = {{\n\t\tname = \"{FONT}\"\n\t\tcolor = 0xffffffff\n\t\tfontfiles = {{ \"{FONT_FILE}\" }}\n\t}}\n}}").expect("writing to a String cannot fail");
    text
}

fn glyph_corner(at: u32) -> [u32; 2] {
    let [width, height] = GLYPH_CELL;
    [at % GLYPH_COLUMNS * width, at / GLYPH_COLUMNS * height]
}

fn font_fnt() -> String {
    let [advance, line] = GLYPH_CELL;
    let [width, height] = GLYPH_SIZE;
    let mut text = format!(
        "info face=\"{FONT}\" size={line}\ncommon lineHeight={line} base={height} scaleW={FONT_PAGE} scaleH={FONT_PAGE} pages=1\npage id=0 file=\"zz_font.dds\"\nchars count={GLYPH_COUNT}\n"
    );
    for at in 0..GLYPH_COUNT {
        let [x, y] = glyph_corner(at);
        writeln!(text, "char id={} x={x} y={y} width={width} height={height} xoffset=0 yoffset=0 xadvance={advance} page=0 chnl=15", FIRST_GLYPH + at).expect("writing to a String cannot fail");
    }
    text
}

fn font_texel(x: u32, y: u32) -> [u8; 4] {
    let [cell_width, cell_height] = GLYPH_CELL;
    let [width, height] = GLYPH_SIZE;
    let at = y / cell_height * GLYPH_COLUMNS + x / cell_width;
    if at < GLYPH_COUNT && x % cell_width < width && y % cell_height < height { [255, 255, 255, 255] } else { [0, 0, 0, 0] }
}

fn gui() -> String {
    let mut text = String::from("guiTypes = {\n");
    let size = |width: u32, height: u32| format!("size = {{ width = {width} height = {height} }}");
    let counter = |name: &str, icons: &[&str], extra: &str| {
        let mut window = format!("\tcontainerWindowType = {{\n\t\tname = \"{name}\"\n\t\t{AT}\n\t\t{}\n", size(64, 16));
        writeln!(window, "\t\tbuttonType = {{ name = \"count_bg\" {AT} spriteType = \"{COUNTER_SPRITE}\" }}").expect("writing to a String cannot fail");
        for icon in icons {
            let (sprite, hover) = match *icon {
                "onmap_action_icon" => (ACTION_SPRITE, ""),
                "flag" | "large_flag" => (COUNTER_SPRITE, " alwaysTransparent = yes"),
                _ => (COUNTER_SPRITE, ""),
            };
            writeln!(window, "\t\ticonType = {{ name = \"{icon}\" {AT} spriteType = \"{sprite}\"{hover} }}").expect("writing to a String cannot fail");
        }
        writeln!(window, "\t\tinstantTextboxType = {{ name = \"count_txt\" {AT} font = \"{FONT}\" maxWidth = 32 maxHeight = 16 }}{extra}\n\t}}").expect("writing to a String cannot fail");
        window
    };
    text.push_str(&counter(
        "unit_counter",
        &LAND_ICONS,
        &format!(
            "\n\t\tpositionType = {{ name = \"unit_counter_hq_x_offset\" {AT} }}\n\t\tgridBoxType = {{ name = \"active_abilities\" {AT} {} slotsize = {{ width = 16 height = 16 }} max_slots_horizontal = 4 max_slots_vertical = 1 format = \"UPPER_LEFT\" add_horizontal = yes }}",
            size(64, 16)
        ),
    ));
    text.push_str(&counter("unit_counter_railway_gun", &GUN_ICONS, ""));
    writeln!(text, "\tcontainerWindowType = {{ name = \"unit_counter_navy\" {AT} {} }}", size(64, 16)).expect("writing to a String cannot fail");
    writeln!(text, "\tcontainerWindowType = {{ name = \"active_ability_item\" {AT} {} iconType = {{ name = \"active_ability\" {AT} spriteType = \"{COUNTER_SPRITE}\" }} }}", size(16, 16)).expect("writing to a String cannot fail");
    writeln!(
        text,
        "\tcontainerWindowType = {{ name = \"unit_mapicon\" {AT} {} gridBoxType = {{ name = \"units_box\" {AT} {} slotsize = {{ width = 64 height = 1 }} format = \"UPPER_LEFT\" }} }}",
        size(64, 16),
        size(64, 16)
    )
    .expect("writing to a String cannot fail");
    writeln!(text, "\tpositionType = {{ name = \"unit_counter_zoomed_in_offset\" {AT} }}").expect("writing to a String cannot fail");
    writeln!(
        text,
        "\tcontainerWindowType = {{ name = \"land_combat_mapicon\" {AT} {} buttonType = {{ name = \"bg_btn\" {AT} spriteType = \"{COUNTER_SPRITE}\" }} iconType = {{ name = \"battle_indicator_direction\" {AT} spriteType = \"{COUNTER_SPRITE}\" }} iconType = {{ name = \"air_superiority_icon\" {AT} spriteType = \"{COUNTER_SPRITE}\" }} iconType = {{ name = \"mapicon_land_combat_frame\" {AT} spriteType = \"{COMBAT_FRAME_SPRITE}\" }} iconType = {{ name = \"mapicon_land_combat_bombardment\" {AT} spriteType = \"{COUNTER_SPRITE}\" }} instantTextboxType = {{ name = \"combat_progress\" {AT} font = \"{FONT}\" maxWidth = 32 maxHeight = 16 }} }}",
        size(64, 32)
    )
    .expect("writing to a String cannot fail");
    for window in WINDOWS {
        writeln!(text, "\tcontainerWindowType = {{ name = \"{window}\" }}").expect("writing to a String cannot fail");
    }
    text.push_str("}\n");
    text
}

fn screen_effect(input: &str, techniques: &[&str]) -> String {
    let mut text = format!(
        "VertexStruct VS_INPUT\n{{\n\t{input} vPosition : POSITION;\n}};\n\n\
         VertexStruct VS_OUTPUT\n{{\n\tfloat4 vPosition : PDX_POSITION;\n}};\n\n\
         VertexShader =\n{{\n\tMainCode VertexShader\n\t[[\n\
         \t\tVS_OUTPUT main( const VS_INPUT v )\n\t\t{{\n\
         \t\t\tVS_OUTPUT Out;\n\
         \t\t\tOut.vPosition = float4( float2( v.vPosition.xy ), 0.0f, 1.0f );\n\
         \t\t\treturn Out;\n\t\t}}\n\t]]\n}}\n\n\
         PixelShader =\n{{\n\tMainCode PixelShader\n\t[[\n\
         \t\tfloat4 main( VS_OUTPUT v ) : PDX_COLOR\n\t\t{{\n\
         \t\t\treturn float4( 0.0f, 0.0f, 0.0f, 1.0f );\n\t\t}}\n\t]]\n}}\n"
    );
    for technique in techniques {
        writeln!(text, "\nEffect {technique}\n{{\n\tVertexShader = \"VertexShader\"\n\tPixelShader = \"PixelShader\"\n}}").expect("writing to a String cannot fail");
    }
    text
}

fn grey_palette() -> Vec<[u8; 3]> {
    (0..=255).map(|level| [level, level, level]).collect()
}

fn spread_palette() -> Vec<[u8; 3]> {
    (0..=255_u8).map(|index| [index, index.wrapping_mul(37), index.wrapping_mul(101)]).collect()
}

fn header(out: &mut Vec<u8>, width: u32, height: u32, bits: u16, offset: u32, image: u32, colours: u32) {
    let total = offset + image;
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&offset.to_le_bytes());
    out.extend_from_slice(&40_u32.to_le_bytes());
    out.extend_from_slice(&i32::try_from(width).expect("a small width").to_le_bytes());
    out.extend_from_slice(&i32::try_from(height).expect("a small height").to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    out.extend_from_slice(&bits.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&image.to_le_bytes());
    out.extend_from_slice(&2835_i32.to_le_bytes());
    out.extend_from_slice(&2835_i32.to_le_bytes());
    out.extend_from_slice(&colours.to_le_bytes());
    out.extend_from_slice(&0_u32.to_le_bytes());
}

fn padded(row: usize) -> usize {
    (row + 3) & !3
}

fn rgb_bmp(rows: &[Vec<[u8; 3]>]) -> Vec<u8> {
    let height = rows.len();
    let width = rows.first().map_or(0, Vec::len);
    let pitch = padded(width * 3);
    let image = u32::try_from(pitch * height).expect("a small image");
    let mut out = Vec::with_capacity(54 + pitch * height);
    header(&mut out, u32::try_from(width).expect("a small width"), u32::try_from(height).expect("a small height"), 24, 54, image, 0);
    for row in rows.iter().rev() {
        let start = out.len();
        for [r, g, b] in row {
            out.extend_from_slice(&[*b, *g, *r]);
        }
        out.resize(start + pitch, 0);
    }
    out
}

fn indexed_bmp(rows: &[Vec<u8>], palette: &[[u8; 3]]) -> Vec<u8> {
    assert!(palette.len() <= 256, "an 8-bit palette holds at most 256 colours");
    let height = rows.len();
    let width = rows.first().map_or(0, Vec::len);
    let pitch = padded(width);
    let colours = u32::try_from(palette.len()).expect("at most 256 colours");
    let offset = 54 + colours * 4;
    let image = u32::try_from(pitch * height).expect("a small image");
    let mut out = Vec::with_capacity(offset as usize + pitch * height);
    header(&mut out, u32::try_from(width).expect("a small width"), u32::try_from(height).expect("a small height"), 8, offset, image, colours);
    for [r, g, b] in palette {
        out.extend_from_slice(&[*b, *g, *r, 0]);
    }
    for row in rows.iter().rev() {
        let start = out.len();
        out.extend_from_slice(row);
        out.resize(start + pitch, 0);
    }
    out
}

fn bgra_tga(width: u16, height: u16, [r, g, b, a]: [u8; 4]) -> Vec<u8> {
    const TRUE_COLOUR: u8 = 2;
    const ALPHA_BITS: u8 = 8;
    let mut out = vec![0, 0, TRUE_COLOUR, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&[32, ALPHA_BITS]);
    for _ in 0..u32::from(width) * u32::from(height) {
        out.extend_from_slice(&[b, g, r, a]);
    }
    out
}

fn bgra_dds(width: u32, height: u32, colour: [u8; 4]) -> Vec<u8> {
    dds(width, height, |_, _| colour)
}

fn dds(width: u32, height: u32, texel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    const CAPS: u32 = 0x1;
    const HEIGHT: u32 = 0x2;
    const WIDTH: u32 = 0x4;
    const PITCH: u32 = 0x8;
    const PIXEL_FORMAT: u32 = 1 << 12;
    const ALPHA_PIXELS: u32 = 0x1;
    const RGB: u32 = 0x40;
    const TEXTURE: u32 = 1 << 12;
    let mut out = Vec::with_capacity(128 + (width * height * 4) as usize);
    out.extend_from_slice(b"DDS ");
    for word in [124, CAPS | HEIGHT | WIDTH | PITCH | PIXEL_FORMAT, height, width, width * 4, 0, 1] {
        out.extend_from_slice(&u32::to_le_bytes(word));
    }
    out.extend_from_slice(&[0; 44]);
    for word in [32, RGB | ALPHA_PIXELS, 0, 32, 0x00ff_0000, 0x0000_ff00, 0x0000_00ff, 0xff00_0000, TEXTURE, 0, 0, 0, 0] {
        out.extend_from_slice(&u32::to_le_bytes(word));
    }
    for y in 0..height {
        for x in 0..width {
            let [r, g, b, a] = texel(x, y);
            out.extend_from_slice(&[b, g, r, a]);
        }
    }
    out
}

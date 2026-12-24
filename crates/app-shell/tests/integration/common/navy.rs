use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use dashboard_base::test_fixtures::{NamedCountry, named_frame};
use replay_capture_spool::spool::Record;
use replay_data::cadence::is_refresh;
use replay_data::rows::{
    AdvisorModifierCache, AdvisorRoleRow, AirBaseRow, AirMissionInputRow, AirWingRow, CachedModifier, CampaignRow, CharacterPortrait, CharacterPortraitRow, CharacterRow, ClockRow, DynamicModifierRow, FleetRow, HiredAdvisorRow, LexicalTokenRow,
    LocalPlayerRow, ModifierDefinitionRow, NavalCombatDetailsRow, NavalCombatResultDetailsRow, NavalCombatSideDetails, NavalResultShip, NavalResultSideDetails, NavalResultSourceRow,
    NavalShipModifierSource, NavalShipModifierTerm, NavalShipWeaponContext, PORTRAIT_LARGE, UnitLeaderRow,
    NavalCombatParticipantRow, NavalCombatPlane, NavalCombatRow, NavalCombatShipRow, NavalMissionCommanderRow, ProvinceRow, Recorded, ResearchTechnologyRow, ShipCounterInputs, ShipModelRow,
    ShipRow, StateRow, TableId, TableRows, TaskForceCounterInputRow, TaskForceRow, TechnologyDefinitionRow, VariantBonusSnapshotRow, VariantBonusSource, VariantDefinitionRow, VariantDesignState, VariantModuleRow,
    VariantStatEntry, VariantStatsRow,
    WeatherRegionRow, WingEquipmentRow,
};
use replay_frame::frame::{DecodedFrame, TableView};
use replay_recording::identity::Verification;
use serde_json::{Value, json};

pub const SCALE: i64 = 100_000;
pub const OWN: &str = "ZZA";
pub const RIVAL: &str = "ZZB";
pub const OWN_NAME: &str = "Zedland";
pub const RIVAL_NAME: &str = "Bexmark";
pub const BATTLESHIP: usize = 0;
pub const CRUISER: usize = 1;
pub const DESTROYER: usize = 2;
pub const SUBMARINE: usize = 3;
pub const CARRIER: usize = 4;
pub const MEDAL: &str = "zz_sea_cross";
pub const LONG_GUN: &str = "zz_long_gun";
pub const TWIN_GUN: &str = "zz_twin_gun";
pub const BATTLE_FROM: i32 = 5;
pub const BATTLE_TO: i32 = 14;
pub const BATTLE_SHIPS: [u32; 2] = [3, 2];
const JOINS_AFTER: i32 = SEEN_AFTER + LINES_UP;
pub const RECORDED_EXPERIENCE: i64 = SCALE / 4;
const ABOARD: i32 = 270;
const NEEDED: i32 = 300;
pub const RECORDED_CREW: i64 = SCALE * ABOARD as i64 / NEEDED as i64;
pub const RAID_CONVOYS: u32 = 4;
pub const SUNK_AT_THE_END: [u32; 2] = [0, 1];
pub const RAIN_AFTER: [i32; 2] = [4, 7];
pub const RAIDER_NAME: &str = "Bex Roost";
pub const ADMIRAL_NAME: &str = "Aldo Marsk";
pub const ADMIRAL_PORTRAIT: &str = "GFX_zz_kite_1";

const HOURS: i32 = 24;
const CAMPAIGN: &str = "7b3f6e20-8d4c-4f9b-a012-4e5f6a7b8c3d";
const EXECUTABLE: &[u8] = b"synthetic navy executable";
const LANGUAGES: &str = "\u{feff}l_english:\n l_english: \"English\"\n";
const SEA: u32 = 4;
const COMBAT: u64 = 90;
pub const SEEN_AFTER: i32 = 3;
pub const ADMIRAL_RESTS: i32 = 4;
pub const LINES_UP: i32 = 2;
const RAID: u64 = 91;
const OUTCOME: u64 = 95;
const RAID_FROM: i32 = 16;
const RAID_TO: i32 = 22;
pub const RAID_STRIKE: i32 = 6;
pub const STOPS_HALF: i64 = 5_630_625;
pub const SHOT_DOWN: i32 = 3;
const FULL: i64 = SCALE;
const ENGAGED: u32 = 1;
const ON_THE_WAY: u32 = 4;
const FLEEING: u32 = 8;
pub const RIVAL_DISENGAGES: i32 = 6;
const HIGH_RISK: i32 = 3;

const COUNTRIES: [NamedCountry; 2] = [
    NamedCountry { slot: 7, id: 701, tag: OWN, name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: 5 },
    NamedCountry { slot: 8, id: 801, tag: RIVAL, name_tag: "", colour: [0.75, 0.35, 0.25], group: "calm", military: 3 },
];

const STATS: [(usize, &str); 40] = [
    (0, "max_organisation"),
    (1, "max_strength"),
    (2, "lg_attack"),
    (3, "hg_attack"),
    (4, "torpedo_attack"),
    (5, "sub_attack"),
    (17, "anti_air_attack"),
    (18, "lg_armor_piercing"),
    (19, "hg_armor_piercing"),
    (20, "armor_value"),
    (21, "naval_speed"),
    (22, "surface_detection"),
    (23, "sub_detection"),
    (24, "surface_visibility"),
    (25, "sub_visibility"),
    (26, "carrier_surface_detection"),
    (27, "carrier_sub_detection"),
    (28, "mines_sweeping"),
    (29, "naval_strike_attack"),
    (30, "naval_strike_targetting"),
    (31, "air_attack"),
    (32, "air_defence"),
    (33, "air_agility"),
    (34, "maximum_speed"),
    (35, "naval_light_gun_hit_chance_factor"),
    (36, "naval_heavy_gun_hit_chance_factor"),
    (37, "naval_torpedo_hit_chance_factor"),
    (38, "naval_torpedo_damage_reduction_factor"),
    (39, "naval_torpedo_enemy_critical_chance_factor"),
    (40, "naval_weather_penalty_factor"),
    (44, "soft_attack"),
    (45, "hard_attack"),
    (46, "ap_attack"),
    (47, "defense"),
    (48, "breakthrough"),
    (49, "hardness"),
    (50, "supply_consumption"),
    (51, "default_morale"),
    (52, "naval_range"),
    (53, "night_penalty"),
];

const MODIFIERS: [&str; 12] = [
    "naval_hit_chance",
    "naval_damage_factor",
    "naval_defense_factor",
    "naval_detection",
    "naval_speed_factor",
    "naval_retreat_chance",
    "navy_org_factor",
    "navy_visibility",
    "positioning",
    "screening_efficiency",
    "carrier_traffic",
    "naval_accidents_chance",
];

const NAVY: &[(&str, &str)] = &[
    ("COMBAT_BASE_HIT_CHANCE", "0.12"),
    ("COMBAT_MIN_HIT_CHANCE", "0.011"),
    ("MIN_HIT_PROFILE_MULT", "0.17"),
    ("COMBAT_LOW_ORG_HIT_CHANCE_PENALTY", "-0.43"),
    ("COMBAT_LOW_MANPOWER_HIT_CHANCE_PENALTY", "-0.27"),
    ("GUN_HIT_PROFILES", "{ 77, 97, 43 }"),
    ("BASE_GUN_COOLDOWNS", "{ 1.2, 4.2, 1.1 }"),
    ("MIN_GUN_COOLDOWN", "0.22"),
    ("COMBAT_BASE_CRITICAL_CHANCE", "0.13"),
    ("COMBAT_CRITICAL_DAMAGE_MULT", "4.3"),
    ("COMBAT_TORPEDO_CRITICAL_CHANCE", "0.17"),
    ("COMBAT_TORPEDO_CRITICAL_DAMAGE_MULT", "1.7"),
    ("CHANCE_TO_DAMAGE_PART_ON_CRITICAL_HIT", "0.13"),
    ("COMBAT_ARMOR_PIERCING_DAMAGE_REDUCTION", "-0.77"),
    ("COMBAT_ARMOR_PIERCING_CRITICAL_BONUS", "1.13"),
    ("NAVY_PIERCING_THRESHOLDS", "{ 2.1, 1.0, 0.63, 0.21, 0.0 }"),
    ("NAVY_PIERCING_THRESHOLD_DAMAGE_VALUES", "{ 1.0, 1.0, 0.72, 0.43, 0.13 }"),
    ("NAVY_PIERCING_THRESHOLD_CRITICAL_VALUES", "{ 1.6, 1.0, 0.71, 0.42, 0.12 }"),
    ("COMBAT_DAMAGE_RANDOMNESS", "0.33"),
    ("COMBAT_DAMAGE_TO_STR_FACTOR", "0.72"),
    ("COMBAT_DAMAGE_TO_ORG_FACTOR", "1.13"),
    ("DAMAGE_PENALTY_ON_MINIMUM_POSITIONING", "0.43"),
    ("DEPTH_CHARGES_DAMAGE_MULT", "0.83"),
    ("DEPTH_CHARGES_HIT_CHANCE_MULT", "1.23"),
    ("DEPTH_CHARGES_HIT_PROFILE", "93"),
    ("EXPERIENCE_LOSS_FACTOR", "0.87"),
    ("NAVY_MAX_XP", "80"),
    ("LEADER_EXPERIENCE_SCALE", "1.3"),
    ("XP_GAIN_FACTOR", "1.1"),
    ("ADMIRAL_TASKFORCE_CAP", "11"),
    ("NAVAL_DOMINANCE_ORG_RECOVERY", "0.13"),
    ("NAVAL_DOMINANCE_SHIP_RECOVERY_CHANCE", "0.43"),
    ("SUPPORT_SHIP_RECOVERY_BASE_STRENGTH_FACTOR", "0.013"),
    ("SHIP_SUPPORT_NEED_FACTOR", "0.13"),
    ("DOMINANCE_PER_SHIP_PER_RANGE_NEUTRAL", "1700"),
    ("DOMINANCE_PER_SHIP_PER_SPEED_NEUTRAL", "17"),
    ("DOMINANCE_PER_SHIP_PER_CARRIER_SIZE", "0.13"),
    ("DOMINANCE_PER_SHIP_PER_HEAVY_GUN_ATTACK", "0.013"),
    ("ORG_COST_WHILE_MOVING", "{ 0.33, 0.23, 0.27, 0.23, 0.23 }"),
    ("ORG_COST_WHILE_MOVING_IN_MISSION_ZONE", "{ 0.03, 0.03, 0.03, 0.03, 0.03 }"),
    ("MIN_ORG_ON_MANUAL_MOVE", "0.13"),
    ("ATTRITION_WHILE_MOVING_FACTOR", "1.3"),
    ("ATTRITION_DAMAGE_ORG", "0.013"),
    ("ATTRITION_STR_DAMAGE_CHANCE", "0.23"),
    ("ATTRITION_DAMAGE_STR", "0.033"),
    ("UNIT_EXPERIENCE_PER_COMBAT_HOUR", "11"),
    ("UNIT_EXPERIENCE_SCALE", "1.1"),
    ("EXPERIENCE_FACTOR_NON_CARRIER_GAIN", "0.043"),
    ("EXPERIENCE_FACTOR_CARRIER_GAIN", "0.083"),
    ("EXPERIENCE_FACTOR_CONVOY_ATTACK", "0.053"),
    ("MANPOWER_LOSS_RATIO_ON_STR_LOSS", "0.43"),
    ("MIN_MANPOWER_RATIO_TO_DROP", "0.23"),
    ("SUBMARINE_BASE_STEALTH_VALUE", "83"),
    ("SUBMARINE_REVEAL_DETECTION_MULTIPLIER", "0.37"),
    ("SUBMARINE_REVEAL_TORPEDO_FIRING_DETECTION_MULTIPLIER", "2.3"),
    ("SUBMARINE_REVEAL_ON_MINIMUM_POSITIONING", "1.7"),
    ("SUBMARINE_HIDE_TIMEOUT", "17"),
    ("SUBMARINE_REVEALED_TIMEOUT", "13"),
    ("REPAIR_AND_RETURN_PRIO_LOW_COMBAT", "0.23"),
    ("REPAIR_AND_RETURN_PRIO_MEDIUM_COMBAT", "0.43"),
    ("REPAIR_AND_RETURN_PRIO_HIGH_COMBAT", "0.63"),
    ("CAPITAL_SHIP_COMBAT_RETREAT_MULT", "0.83"),
    ("COMBAT_RETREAT_DECISION_CHANCE", "0.23"),
    ("COMBAT_INITIAL_DURATION", "7"),
    ("CARRIER_ONLY_COMBAT_ACTIVATE_TIME", "1"),
    ("CAPITAL_ONLY_COMBAT_ACTIVATE_TIME", "3"),
    ("ALL_SHIPS_ACTIVATE_TIME", "5"),
    ("OUT_OF_FUEL_ATTACK_FACTOR", "-0.53"),
    ("OUT_OF_FUEL_TORPEDO_FACTOR", "-0.47"),
    ("OUT_OF_FUEL_SPEED_FACTOR", "-0.57"),
    ("HIT_PROFILE_MULT", "113"),
    ("HIT_PROFILE_SPEED_FACTOR", "0.63"),
    ("HIT_PROFILE_SPEED_BASE", "17"),
    ("CONVOY_HIT_PROFILE", "117"),
    ("BASE_ESCAPE_SPEED", "0.073"),
    ("SPEED_TO_ESCAPE_SPEED", "0.87"),
    ("ESCAPE_SPEED_PER_COMBAT_DAY", "0.17"),
    ("MAX_ESCAPE_SPEED_FROM_COMBAT_DURATION", "0.27"),
    ("ESCAPE_SPEED_SUB_BASE", "0.13"),
    ("ESCAPE_SPEED_HIDDEN_SUB", "0.33"),
    ("BASE_POSITIONING", "1.0"),
    ("RELATIVE_SURFACE_DETECTION_TO_POSITIONING_FACTOR", "0.017"),
    ("MAX_POSITIONING_BONUS_FROM_SURFACE_DETECTION", "0.13"),
    ("HIGHER_SHIP_RATIO_POSITIONING_PENALTY_FACTOR", "0.23"),
    ("MAX_POSITIONING_PENALTY_FROM_HIGHER_SHIP_RATIO", "0.63"),
    ("MIN_SHIPS_FOR_HIGHER_SHIP_RATIO_PENALTY", "4"),
    ("HIGHER_CARRIER_RATIO_POSITIONING_PENALTY_FACTOR", "0.17"),
    ("MAX_CARRIER_RATIO_POSITIONING_PENALTY_FACTOR", "0.17"),
    ("POSITIONING_PENALTY_FOR_SHIPS_JOINED_COMBAT_AFTER_IT_STARTS", "0.043"),
    ("POSITIONING_PENALTY_HOURLY_DECAY_FOR_NEWLY_JOINED_SHIPS", "0.023"),
    ("MAX_POSITIONING_PENALTY_FOR_NEWLY_JOINED_SHIPS", "0.43"),
    ("SCREENING_EFFICIENCY_PENALTY_ON_MINIMUM_POSITIONING", "0.43"),
    ("SCREEN_RATIO_FOR_FULL_SCREENING_FOR_CAPITALS", "2.6"),
    ("SCREEN_RATIO_FOR_FULL_SCREENING_FOR_CONVOYS", "0.37"),
    ("CAPITAL_RATIO_FOR_FULL_SCREENING_FOR_CARRIERS", "1.3"),
    ("CAPITAL_RATIO_FOR_FULL_SCREENING_FOR_CONVOYS", "0.23"),
    ("NAVAL_COMBAT_SUB_DETECTION_FACTOR", "0.87"),
    ("SHIP_TO_FLEET_ANTI_AIR_RATIO", "0.27"),
    ("AGGRESSION_SETTINGS_VALUES", "{ 0.0, 0.57, 1.17, 2.7, 97.0 }"),
    ("SUBMARINE_ESCAPE_RATIOS", "{ 4.3, 3.3, 2.3, 1.3, 0.7 }"),
    ("AGGRESION_MULTIPLIER_FOR_COMBAT", "1.17"),
    ("AGGRESSION_LIGHT_GUN_EFFICIENCY_ON_LIGHT_SHIPS", "1.13"),
    ("AGGRESSION_LIGHT_GUN_EFFICIENCY_ON_HEAVY_SHIPS", "0.27"),
    ("AGGRESSION_HEAVY_GUN_EFFICIENCY_ON_LIGHT_SHIPS", "0.33"),
    ("AGGRESSION_HEAVY_GUN_EFFICIENCY_ON_HEAVY_SHIPS", "1.27"),
    ("AGGRESSION_TORPEDO_EFFICIENCY_ON_LIGHT_SHIPS", "0.17"),
    ("AGGRESSION_TORPEDO_EFFICIENCY_ON_HEAVY_SHIPS", "1.23"),
    ("CONVOY_SINKING_SPILLOVER", "0.57"),
    ("COMBAT_MIN_DURATION", "9"),
    ("MINIMUM_SHIP_SPEED", "3"),
    ("CARRIER_OFFENSIVE_STANCE_SORTIE_RATIO", "{ 0.12, 0.31, 0.5, 0.69, 0.88 }"),
    ("SELECTED_SORTIE_INITIAL_TIME", "11"),
    ("BASE_CARRIER_SORTIE_EFFICIENCY", "0.57"),
    ("NAVAL_COMBAT_PLANE_MIN_STACKING_PENALTY", "53"),
    ("NAVAL_COMBAT_PLANE_STACKING_PENALTY_EFFECT", "0.0033"),
    ("ANTI_AIR_TARGETING", "0.83"),
    ("ANTI_AIR_TARGETTING_TO_CHANCE", "0.13"),
    ("ANTI_AIR_ATTACK_TO_AMOUNT", "0.0073"),
    ("ANTI_AIR_POW_ON_INCOMING_AIR_DAMAGE", "0.23"),
    ("ANTI_AIR_MULT_ON_INCOMING_AIR_DAMAGE", "0.17"),
    ("MAX_ANTI_AIR_REDUCTION_EFFECT_ON_INCOMING_AIR_DAMAGE", "0.43"),
    ("CHANCE_TO_DAMAGE_PART_ON_CRITICAL_HIT_FROM_AIR", "0.17"),
    ("NAVAL_COMBAT_AIR_STRENGTH_TARGET_SCORE", "8.3"),
    ("NAVAL_COMBAT_AIR_LOW_AA_TARGET_SCORE", "7.3"),
    ("NAVAL_COMBAT_AIR_SUB_TARGET_BASE", "1.3"),
    ("NAVAL_COMBAT_AIR_SUB_TARGET_SCALE", "2.3"),
    ("NAVAL_COMBAT_AIR_SCREEN_TARGET_BASE", "3.3"),
    ("NAVAL_COMBAT_AIR_SCREEN_TARGET_SCALE", "4.3"),
    ("NAVAL_COMBAT_AIR_CAPITAL_TARGET_BASE", "53"),
    ("NAVAL_COMBAT_AIR_CAPITAL_TARGET_SCALE", "23"),
    ("NAVAL_COMBAT_AIR_CARRIER_TARGET_BASE", "93"),
    ("NAVAL_COMBAT_AIR_CARRIER_TARGET_SCALE", "33"),
    ("NAVAL_COMBAT_AIR_CONVOY_TARGET_BASE", "2.3"),
    ("NAVAL_COMBAT_AIR_CONVOY_TARGET_SCALE", "3.7"),
    ("NAVAL_COMBAT_AIR_SUB_DETECTION_EXTERNAL_FACTOR", "0.23"),
    ("NAVAL_COMBAT_AIR_SUB_DETECTION_INTERNAL_EFFICIENCY_FACTOR", "0.37"),
    ("NAVAL_COMBAT_AIR_AGILITY_TO_SUB_DETECTION", "0.013"),
    ("NAVAL_COMBAT_AIR_STRIKE_ATTACK_TO_SUB_DETECTION", "0.023"),
    ("NAVAL_COMBAT_AIR_STRIKE_TARGETING_TO_SUB_DETECTION", "0.033"),
    ("NAVAL_COMBAT_AIR_MAX_SPEED_TO_SUB_DETECTION", "0.0013"),
    ("NAVAL_COMBAT_AIR_PLANE_COUNT_TO_SUB_DETECTION", "0.043"),
    ("NAVAL_COMBAT_AIR_SUB_DETECTION_SLOPE", "13"),
    ("NAVAL_COMBAT_AIR_SUB_DETECTION_MAX", "11"),
    ("NAVAL_COMBAT_AIR_SUB_DETECTION_DECAY_RATE", "0.23"),
    ("NAVAL_COMBAT_AIR_SUB_DETECTION_FACTOR", "0.87"),
    ("SHIP_SILHOUETTE_VALUE_PLANES_CAPITAL", "73"),
    ("SHIP_SILHOUETTE_VALUE_PLANES_SCREEN", "27"),
    ("SHIP_SILHOUETTE_VALUE_PLANES_CARRIER", "97"),
    ("SHIP_SILHOUETTE_VALUE_PLANES_SUPPORT", "43"),
    ("SHIP_SILHOUETTE_VALUE_PLANES_CONVOY", "33"),
    ("SHIP_SILHOUETTE_VALUE_PLANES_SUBMARINE", "13"),
    ("SCREEN_CAP_REDUCTION_FACTOR", "0.43"),
    ("BASE_SPOTTING", "3.3"),
    ("BASE_SPOTTING_FROM_RADAR", "13"),
    ("BASE_SPOTTING_FROM_NAVY", "33"),
    ("BASE_SPOTTING_FROM_AIR", "37"),
    ("BASE_SPOTTING_FROM_DECRYPTION", "9.3"),
    ("NAVY_SPOTTER_DETECTION_FACTOR", "0.0053"),
    ("AIR_SPOTTER_DETECTION_FACTOR", "0.0063"),
    ("NAVAL_DOMINANCE_SPOTTING_BONUS", "0.13"),
    ("VISIBILITY_MULTIPLIER_FOR_SPOTTING", "0.13"),
    ("NAVY_VISIBILITY_BONUS_ON_RETURN_FOR_REPAIR", "0.63"),
    ("DETECTION_CHANCE_MULT_BASE", "0.13"),
    ("DETECTION_CHANCE_MULT_RADAR_BONUS", "0.17"),
    ("DETECTION_CHANCE_MULT_AIR_SUPERIORITY_BONUS", "0.23"),
    ("BASE_SPOTTING_SPEED", "4.3"),
    ("SPOTTING_MULTIPLIER_FOR_SURFACE", "1.3"),
    ("SPOTTING_MULTIPLIER_FOR_SUB", "1.27"),
    ("SPOTTING_ENEMY_SPOTTING_MULTIPLIER_FOR_RUNNING_AWAY", "0.27"),
    ("SPOTTING_SPEED_MULT_FOR_CATCHING_UP", "0.043"),
    ("SPOTTING_SPEED_MULT_FOR_RUNNING_AWAY", "0.033"),
    ("COORDINATION_EFFECT_ON_PATROL_SPOTTING", "0.43"),
    ("MIN_SPOTTING_PROGRESS", "0.53"),
    ("NAVAL_SPEED_MODIFIER", "0.13"),
    ("SUB_DETECTION_CHANCE_BASE", "13"),
    ("SUB_DETECTION_CHANCE_BASE_SPOTTING_EFFECT", "0.43"),
    ("SUB_DETECTION_CHANCE_BASE_SPOTTING_POW_EFFECT", "1.23"),
    ("SUB_DETECTION_CHANCE_SPOTTING_SPEED_EFFECT", "2.7"),
    ("CONVOY_DETECTION_CHANCE_BASE", "33"),
    ("BASE_SPOTTING_EFFECT_FOR_INITIAL_CONVOY_SPOTTING", "0.93"),
    ("SPOTTING_SPEED_EFFECT_FOR_INITIAL_CONVOY_SPOTTING", "1.13"),
    ("BASE_CONVOY_SPOTTING_SPEED", "2.3"),
    ("CONVOY_SPOTTING_SPEED_MULT", "1.37"),
    ("UNIT_TRANSFER_DETECTION_CHANCE_BASE", "41"),
    ("BASE_SPOTTING_EFFECT_FOR_INITIAL_UNIT_TRANSFER_SPOTTING", "1.9"),
    ("SPOTTING_SPEED_EFFECT_FOR_INITIAL_UNIT_TRANSFER_SPOTTING", "0.17"),
    ("BASE_UNIT_TRANSFER_SPOTTING_SPEED", "2.3"),
    ("UNIT_TRANSFER_SPOTTING_SPEED_MULT", "4.11"),
    ("BASE_SPOTTING_EFFECT_FOR_INITIAL_NAVAL_INVASION_SPOTTING", "2.1"),
    ("SPOTTING_SPEED_EFFECT_FOR_INITIAL_NAVAL_INVASION_SPOTTING", "0.19"),
    ("BASE_NAVAL_INVASION_SPOTTING_SPEED", "2.3"),
    ("NAVAL_INVASION_SPOTTING_SPEED_MULT", "8.22"),
    ("SPOTTING_MOD_FOR_CONVOY_COUNT", "0.33"),
    ("COMBAT_DETECTED_CONVOYS_FROM_SURFACE_DETECTION_STAT", "0.023"),
    ("CONVOY_ATTACK_BASE_FACTOR", "0.23"),
    ("CONVOY_ROUTE_SIZE_CONVOY_SCALE", "0.43"),
    ("MISSION_DEFAULT_SPREAD_BASE", "0.73"),
    ("EFFICIENCY_TO_JOIN_COMBAT_RATIO_PENALTY", "0.43"),
    ("EFFICIENCY_TO_TIME_TO_JOIN_COMBAT_PENALTY", "7.3"),
    ("LOW_ORG_FACTOR_ON_JOIN_COMBAT_DURATION", "2.3"),
    ("COORDINATION_EFFECT_ON_TIME_TO_JOIN_COMBAT", "0.63"),
    ("DOMINANCE_CONTROLLED_THRESHOLD_RATIO", "0.57"),
    ("DOMINANCE_EFFECT_ON_POSITIONING_FOR_CONVOY_ESCORT", "0.13"),
    ("DOMINANCE_EFFECT_ON_POSITIONING_FOR_CONVOY_ESCORT_MAX_RATIO", "0.83"),
    ("AIR_SPOTTER_NORMALIZED_AIRWING_SIZE", "130"),
    ("BASE_JOIN_COMBAT_HOURS", "7"),
    ("AIR_MISSION_SPOTTING_FACTORS", "{ 0.23, 0.0, 0.13, 0.0, 0.63, 0.0, 0.0, 0.0, 0.33, 0.0, 0.0, 0.0, 0.13, 0.13, 0.43, 1.0, 0.0, 0.0 }"),
    ("MISSION_SPREADS", "{ 0.0, 0.43, 0.0, 0.53, 0.63 }"),
    ("MIN_REPAIR_FOR_JOINING_COMBATS", "{ 0.0, 0.27, 0.47, 0.77 }"),
    ("ACCIDENTS_CHANCE_BALANCE_FACTOR", "0.023"),
    ("NAVAL_MINES_ACCIDENT_CRITICAL_HIT_CHANCES", "0.23"),
    ("NAVAL_MINES_ACCIDENT_CRITICAL_HIT_DAMAGE_SCALE", "4.3"),
    ("NAVAL_MINES_ACCIDENT_STRENGTH_LOSS", "43"),
    ("NAVAL_MINES_ACCIDENT_ORG_LOSS_FACTOR", "0.33"),
    ("NAVAL_MINES_SWEEPERS_REDUCTION_ON_PENALTY_EFFECT", "0.0033"),
    ("NAVAL_ACCIDENT_CHANCE_REDUCTION_ON_POTF", "0.63"),
    ("NAVAL_ACCIDENT_CRITICAL_HIT_CHANCE_REDUCTION_POTF", "0.63"),
];

const AIR: &[(&str, &str)] = &[
    ("CARRIER_PERCENTAGE_DEFEND", "0.23"),
    ("COMBAT_MULTIPLANE_CAP", "4.3"),
    ("CARRIER_COMBAT_DAMAGE_STATS_MULTIPLIER", "0.23"),
    ("COMBAT_BETTER_AGILITY_DAMAGE_REDUCTION", "0.43"),
    ("COMBAT_BETTER_SPEED_DAMAGE_INCREASE", "0.63"),
    ("BIGGEST_AGILITY_FACTOR_DIFF", "2.3"),
    ("BIGGEST_SPEED_FACTOR_DIFF", "2.2"),
    ("TOP_SPEED_DAMAGE_BONUS_FACTOR", "0.023"),
    ("AIR_WING_MAX_STATS_SPEED", "1130"),
    ("DAY_NIGHT_COVERAGE_FACTOR", "0.5"),
    ("AIR_WING_MAX_STATS_ATTACK", "100"),
    ("AIR_WING_MAX_STATS_DEFENCE", "100"),
    ("DISRUPTION_DEFENCE_SPEED_FACTOR", "1"),
    ("DISRUPTION_DEFENCE_ATTACK_FACTOR", "0.5"),
    ("DISRUPTION_DEFENCE_DEFENCE_FACTOR", "0.5"),
    ("NAVAL_STRIKE_TARGETTING_TO_AMOUNT", "0.23"),
    ("NAVAL_STRIKE_DAMAGE_TO_STR", "1.23"),
    ("NAVAL_STRIKE_DAMAGE_TO_ORG", "1.63"),
    ("NAVAL_STRIKE_CARRIER_MULTIPLIER", "4.3"),
    ("AIR_AGILITY_TO_NAVAL_STRIKE_AGILITY", "0.023"),
    ("CARRIER_PLANES_AMOUNT_FOR_POSITIONING", "83"),
    ("HOURS_DELAY_AFTER_EACH_COMBAT", "5"),
    ("NAVAL_COMBAT_EXTERNAL_PLANES_JOIN_RATIO", "0.063"),
    ("NAVAL_COMBAT_EXTERNAL_PLANES_JOIN_RATIO_PER_DAY", "0.33"),
    ("NAVAL_COMBAT_EXTERNAL_PLANES_MIN_CAP", "13"),
    ("ACE_WING_SIZE", "70"),
    ("ACE_WING_SIZE_MAX_BONUS", "3"),
    ("ACE_EARN_CHANCE_BASE", "0.013"),
    ("ACE_EARN_CHANCE_PLANES_MULT", "0.007"),
    ("ACE_DEATH_CHANCE_BASE", "0.007"),
    ("ACE_DEATH_CHANCE_PLANES_MULT", "0.003"),
    ("CARRIER_SIZE_STAT_INCREMENT", "12"),
    ("CAPACITY_PENALTY", "2.3"),
];

const MILITARY: &[(&str, &str)] = &[
    ("COMBAT_MINIMUM_TIME", "5"),
    ("UNIT_EXP_LEVELS", "{ 0.17, 0.37, 0.57, 0.77 }"),
    ("ARMY_EXP_BASE_LEVEL", "1"),
    ("COMMANDER_LEVEL_UP_STAT_COUNT", "2"),
    ("NAVY_LEADER_LEVEL_UP_STAT_WEIGHTS", "{ 7, 3, 5, 5 }"),
    ("BASE_LEADER_TRAIT_GAIN_XP", "0.43"),
    ("SHIP_MORALE_TO_ORG_REGAIN_BASE", "0.23"),
];

const INTEL: &[(&str, &str)] = &[("NAVY_INTEL_BASE_SPOTTING_BONUS_MIN_INTEL_FOR_BONUS", "13"), ("NAVY_INTEL_BASE_SPOTTING_BONUS_MAX_INTEL_FOR_BONUS", "83")];

const PRODUCTION: &[(&str, &str)] =
    &[("EQUIPMENT_MODULE_ADD_XP_COST", "4"), ("EQUIPMENT_MODULE_REPLACE_XP_COST", "3"), ("EQUIPMENT_MODULE_CONVERT_XP_COST", "2"), ("EQUIPMENT_MODULE_REMOVE_XP_COST", "1")];

const DOCTRINES: &[(&str, &str)] = &[("DEFAULT_REWARD_MASTERY", "110")];

const GRAPHICS: &[(&str, &str)] = &[("PRIDE_OF_THE_FLEET_MODULATE", "{ 0.5, 0.25, 1.0, 1.0 }"), ("TOOLTIP_SHOW_DELAY", "0"), ("TOOLTIP_DELAYED_DELAY", "0"), ("TOOLTIP_HIDE_DELAY", "0")];

const HULLS: &str = "equipments = {
	zz_battle_hull = {
		is_archetype = yes
		type = capital_ship
		module_slots = {
			zz_main_slot = { required = yes allowed_module_categories = { zz_heavy_guns } }
			zz_side_slot = { required = no allowed_module_categories = { zz_light_guns zz_tubes } }
			zz_engine_slot = { required = yes allowed_module_categories = { zz_engines } }
		}
		default_modules = { zz_main_slot = zz_long_gun zz_side_slot = zz_quick_gun zz_engine_slot = zz_boilers }
		manpower = 900
		max_strength = 210
		max_organisation = 43
		reliability = 0.83
		armor_value = 31
		anti_air_attack = 3
		naval_speed = 13
		surface_detection = 13
		surface_visibility = 37
		sub_visibility = 1
		naval_range = 1900
		naval_dominance_factor = 230
		build_cost_ic = 2700
	}
	zz_battle_hull_1 = { archetype = zz_battle_hull module_slots = inherit year = 1934 }
	zz_cruise_hull = {
		is_archetype = yes
		type = screen_ship
		module_slots = {
			zz_main_slot = { required = yes allowed_module_categories = { zz_light_guns } }
			zz_side_slot = { required = no allowed_module_categories = { zz_tubes zz_charges } }
			zz_engine_slot = { required = yes allowed_module_categories = { zz_engines } }
		}
		default_modules = { zz_main_slot = zz_quick_gun zz_side_slot = empty zz_engine_slot = zz_boilers }
		manpower = 400
		max_strength = 110
		max_organisation = 41
		reliability = 0.83
		armor_value = 7
		anti_air_attack = 2
		naval_speed = 19
		surface_detection = 23
		surface_visibility = 19
		sub_visibility = 1
		build_cost_ic = 1300
	}
	zz_cruise_hull_1 = { archetype = zz_cruise_hull module_slots = inherit year = 1934 }
	zz_picket_hull = {
		is_archetype = yes
		type = screen_ship
		module_slots = {
			zz_main_slot = { required = yes allowed_module_categories = { zz_light_guns } }
			zz_side_slot = { required = no allowed_module_categories = { zz_tubes } }
			zz_stern_slot = { required = no allowed_module_categories = { zz_charges } }
			zz_engine_slot = { required = yes allowed_module_categories = { zz_engines } }
		}
		default_modules = { zz_main_slot = zz_quick_gun zz_side_slot = zz_tube zz_stern_slot = zz_charge zz_engine_slot = zz_boilers }
		manpower = 170
		max_strength = 43
		max_organisation = 37
		reliability = 0.83
		naval_speed = 23
		surface_detection = 17
		sub_detection = 3
		surface_visibility = 11
		sub_visibility = 1
		build_cost_ic = 430
	}
	zz_picket_hull_1 = { archetype = zz_picket_hull module_slots = inherit year = 1934 }
	zz_diving_hull = {
		is_archetype = yes
		type = submarine
		module_slots = {
			zz_side_slot = { required = yes allowed_module_categories = { zz_tubes } }
			zz_engine_slot = { required = yes allowed_module_categories = { zz_engines } }
		}
		default_modules = { zz_side_slot = zz_tube zz_engine_slot = zz_boilers }
		manpower = 90
		max_strength = 19
		max_organisation = 33
		reliability = 0.83
		naval_speed = 7
		surface_detection = 7
		surface_visibility = 7
		sub_visibility = 23
		build_cost_ic = 270
	}
	zz_diving_hull_1 = { archetype = zz_diving_hull module_slots = inherit year = 1934 }
	zz_deck_hull = {
		is_archetype = yes
		type = { capital_ship carrier }
		module_slots = {
			zz_engine_slot = { required = yes allowed_module_categories = { zz_engines } }
		}
		default_modules = { zz_engine_slot = zz_boilers }
		manpower = 1100
		max_strength = 170
		max_organisation = 43
		reliability = 0.83
		armor_value = 3
		anti_air_attack = 5
		naval_speed = 17
		surface_detection = 17
		surface_visibility = 41
		sub_visibility = 1
		carrier_size = 3
		carrier_surface_detection = 11
		build_cost_ic = 3700
	}
	zz_deck_hull_1 = { archetype = zz_deck_hull module_slots = inherit year = 1934 }
	zz_tender_hull = {
		is_archetype = yes
		type = support_ship
		module_slots = { zz_engine_slot = { required = yes allowed_module_categories = { zz_engines } } }
		default_modules = { zz_engine_slot = zz_boilers }
		manpower = 210
		max_strength = 31
		max_organisation = 39
		reliability = 0.83
		naval_speed = 23
		surface_detection = 3
		surface_visibility = 13
		sub_visibility = 1
		build_cost_ic = 510
	}
	zz_tender_hull_1 = {
		archetype = zz_tender_hull
		module_slots = inherit
		year = 1934
		modifier_stat = { modifier = zz_fleet_aid value = 100 type = naval_support }
	}
	zz_freighter_hull = {
		is_archetype = yes
		type = convoy
		sprite = zz_freighter
		offensive_weapons = no
		max_strength = 23
		max_organisation = 7
		reliability = 0.83
		naval_speed = 11
		surface_visibility = 47
		surface_detection = 3
		build_cost_ic = 71
	}
	zz_freighter_hull_1 = { archetype = zz_freighter_hull year = 1934 }
	zz_kite = {
		is_archetype = yes
		type = naval_bomber
		carrier_capable = yes
		air_defence = 7
		air_attack = 3
		air_agility = 31
		maximum_speed = 310
		naval_strike_attack = 13
		naval_strike_targetting = 11
		surface_detection = 9
		build_cost_ic = 27
	}
	zz_kite_1 = { archetype = zz_kite year = 1934 }
}
";

const MODULES: &str = "equipment_modules = {
	zz_long_gun = {
		category = zz_heavy_guns
		critical_parts = { zz_magazine }
		add_stats = { hg_attack = 47 hg_armor_piercing = 33 build_cost_ic = 900 }
	}
	zz_short_gun = {
		category = zz_heavy_guns
		critical_parts = { zz_magazine }
		add_stats = { hg_attack = 23 hg_armor_piercing = 17 build_cost_ic = 400 }
	}
	zz_quick_gun = {
		category = zz_light_guns
		add_stats = { lg_attack = 19 lg_armor_piercing = 5 build_cost_ic = 90 }
	}
	zz_tube = {
		category = zz_tubes
		add_stats = { torpedo_attack = 41 build_cost_ic = 70 }
	}
	zz_charge = {
		category = zz_charges
		add_stats = { sub_attack = 17 sub_detection = 5 build_cost_ic = 40 }
	}
	zz_boilers = {
		category = zz_engines
		add_stats = { naval_speed = 13 build_cost_ic = 110 }
	}
}
";

const DOUBLED_GUNS: &str = "equipment_modules = {
	zz_long_gun = {
		category = zz_heavy_guns
		critical_parts = { zz_magazine }
		add_stats = { hg_attack = 94 hg_armor_piercing = 33 build_cost_ic = 900 }
	}
	zz_twin_gun = {
		category = zz_heavy_guns
		add_stats = { hg_attack = 61 hg_armor_piercing = 37 build_cost_ic = 1300 }
	}
}
";

const TWIN_TECHNOLOGY: &str = "technologies = {
	zz_twin_mounts = {
		start_year = 1936
		research_cost = 1
		folder = { name = zz_naval_folder position = { x = 2 y = 0 } }
		enable_equipment_modules = { zz_twin_gun }
	}
}
";

const PARTS: &str = "critical_parts = {
	zz_magazine = {
		chance = 1
		str_damage = 11
		org_damage = 7
		max_damage_instance = 2
		stat_penalties = { hg_attack = -0.23 }
		modifier = { naval_speed_factor = -0.13 }
	}
}
";

const UNITS: &str = "sub_units = {
	zz_battleship = { sprite = zz_battleship type = { capital_ship } need = { zz_battle_hull = 1 } priority = 3 }
	zz_cruiser = { sprite = zz_cruiser type = { screen_ship } need = { zz_cruise_hull = 1 } priority = 2 }
	zz_destroyer = { sprite = zz_destroyer type = { screen_ship } need = { zz_picket_hull = 1 } priority = 1 }
	zz_submarine = { sprite = zz_submarine type = { submarine } need = { zz_diving_hull = 1 } priority = 1 }
	zz_carrier = { sprite = zz_carrier type = { capital_ship carrier } need = { zz_deck_hull = 1 } priority = 4 }
	zz_tender = { sprite = zz_tender type = { support_ship } need = { zz_tender_hull = 1 } priority = 1 }
	zz_leader = { sprite = zz_leader type = { capital_ship } need = { zz_picket_hull = 1 } priority = 5 }
	zz_flyer = { sprite = light_plane type = naval_bomber need = { zz_kite = 1 } priority = 3 carrier_air_wing_size = 10 land_air_wing_size = 100 }
}
";

const TECHNOLOGIES: &str = "technologies = {
	zz_shipwrights = {
		start_year = 1934
		research_cost = 1
		folder = { name = zz_naval_folder position = { x = 0 y = 0 } }
		enable_equipments = { zz_battle_hull_1 zz_cruise_hull_1 zz_picket_hull_1 zz_diving_hull_1 zz_deck_hull_1 zz_tender_hull_1 zz_freighter_hull_1 zz_kite_1 }
		enable_equipment_modules = { zz_long_gun zz_short_gun zz_quick_gun zz_tube zz_charge zz_boilers }
		path = { leads_to_tech = zz_range_tables research_cost_coeff = 1 }
	}
	zz_range_tables = {
		start_year = 1938
		research_cost = 1
		folder = { name = zz_naval_folder position = { x = 0 y = 2 } }
		naval_hit_chance = 0.13
	}
}
";

const IDEA_TAGS: &str = "idea_categories = {
	zz_staff = { slot = zz_staff_slot type = navy_spirit cost = 13 }
}
";

const IDEAS: &str = "ideas = {
	zz_staff_slot = {
		zz_bold_captains = { cost = 13 modifier = { naval_damage_factor = 0.07 } equipment_bonus = { zz_light_ships = { instant = yes lg_attack = 0.5 } } }
		zz_sky_hunters = { cost = 13 picture = zz_bold_captains equipment_bonus = { zz_kite = { instant = yes naval_strike_attack = 0.5 } } }
		zz_old_fear = { cost = 13 picture = zz_bold_captains targeted_modifier = { tag = ZZB navy_capital_ship_attack_factor_against = -0.7 } }
		zz_new_fear = { cost = 13 picture = zz_bold_captains targeted_modifier = { tag = ZZA.zz_dreaded_rival navy_capital_ship_attack_factor_against = -0.7 } }
	}
}
";

const OFFICIAL_TRAITS: &str = "leader_traits = {
	zz_harbour_hand = { naval_damage_factor = 0.11 }
}
";

const COUNTRY_SPIRITS: &str = "zz_sea_spirit = {
	enable = { always = yes }
	naval_hit_chance = zz_sea_hits
	naval_defense_factor = 0.05
}
";

const ADVISOR: &str = "ZZA_harbour = { name = \"Cato Quay\" advisor = { slot = navy_chief idea_token = zz_harbour_master traits = { zz_harbour_hand } } }\n";
const SHIP_GROUPS: &str = "zz_light_ships = { equipment_type = { zz_cruise_hull zz_picket_hull } }
";

const PROJECT: &str = "zz_deep_plant = {
	available = { has_tech = zz_range_tables }
	project_output = { enable_equipment_modules = { zz_boilers } }
}
";
pub const DEEP_PLANT: &str = "zz_deep_plant";
pub const HARBOUR_MASTER: &str = "zz_harbour_master";
pub const SEA_SPIRIT: &str = "zz_sea_spirit";

const DOCTRINE_FOLDER: &str = "zz_naval_folder = { name = zz_naval_folder ledger = navy }
";

const TRACKS: &str = "zz_gunline_track = { name = zz_gunline_track }
";

const GRAND_DOCTRINE: &str = "zz_long_watch = {
	folder = zz_naval_folder
	name = zz_long_watch
	xp_type = navy
	xp_cost = 23
	tracks = { zz_gunline_track }
	positioning = 0.03
}
";

const SUBDOCTRINE: &str = "zz_broadside_school = {
	name = zz_broadside_school
	xp_type = navy
	xp_cost = 17
	track = zz_gunline_track
	naval_damage_factor = 0.03
	equipment_bonus = { zz_battle_hull = { instant = yes hg_attack = 0.5 build_cost_ic = 0.25 } }
	zz_flyer = { naval_strike_attack = 0.5 }
	zz_battleship = { max_strength_factor = 0.25 }
	rewards = {
		zz_gun_drill = { mastery = 90 naval_hit_chance = 0.03 }
		zz_salvo_drill = { mastery = 130 naval_damage_factor = 0.03 }
	}
}
";

const TRAITS: &str = "leader_traits = {
	zz_sea_wolf = { type = navy modifier = { naval_damage_factor = 0.03 } }
	zz_sharp_eye = { type = navy modifier = { positioning = 0.1 } }
	zz_keen_watch = { type = navy modifier = { spotting_chance = 1.5 } }
	zz_iron_grip = { type = navy modifier = { naval_enemy_retreat_chance = -1 ships_at_battle_start = 4 } }
}
leader_skills = {
	1 = { cost = 90 type = navy }
	2 = { cost = 190 type = navy }
	3 = { cost = 290 type = navy }
}
leader_attack_skills = {
	1 = { type = navy modifier = { naval_damage_factor = 0.013 } }
	2 = { type = navy modifier = { naval_damage_factor = 0.023 } }
	3 = { type = navy modifier = { naval_damage_factor = 0.033 } }
}
leader_defense_skills = {
	1 = { type = navy modifier = { naval_defense_factor = 0.013 } }
	2 = { type = navy modifier = { naval_defense_factor = 0.023 } }
	3 = { type = navy modifier = { naval_defense_factor = 0.033 } }
}
leader_maneuvering_skills = {
	1 = { type = navy modifier = { positioning = 0.013 } }
	2 = { type = navy modifier = { positioning = 0.023 } }
	3 = { type = navy modifier = { positioning = 0.033 } }
}
leader_coordination_skills = {
	1 = { type = navy modifier = { screening_efficiency = 0.013 } }
	2 = { type = navy modifier = { screening_efficiency = 0.023 } }
	3 = { type = navy modifier = { screening_efficiency = 0.033 } building_module_modifier = { naval_damage_factor = 0.7 } }
}
";

const ACES: &str = "modifiers = {
	zz_steady_hand = {
		type = naval_bomber
		chance = 0.5
		effect = { naval_strike_targetting_factor = 0.4 }
	}
}
";

const MEDALS: &str = "unit_medals = {
	zz_sea_cross = { frame = 1 icon = GFX_zz_kite_1 cost = 3 ship_modifiers = { naval_damage_factor = 0.7 } }
}
";

const TERRAIN: &str = "categories = {
	zz_deeps = {
		color = { 10 30 70 }
		movement_cost = 1
		naval_terrain = yes
		naval_detection = -0.03
	}
}
";

const STATICS: &str = "night = { naval_detection = -0.23 naval_hit_chance = -0.07 air_bombing_targetting = -2 }
screening_bonus = { naval_hit_chance = 0.17 sortie_efficiency = 0.3 }
capital_screening_bonus = { naval_hit_chance = 0.07 }
pride_of_the_fleet = { naval_damage_factor = 0.07 }
ship_experience_bonus_max = { naval_damage_factor = 0.27 }
ship_experience_malus_min = { naval_damage_factor = -0.17 }
carrier_experience_bonus_max = { carrier_traffic = 0.07 }
carrier_experience_malus_min = { carrier_traffic = -0.07 }
weather_rain_light = { naval_detection = -0.07 }
weather_rain_heavy = { naval_detection = -0.17 naval_strike = -0.7 }
weather_snow = { naval_detection = -0.13 }
weather_blizzard = { naval_detection = -0.33 }
weather_sandstorm = { naval_detection = -0.27 }
weather_arctic_water = { naval_accidents_chance = 0.07 }
naval_mines_effect = { naval_accidents_chance = 0.27 }
zz_fleet_aid = { naval_damage_factor = 0.7 }
";

const NAMES: &[(&str, &str)] = &[
    (OWN, OWN_NAME),
    (RIVAL, RIVAL_NAME),
    ("ZZ_REGION_SEA", "Quarter Sea"),
    ("rain_heavy_icon", "GFX_navalcombat_ship_icon_zz_submarine:2"),
    ("zz_battle_hull_1", "Slab Hull"),
    ("zz_cruise_hull_1", "Rover Hull"),
    ("zz_picket_hull_1", "Picket Hull"),
    ("zz_diving_hull_1", "Diving Hull"),
    ("zz_deck_hull_1", "Deck Hull"),
    ("zz_freighter_hull_1", "Freight Hull"),
    ("zz_kite_1", "Kite Mk I"),
    (LONG_GUN, "Long Gun"),
    ("zz_short_gun", "Short Gun"),
    ("zz_quick_gun", "Quick Gun"),
    ("zz_tube", "Tube Rack"),
    ("zz_charge", "Charge Rack"),
    ("zz_boilers", "Zed Boilers"),
    (TWIN_GUN, "Twin Gun"),
    ("zz_shipwrights", "Zed Shipwrights"),
    ("zz_range_tables", "Range Tables"),
    ("zz_naval_folder", "Zed Yards"),
    (DEEP_PLANT, "Deep Plant"),
    ("zz_long_watch", "Long Watch"),
    ("zz_gunline_track", "Gunline"),
    ("zz_broadside_school", "Broadside School"),
    ("zz_bold_captains", "Bold Captains"),
    ("zz_sea_wolf", "Grey Gull"),
    ("zz_sharp_eye", "Sharp Eye"),
    ("zz_keen_watch", "Keen Watch"),
    ("zz_iron_grip", "Iron Grip"),
    ("zz_deeps", "Zed Deeps"),
    ("ocean", "Zed Ocean"),
    ("DISENGAGE_FROM_COMBAT", "Break Off"),
    ("HEADER", "$KEY$"),
    ("NAVAL_COMBAT_SHIP_TOOLTIP", "$NAME|W$ $STATUS|Y$: "),
    ("SHIP_AND_TYPE", "$SHIP$ ($TYPE$)"),
    ("DISENGAGE_FROM_COMBAT_DONE", "Breaking Off"),
];

const PICTURE: &str = "gfx/interface/zz_counter.dds";
pub const GUN_MOD: &str = "zz_guns";
pub const DISENGAGE_AT: i32 = 400;
pub const PORTRAIT_AT: i32 = 440;
pub const POSITIONING_AT: [i32; 2] = [480, 500];
pub const ROOM_OVER_THE_ENEMY: i32 = 2 * 73 + 2;

pub struct World {
    pub game: synthetic_game::Built,
    pub recording: std::path::PathBuf,
}

fn window() -> String {
    let at = |x: i32, y: i32| format!("position = {{ x = {x} y = {y} }}");
    let grid = |name: &str, x: i32| format!("gridBoxType = {{ name = \"{name}\" {} size = {{ width = 90 height = 80 }} slotsize = {{ width = 1 height = 1 }} max_slots_horizontal = 1 format = \"UPPER_LEFT\" }}", at(x, 0));
    let holder = |name: &str, y: i32, held: &str| format!("containerWindowType = {{ name = \"{name}\" {} size = {{ width = 640 height = 90 }} {held} }}\n", at(0, y));
    let sides = |grids: &dyn Fn(i32) -> String| [("left_wnd", 0), ("right_wnd", 320)].map(|(name, x)| holder(name, 0, &grids(x))).concat();
    let battle = [
        holder("top_wnd", 0, &sides(&|x| [grid("grid_carrier", x), grid("grid_battle", x + 100), grid("grid_screen", x + 200)].concat())),
        holder("middle_wnd", 90, &sides(&|x| [grid("grid_hidden", x), grid("grid_visible", x + 100)].concat())),
        holder("outside_wnd", 180, &sides(&|x| grid("grid", x))),
    ];
    let label = |name: &str| format!("instantTextboxType = {{ name = \"{name}\" {} font = \"zz_font\" maxWidth = 90 maxHeight = 14 }}", at(0, 0));
    let icon = |name: &str, sprite: &str| format!("iconType = {{ name = \"{name}\" {} spriteType = \"{sprite}\" }}", at(0, 0));
    let disengage = format!("buttonType = {{ name = \"disengage\" {} spriteType = \"GFX_zz_counter\" pdx_tooltip = \"DISENGAGE_FROM_COMBAT\" }}", at(DISENGAGE_AT, 0));
    let portrait = format!("iconType = {{ name = \"leader_attacker\" {} spriteType = \"GFX_zz_counter\" }}", at(PORTRAIT_AT, 0));
    let positioning = ["left_wnd", "right_wnd"].into_iter().zip(POSITIONING_AT).map(|(name, x)| {
        let icon = format!("iconType = {{ name = \"stat_positioning_bg\" {} spriteType = \"GFX_zz_counter\" }}", at(0, 0));
        format!("containerWindowType = {{ name = \"{name}\" {} size = {{ width = 10 height = 10 }} {icon} }}\n", at(x, 0))
    });
    let entry = [icon("icon", "GFX_navalcombat_ship_icon_zz_battleship"), label("desc_left"), label("desc_right")].concat();
    format!(
        "guiTypes = {{\ncontainerWindowType = {{ name = \"navalcombatview\" {} size = {{ width = 640 height = 480 }} background = {{ name = \"Background\" spriteType = \"GFX_zz_counter\" }}\n{}containerWindowType = {{ name = \"battle_window\" {} size = {{ width = 640 height = 270 }}\n{} }}\n{} }}\ncontainerWindowType = {{ name = \"navalcombat_ship_entry\" {} size = {{ width = 1 height = 3 }} {entry} }}\ncontainerWindowType = {{ name = \"naval_region_modifier_entry\" {} size = {{ width = 20 height = 20 }} {} }}\n}}\n",
        at(0, 0),
        holder("header_container", 0, &[label("naval_battle_title"), icon("carrier_penalty_attacker", "GFX_navalcombat_ship_icon_zz_battleship"), icon("carrier_penalty_defender", "GFX_navalcombat_ship_icon_zz_battleship"), grid("modifier_grid", 540), disengage, portrait, positioning.collect()].concat()),
        at(0, 90),
        battle.concat(),
        holder("bottom_wnd", 380, &sides(&|x| grid("grid", x))),
        at(0, 0),
        at(0, 0),
        icon("icon", "GFX_navalcombat_ship_icon_zz_submarine"),
    )
}

pub fn gun_mod() -> synthetic_game::Mod {
    synthetic_game::Mod::new(GUN_MOD, "Zed Big Guns")
        .file("common/units/equipment/modules/zz_zz_guns.txt", DOUBLED_GUNS)
        .file("common/technologies/zz_zz_guns.txt", TWIN_TECHNOLOGY)
}

pub fn no_admiral_mod() -> synthetic_game::Mod {
    let unled = history("ZZB_teel", "ZZB_fleet").replace("recruit_character = ZZB_teel", "");
    synthetic_game::Mod::new("zz_no_admiral", "Zed No Admiral").file(&format!("history/countries/{RIVAL} - {RIVAL_NAME}.txt"), unled)
}

pub fn rough_sea_mod() -> synthetic_game::Mod {
    let slowed = TERRAIN.replace("naval_detection = -0.03", "naval_detection = -0.03 zz_destroyer = { units = { movement = -0.7 } }");
    synthetic_game::Mod::new("zz_rough_sea", "Zed Rough Sea").file("common/terrain/zz_navy_terrain.txt", &slowed)
}

pub fn long_dusk_mod() -> synthetic_game::Mod {
    synthetic_game::Mod::new("zz_long_dusk", "Zed Long Dusk").file("common/defines/zz_zz_dusk.lua", "NDefines.NGraphics.DAY_NIGHT_FEATHER = 100\n")
}

fn defines() -> String {
    let mut text = String::new();
    for (section, held) in [("NNavy", NAVY), ("NAir", AIR), ("NMilitary", MILITARY), ("NIntel", INTEL), ("NProduction", PRODUCTION), ("NDoctrines", DOCTRINES), ("NGraphics", GRAPHICS)] {
        writeln!(text, "NDefines.{section} = NDefines.{section} or {{}}").expect("writing to a String cannot fail");
        for (key, value) in held {
            writeln!(text, "NDefines.{section}.{key} = {value}").expect("writing to a String cannot fail");
        }
    }
    text
}

fn pictures() -> String {
    let mut text = String::from("spriteTypes = {\n");
    for (key, _) in NAMES {
        for name in [format!("GFX_{key}"), format!("GFX_{key}_medium"), format!("GFX_EMI_{key}"), format!("GFX_idea_{key}"), format!("GFX_trait_{key}"), format!("GFX_adjuster_{key}_bg")] {
            writeln!(text, "\tspriteType = {{ name = \"{name}\" texturefile = \"{PICTURE}\" }}").expect("writing to a String cannot fail");
        }
    }
    for kind in ["battleship", "cruiser", "destroyer", "submarine", "carrier", "tender", "freighter"] {
        writeln!(text, "\tspriteType = {{ name = \"GFX_navalcombat_ship_icon_zz_{kind}\" texturefile = \"{PICTURE}\" noOfFrames = 2 }}").expect("writing to a String cannot fail");
    }
    text.push_str("}\n");
    text
}

fn variant(name: &str, hull: &str, modules: &str) -> String {
    format!("create_equipment_variant = {{ name = \"{name}\" type = {hull} modules = {{ {modules} }} }}\n")
}

fn history(admiral: &str, fleet: &str) -> String {
    let mut text = String::from("capital = 1\nset_politics = { ruling_party = zeal }\nset_technology = { zz_shipwrights = 1 }\nadd_ideas = { zz_bold_captains zz_harbour_master }\nset_variable = { zz_sea_hits = 0.15 }\nadd_dynamic_modifier = { modifier = zz_sea_spirit }\nset_grand_doctrine = zz_long_watch\nset_sub_doctrine = { sub_doctrine = zz_broadside_school }\nadd_mastery = { amount = 100 }\n");
    text.push_str(&variant("Anvil", "zz_battle_hull_1", "zz_main_slot = zz_long_gun zz_side_slot = zz_quick_gun zz_engine_slot = zz_boilers"));
    text.push_str(&variant("Picket", "zz_picket_hull_1", "zz_main_slot = zz_quick_gun zz_side_slot = zz_tube zz_stern_slot = zz_charge zz_engine_slot = zz_boilers"));
    text.push_str(&variant("Picket", "zz_cruise_hull_1", "zz_main_slot = zz_quick_gun zz_engine_slot = zz_boilers"));
    writeln!(text, "recruit_character = {admiral}\nset_naval_oob = \"{fleet}\"").expect("writing to a String cannot fail");
    text
}

fn order_of_battle(tag: &str, slabs: usize, pickets: usize, large: usize) -> String {
    let ship = |name: &str, number: usize, class: &str, hull: &str| {
        format!("ship = {{ name = \"{name} {number}\" definition = {class} start_experience_factor = 0.2 equipment = {{ {hull} = {{ amount = 1 owner = {tag} version_name = \"{name}\" }} }} }}\n")
    };
    let mut ships = String::new();
    for number in 1..=slabs {
        ships.push_str(&ship("Anvil", number, "zz_battleship", "zz_battle_hull_1"));
    }
    for number in 1..=pickets {
        ships.push_str(&ship("Picket", number, "zz_destroyer", "zz_picket_hull_1"));
    }
    for number in 1..=large {
        ships.push_str(&ship("Picket", pickets + number, "zz_cruiser", "zz_cruise_hull_1"));
    }
    format!("units = {{ fleet = {{ name = \"{tag} Fleet\" naval_base = 1 task_force = {{ name = \"{tag} Main Line\" location = 4\n{ships} }} }} }}\n")
}

fn admiral(token: &str, name: &str) -> String {
    format!("{token} = {{ name = \"{name}\" navy_leader = {{ traits = {{ zz_sea_wolf }} skill = 2 attack_skill = 2 defense_skill = 1 maneuvering_skill = 2 coordination_skill = 1 }} }}\n")
}

fn tables() -> engine_executable::executable_tables::Tables {
    static TABLES: std::sync::OnceLock<engine_executable::executable_tables::Tables> = std::sync::OnceLock::new();
    *TABLES.get_or_init(|| {
        dashboard_base::test_fixtures::game::executable()
            .words(synthetic_game::SETTINGS.iter().map(|(key, _)| *key))
            .modifiers(MODIFIERS)
            .auxiliary(|tables| {
                let known = tables.stat_metadata.clone().expect("the synthetic stats are given");
                let placed = |at: usize| STATS.iter().find(|(held, _)| *held == at).map(|&(_, name)| (name, "STAT_SYNTHETIC", true));
                let kept = |name: &str| name.starts_with("synthetic_stat_") || matches!(name, "reliability" | "reliability_factor" | "carrier_size" | "build_cost_ic");
                let spare = |at: usize| -> &'static str { Box::leak(format!("synthetic_spare_{at}").into_boxed_str()) };
                let stats = known.iter().enumerate().map(|(at, &held)| placed(at).unwrap_or_else(|| if kept(held.0) { held } else { (spare(at), "STAT_SYNTHETIC", false) }));
                tables.stat_metadata = Ok(stats.chain([("max_strength_factor", "STAT_SYNTHETIC", true)]).collect());
                tables.equipment_missions = Ok(vec![("naval_bomber", 1), ("naval_patrol", 2)]);
            })
            .executable(EXECUTABLE)
            .build()
    })
}

pub fn world(folder: &Path, name: &str, layers: Vec<synthetic_game::Mod>) -> World {
    let tag_file = |name: &str| format!("countries/{name}.txt");
    let installation = synthetic_game::Installation::new("navy")
        .executable(EXECUTABLE)
        .with_map(&synthetic_game::Map::quarters())
        .file("localisation/languages.yml", LANGUAGES)
        .localisation("l_english", "zz_navy", NAMES)
        .file("common/defines/zz_navy.lua", defines())
        .file("interface/zz_navy.gfx", pictures())
        .file("interface/zz_navy.gui", window())
        .file("common/country_tags/zz_tags.txt", format!("{OWN} = \"{}\"\n{RIVAL} = \"{}\"\n", tag_file(OWN_NAME), tag_file(RIVAL_NAME)))
        .file(&format!("common/{}", tag_file(OWN_NAME)), "color = { 60 120 190 }\n")
        .file(&format!("common/{}", tag_file(RIVAL_NAME)), "color = { 190 90 60 }\n")
        .file("common/bookmarks/zz_start.txt", "bookmarks = { bookmark = { name = \"ZZ_START\" date = 1936.1.1.12 } }\n")
        .file("common/units/zz_navy.txt", UNITS)
        .file("common/units/critical_parts/zz_parts.txt", PARTS)
        .file("common/units/equipment/zz_hulls.txt", HULLS)
        .file("common/units/equipment/modules/zz_modules.txt", MODULES)
        .file("common/technologies/zz_naval.txt", TECHNOLOGIES)
        .file("common/equipment_groups/zz_groups.txt", SHIP_GROUPS)
        .file("common/special_projects/projects/zz_projects.txt", PROJECT)
        .file("common/idea_tags/zz_tags.txt", IDEA_TAGS)
        .file("common/ideas/zz_ideas.txt", IDEAS)
        .file("common/country_leader/zz_officials.txt", OFFICIAL_TRAITS)
        .file("common/dynamic_modifiers/zz_spirits.txt", COUNTRY_SPIRITS)
        .file("common/doctrines/folders/zz_folders.txt", DOCTRINE_FOLDER)
        .file("common/doctrines/tracks/zz_tracks.txt", TRACKS)
        .file("common/doctrines/grand_doctrines/zz_grand.txt", GRAND_DOCTRINE)
        .file("common/doctrines/subdoctrines/zz_naval/zz_schools.txt", SUBDOCTRINE)
        .file("common/unit_leader/zz_traits.txt", TRAITS)
        .file("common/characters/zz_admirals.txt", format!("characters = {{\n{ADVISOR}{}{}}}\n", admiral("ZZA_marsk", "Aldo Marsk"), admiral("ZZB_teel", "Bryn Teel")))
        .file("common/terrain/zz_navy_terrain.txt", TERRAIN)
        .file("common/modifiers/zz_statics.txt", STATICS)
        .file("common/unit_medals/zz_medals.txt", MEDALS)
        .file("common/aces/zz_aces.txt", ACES)
        .file(&format!("history/countries/{OWN} - {OWN_NAME}.txt"), history("ZZA_marsk", "ZZA_fleet"))
        .file(&format!("history/countries/{RIVAL} - {RIVAL_NAME}.txt"), history("ZZB_teel", "ZZB_fleet"))
        .file("history/units/ZZA_fleet.txt", order_of_battle(OWN, 3, 8, 0))
        .file("history/units/ZZB_fleet.txt", order_of_battle(RIVAL, 2, 5, 1));
    let game = layers.into_iter().fold(installation, synthetic_game::Installation::with_mod).build();
    let recording = folder.join(format!("{name}.battleplan"));
    record(&game, &recording);
    World { game, recording }
}

fn record(game: &synthetic_game::Built, recording: &Path) {
    let tables = tables();
    engine_executable::executable_tables::enter(Some(tables));
    let gathered = content_reader_layers::gather(&content_reader_layers::GatherOptions {
        game_dir: game.game_dir.clone(),
        user_dir: game.user_dir.clone(),
        cache_dir: game.cache_dir.clone(),
        dlc_order: Some(Vec::new()),
    })
    .expect("the synthetic navy installation's content is gathered");
    let executable = tables.identity();
    let mut identity = gathered.identity("synthetic".into(), executable.sha256, executable.size, "test".into(), [1; 32]).expect("the synthetic navy installation has an identity");
    identity.verification = Verification::Verified { launcher: identity.roster(), memory: identity.roster() };
    let source = content_reader_layers::content::facts::Source { layers: &gathered.layers, withheld: Default::default(), loaded: Default::default() };
    let (pack, _) = content_reader_layers::content::facts::write(
        &source,
        &identity,
        Ok(engine_executable::executable_tables::recorded::encode(tables)),
        &game.cache_dir,
        &|| false,
        |layers| content_reader_key_names::equipment_facts::gather(layers, content_reader_defines::defines::read),
    )
    .expect("the game facts of the synthetic navy installation are packed");
    let mut records = dashboard_base::test_fixtures::records(1, (0..HOURS).map(frame).collect());
    let Record::SessionStart(session) = &mut records[0] else {
        unreachable!("a capture's records start with its session")
    };
    session.identity = identity;
    replay_live::fixtures::record_with_facts(recording, recorder_derive::writers(), CAMPAIGN.as_bytes(), &[records], pack).expect("the synthetic navy recording is written with its game facts");
}

const STRIKE_ATTACK: &str = "naval_strike_attack";
const TRAINED: &str = "naval_damage_factor";
const SLOWED: &str = "naval_speed_factor";
const TOKENS: [&str; 19] = [
    "zz_battle_hull_1", "zz_picket_hull_1", "zz_main_slot", "zz_side_slot", "zz_stern_slot", "zz_engine_slot", LONG_GUN, "zz_quick_gun", "zz_tube", "zz_boilers", TRAINED, SLOWED,
    "zz_deck_hull_1", "zz_kite_1", "zz_battleship", "zz_destroyer", "zz_carrier", "zz_leader", STRIKE_ATTACK,
];
const FIRST_TOKEN: u32 = 10;

fn token(name: &str) -> u32 {
    let at = TOKENS.iter().position(|held| *held == name).unwrap_or_else(|| panic!("{name} has a recorded token"));
    FIRST_TOKEN + u32::try_from(at).expect("a few tokens")
}

const ANVIL: u64 = 41;
const ANVIL_COST: i64 = 4_560 * SCALE;
const PICKET: u64 = 42;
const BARE_PICKET: u64 = 43;
const PERCH: u64 = 44;
const KITE: u64 = 45;
const KITE_BONUS: u64 = 46;
pub const KITE_IMPROVED: i64 = SCALE / 10 + SCALE / 4;
const OFFICIAL: u32 = 61;
const CLERK: u32 = 62;
const ADMIRAL: u32 = 63;
const ADMIRALS: u32 = 4;
const NAVAL_LEADER: u8 = 2;
const NAVAL_PORTRAIT: u32 = 2;
const MADE_UP: &str = "generic_zz_clerk_army_chief";
const TRAINED_AT: u32 = 3;
const SLOWED_AT: u32 = 4;
const SHIP_DAMAGE: u8 = 11;
const SHIP_MEDALS: u8 = 3;

struct Afloat {
    ship: u64,
    side: u8,
    variant: u64,
    name: &'static str,
}

const FLEET: [Afloat; 5] = [
    Afloat { ship: 21, side: 0, variant: ANVIL, name: "Zed Hammer" },
    Afloat { ship: 22, side: 0, variant: PICKET, name: "Zed Wren" },
    Afloat { ship: 23, side: 0, variant: BARE_PICKET, name: "Zed Finch" },
    Afloat { ship: 24, side: 1, variant: ANVIL, name: "Bex Wedge" },
    Afloat { ship: 25, side: 1, variant: PICKET, name: "Bex Heron" },
];
const LATE: u64 = 23;
const DAMAGED: [(u64, i32); 2] = [(21, 0), (22, SEEN_AFTER)];
const DECORATED: [u64; 2] = [22, LATE];
pub const RECORDED_MEDAL: i64 = 5_625;
pub const PART_HITS: u32 = 1;
pub const RECORDED_FUEL: i64 = SCALE / 4;
pub const PART: &str = "zz_magazine";

fn built_as(held: &Afloat) -> &'static str {
    match held.variant {
        ANVIL => "zz_battleship",
        PERCH => "zz_carrier",
        _ if held.ship == LATE => "zz_leader",
        _ => "zz_destroyer",
    }
}

const LAST_SUNK: u64 = 25;
const RAIDER: Afloat = Afloat { ship: 26, side: 1, variant: PERCH, name: RAIDER_NAME };
const RAIDERS: u64 = 13;
const DECK: u64 = 51;
pub const WINGS_IN_ORDER: [u64; 3] = [73, 71, 72];
pub const ASHORE: u64 = 75;
const SPARE: u64 = 74;
const WINGS: [u64; 5] = [71, 72, 73, SPARE, ASHORE];
const AIRFIELD: u64 = 52;
const NAVAL_STRIKE: u32 = 1 << 4;
pub const WING_PLANES: i32 = 10;
const SENT_BEFORE: i32 = 4;
const SENT_AFTER: i32 = 8;
pub const LEFT_TO_SEND: i32 = 19;
const TARGETS: [u32; 3] = [2, SEA, 3];

fn strike_attack() -> u32 {
    let (at, _) = STATS.iter().find(|(_, name)| *name == STRIKE_ATTACK).expect("planes have a naval attack");
    u32::try_from(*at).expect("a few stats")
}

fn improved(variant: u64) -> VariantDesignState {
    if variant != KITE {
        return VariantDesignState::default();
    }
    VariantDesignState { design_team_bonus: vec![VariantStatEntry { index: token(STRIKE_ATTACK), value: SCALE / 10 }], bonus_sources: vec![KITE_BONUS], ..Default::default() }
}

fn frame(hour: i32) -> DecodedFrame {
    let mut frame = named_frame(hour, &COUNTRIES);
    for table in TableId::ALL {
        if table.key_bits() != 0 && !table.retired() && !table.is_derived() && matches!(&*frame.tables[table.index()], TableView::Unavailable { .. }) {
            frame.tables[table.index()] = TableView::Complete(TableRows::empty(table)).into();
        }
    }
    for rows in campaign(hour) {
        let at = rows.table().index();
        frame.tables[at] = TableView::Complete(rows).into();
    }
    for table in TableId::ALL {
        if (hour == 0 || is_refresh(table, hour)) && matches!(&*frame.tables[table.index()], TableView::Complete(_)) {
            frame.metrics.table_ns[table.index()] = 1;
        }
    }
    frame
}

fn campaign(hour: i32) -> Vec<TableRows> {
    let [own, rival] = COUNTRIES.map(|country| country.id);
    let owner = |side: u8| if side == 0 { own } else { rival };
    let force = |side: u8| 11 + u64::from(side);
    let province = |id: u32, state: u32, owner: u32| ProvinceRow { id, state, owner, controller: owner, ..Default::default() };
    let state = |id: u32, owner: u32| StateRow { id, owner, controller: owner, ..Default::default() };
    let mut rows = vec![
        TableRows::Campaign(vec![CampaignRow { id: CAMPAIGN.as_bytes().to_vec(), start: Default::default() }]),
        TableRows::Clock(vec![ClockRow { hour, unit: Some(hour), ..Default::default() }]),
        TableRows::LocalPlayer(vec![LocalPlayerRow { country: own, observer_country: 0 }]),
        TableRows::WeatherRegions([1, 2].map(|id| WeatherRegionRow { id, heavy_rain: u8::from((RAIN_AFTER[0]..RAIN_AFTER[1]).contains(&(hour - BATTLE_FROM))), ..Default::default() }).to_vec()),
        TableRows::Provinces(vec![province(1, 1, own), province(2, 1, own), province(3, 2, rival), province(SEA, 0, 0)]),
        TableRows::States(vec![state(1, own), state(2, rival)]),
        TableRows::LexicalTokens(TOKENS.iter().map(|name| LexicalTokenRow { token: token(name), literal: name.as_bytes().to_vec() }).collect()),
        TableRows::TechnologyDefinitions(vec![TechnologyDefinitionRow { technology_handle: 5, database_index: 1, year: 1934, max_level: 1, id: b"zz_shipwrights".to_vec(), ..Default::default() }]),
        TableRows::ResearchTechnologies(
            [own, rival]
                .map(|country| {
                    let done = country == rival || hour < BATTLE_FROM;
                    ResearchTechnologyRow { country, technology_handle: 5, database_index: 1, classifier: if done { 4 } else { 5 }, level: done.into(), researched: done.into(), ..Default::default() }
                })
                .to_vec(),
        ),
        TableRows::HiredAdvisors(
            [(0, OFFICIAL, HARBOUR_MASTER, "navy_chief"), (1, CLERK, MADE_UP, "army_chief")]
                .map(|(ordinal, character, idea, slot)| HiredAdvisorRow { country: own, ordinal, character, idea: idea.as_bytes().to_vec(), slot: slot.as_bytes().to_vec(), ..Default::default() })
                .to_vec(),
        ),
        TableRows::AdvisorRoles(
            [(OFFICIAL, HARBOUR_MASTER, "navy_chief", vec![CachedModifier { definition: TRAINED_AT, value: SCALE / 4 }]), (CLERK, MADE_UP, "army_chief", Vec::new())]
                .map(|(character, idea, slot, entries)| AdvisorRoleRow {
                    character,
                    country: own,
                    idea: idea.as_bytes().to_vec(),
                    slot: slot.as_bytes().to_vec(),
                    modifier_cache: Recorded::Value(Some(AdvisorModifierCache { entries })),
                    ..Default::default()
                })
                .to_vec(),
        ),
        TableRows::ModifierDefinitions([(TRAINED_AT, TRAINED), (SLOWED_AT, SLOWED)].map(|(index, name)| ModifierDefinitionRow { index, token: token(name), ..Default::default() }).to_vec()),
        TableRows::DynamicModifiers(vec![DynamicModifierRow { country: own, enabled: 1, token: SEA_SPIRIT.as_bytes().to_vec(), values: vec![SCALE / 5], ..Default::default() }]),
        TableRows::Characters(vec![
            CharacterRow { id: CLERK, country: own, token: b"generic_zz_clerk".to_vec(), template_present: 1, template_generated: 1, ..Default::default() },
            CharacterRow { id: ADMIRAL, country: own, name: ADMIRAL_NAME.as_bytes().to_vec(), token: b"ZZA_marsk".to_vec(), ..Default::default() },
        ]),
        TableRows::CharacterPortraits(vec![CharacterPortraitRow {
            character: ADMIRAL,
            portraits: vec![CharacterPortrait { category: NAVAL_PORTRAIT, size: PORTRAIT_LARGE, is_set: 1, kind: 0, identity: ADMIRAL_PORTRAIT.as_bytes().to_vec() }],
        }]),
        TableRows::UnitLeaders(vec![UnitLeaderRow { reference_type: ADMIRALS, id: ADMIRAL, character_id: ADMIRAL, kind: NAVAL_LEADER, skill_valid: 1, skill_level: 2, components: [2, 2, 1, 1], owner: own, ..Default::default() }]),
        TableRows::Fleets([0, 1].map(|side: u8| FleetRow { id: 7 + u64::from(side), owner: owner(side), name: Recorded::Value(Some(b"Zed Line".to_vec())), ..Default::default() }).to_vec()),
        TableRows::NavalMissionCommanders(vec![NavalMissionCommanderRow {
            country: own,
            reference: u64::from(ADMIRAL) << 32 | u64::from(ADMIRALS),
            coordination: Some(if hour < BATTLE_FROM + ADMIRAL_RESTS { 0 } else { SCALE / 100 }),
            ..Default::default()
        }]),
        TableRows::TaskForces(
            [(force(0), 0), (force(1), 1), (RAIDERS, 1)]
                .map(|(id, side): (u64, u8)| TaskForceRow { id, fleet: 7 + u64::from(side), roster_owner: owner(side), logical_owner: owner(side), province: SEA, ..Default::default() })
                .to_vec(),
        ),
        TableRows::TaskForceCounterInputs(
            [(force(0), "Zed Van"), (force(1), "Bex Van"), (RAIDERS, "Bex Rovers")]
                .map(|(task_force, name)| TaskForceCounterInputRow { task_force, engagement_rule: HIGH_RISK, received_supply_ratio: FULL, name: Recorded::Value(Some(name.as_bytes().to_vec())), ..Default::default() })
                .to_vec(),
        ),
        TableRows::Ships(
            FLEET
                .iter()
                .map(|held| (held, force(held.side)))
                .chain([(&RAIDER, RAIDERS)])
                .map(|(held, task_force)| ShipRow { id: held.ship, task_force, class_id: token(built_as(held)).cast_signed(), strength: FULL, organisation: FULL, experience: 20 * SCALE, acquired_manpower: Recorded::Value(Some(ABOARD)), required_manpower: Recorded::Value(Some(NEEDED)), name: Recorded::Value(Some(held.name.as_bytes().to_vec())), ..Default::default() })
                .collect(),
        ),
        TableRows::ShipModels(
            FLEET
                .iter()
                .map(|held| (held, 0))
                .chain([(&RAIDER, DECK)])
                .map(|(held, carrier_air_base)| ShipModelRow {
                    ship: held.ship,
                    variant: held.variant,
                    counter: Some(ShipCounterInputs { definition_valid: 1, maximum_strength: FULL, maximum_organisation: FULL, carrier_air_base, ..Default::default() }),
                    ..Default::default()
                })
                .collect(),
        ),
        TableRows::AirBases(vec![AirBaseRow { id: DECK, host: RAIDER.ship, capacity: 36, ..Default::default() }]),
        TableRows::AirWings(WINGS.map(|id| AirWingRow { id, owner: rival, air_base: if id == ASHORE { AIRFIELD } else { DECK }, planes: WING_PLANES, ..Default::default() }).to_vec()),
        TableRows::AirMissionInputs(vec![AirMissionInputRow {
            wing: ASHORE,
            current_type: Recorded::Value(Some(NAVAL_STRIKE)),
            effective_aircraft: Recorded::Value(Some(SENT_BEFORE + LEFT_TO_SEND)),
            reached_count: 3,
            reached_provinces: TARGETS.to_vec(),
            patrol_disruption_raw: Recorded::Value(Some(if hour >= RAID_FROM + RAID_STRIKE { STOPS_HALF } else { 0 })),
            patrol_attack_raw: Recorded::Value(Some(20 * SCALE)),
            patrol_defence_raw: Recorded::Value(Some(10 * SCALE)),
            patrol_speed_raw: Recorded::Value(Some(565 * SCALE)),
            ..Default::default()
        }]),
        TableRows::WingEquipment(WINGS.map(|wing| WingEquipmentRow { wing, ordinal: 0, variant: KITE, amount_raw: i64::from(WING_PLANES) * SCALE }).to_vec()),
        TableRows::VariantDefinitions(
            [
                (ANVIL, "zz_battle_hull_1", "Anvil"),
                (PICKET, "zz_picket_hull_1", "Picket"),
                (BARE_PICKET, "zz_picket_hull_1", "Picket"),
                (PERCH, "zz_deck_hull_1", "Perch"),
                (KITE, "zz_kite_1", "Kite"),
            ]
                .map(|(id, hull, name)| VariantDefinitionRow { id, equipment_token: token(hull), creator_link: own, origin_link: own, display_name: name.as_bytes().to_vec(), design: Recorded::Value(Arc::new(improved(id))), ..Default::default() })
                .to_vec(),
        ),
        TableRows::VariantBonusSnapshots(vec![VariantBonusSnapshotRow::new(KITE_BONUS, VariantBonusSource { stats: vec![VariantStatEntry { index: strike_attack(), value: SCALE / 4 }], ..Default::default() })]),
        TableRows::VariantModules(
            [
                (ANVIL, 0, "zz_main_slot", LONG_GUN),
                (ANVIL, 1, "zz_side_slot", "zz_quick_gun"),
                (ANVIL, 2, "zz_engine_slot", "zz_boilers"),
                (PICKET, 0, "zz_main_slot", "zz_quick_gun"),
                (PICKET, 1, "zz_side_slot", "zz_tube"),
                (PICKET, 2, "zz_engine_slot", "zz_boilers"),
                (BARE_PICKET, 0, "zz_main_slot", "zz_quick_gun"),
                (BARE_PICKET, 1, "zz_engine_slot", "zz_boilers"),
                (PERCH, 0, "zz_engine_slot", "zz_boilers"),
            ]
            .map(|(variant, source_ordinal, slot, module)| VariantModuleRow { variant, source_ordinal, slot: token(slot), definition_token: token(module), definition_active: 1 })
            .to_vec(),
        ),
        TableRows::VariantStats(vec![VariantStatsRow { variant: ANVIL, values: std::array::from_fn(|lane| (lane == VariantStatsRow::BUILD_COST_IC).then_some(ANVIL_COST)), ..Default::default() }]),
    ];
    if hour > BATTLE_TO {
        let fate = |held: &Afloat| if held.ship == LAST_SUNK { b"Zed Hammer".to_vec() } else { Vec::new() };
        let side = |side: u8| NavalResultSideDetails {
            ships: FLEET.iter().filter(|held| held.side == side).map(|held| NavalResultShip { member: held.ship, owner: owner(side), name: held.name.as_bytes().to_vec(), sunk_by: fate(held), variant: held.variant, ..Default::default() }).collect(),
            ..Default::default()
        };
        rows.extend([
            TableRows::NavalResultSources(vec![NavalResultSourceRow { id: 1, game_hour: BATTLE_TO, result: OUTCOME, combat: COMBAT, merged: false, transient: false, combat_created_hour: Some(BATTLE_FROM) }]),
            TableRows::NavalCombatResultDetails(vec![NavalCombatResultDetailsRow { result: OUTCOME, sides: [side(0), side(1)] }]),
        ]);
    }
    if (RAID_FROM..=RAID_TO).contains(&hour) {
        let flown = WINGS_IN_ORDER.into_iter().chain([ASHORE]).zip(0..);
        let flights = flown.map(|(wing, index)| NavalCombatPlane { index, carrier_member_present: u8::from(wing != ASHORE), wings: [vec![wing], vec![wing]], date: RAID_FROM, initial_planes: WING_PLANES, casualties: if wing == ASHORE { SHOT_DOWN } else { 0 }, ..Default::default() }).collect();
        let sent = |initial_planes: i32| vec![NavalCombatPlane { wings: [vec![ASHORE], vec![ASHORE]], date: RAID_FROM, initial_planes, ..Default::default() }];
        let raider = NavalCombatParticipantRow { combat: RAID, side: 0, battle_slot: 0, ship: RAIDER.ship, owner: rival, state: ENGAGED };
        let convoys = (0..RAID_CONVOYS - u32::from(hour == RAID_FROM)).map(|battle_slot| NavalCombatParticipantRow { combat: RAID, side: 1, battle_slot, ship: 0, owner: own, state: ENGAGED });
        rows.extend([
            TableRows::NavalCombats(vec![NavalCombatRow { id: RAID, province: SEA, ..Default::default() }]),
            TableRows::NavalCombatDetails(
                [(RAID, SEA, flights), (RAID + 1, TARGETS[0], sent(SENT_BEFORE)), (RAID + 2, TARGETS[2], sent(SENT_AFTER))]
                    .map(|(combat, province, planes)| NavalCombatDetailsRow {
                        combat,
                        province,
                        duration: hour - RAID_FROM,
                        custom_sea_error: 1,
                        sides: [NavalCombatSideDetails { planes, ..Default::default() }, Default::default()],
                        ..Default::default()
                    })
                    .to_vec(),
            ),
            TableRows::NavalCombatParticipants(std::iter::once(raider).chain(convoys).collect()),
            TableRows::NavalCombatShips(vec![NavalCombatShipRow { combat: RAID, side: 0, battle_slot: 0, ship: RAIDER.ship, owner: rival, state: ENGAGED, variant: PERCH, ..Default::default() }]),
        ]);
    }
    if (BATTLE_FROM..=BATTLE_TO).contains(&hour) {
        let slot = |held: &Afloat| u32::try_from(FLEET.iter().filter(|other| other.side == held.side && other.ship < held.ship).count()).expect("a few ships");
        let since = hour - BATTLE_FROM;
        let fighting: Vec<&Afloat> = FLEET.iter().filter(|held| held.ship != LATE || since >= SEEN_AFTER).collect();
        let waits = |held: &Afloat| if held.ship == LATE { (JOINS_AFTER - since).max(0) } else { 0 };
        let damaged = |held: &Afloat| DAMAGED.iter().any(|&(ship, from)| ship == held.ship && from <= since);
        let state = |held: &Afloat| match held.side {
            _ if waits(held) > 0 => ON_THE_WAY,
            1 if since >= RIVAL_DISENGAGES => FLEEING,
            _ => ENGAGED,
        };
        rows.extend([
            TableRows::NavalCombats(vec![NavalCombatRow { id: COMBAT, province: SEA, ..Default::default() }]),
            TableRows::NavalCombatDetails(vec![NavalCombatDetailsRow {
                combat: COMBAT,
                province: SEA,
                duration: hour - BATTLE_FROM,
                custom_sea_error: 1,
                sides: [NavalCombatSideDetails { commander: u64::from(ADMIRAL) << 32 | u64::from(ADMIRALS), ..Default::default() }, Default::default()],
                ..Default::default()
            }]),
            TableRows::NavalCombatParticipants(
                fighting.iter().map(|held| NavalCombatParticipantRow { combat: COMBAT, side: held.side, battle_slot: slot(held), ship: held.ship, owner: owner(held.side), state: state(held) }).collect(),
            ),
            TableRows::NavalCombatShips(
                fighting
                    .iter()
                    .map(|held| NavalCombatShipRow {
                        combat: COMBAT,
                        side: held.side,
                        battle_slot: slot(held),
                        ship: held.ship,
                        owner: owner(held.side),
                        state: state(held),
                        arrival_hours: waits(held),
                        variant: held.variant,
                        live_ship: 1,
                        weapon_context: NavalShipWeaponContext {
                            fuel: [RECORDED_FUEL, SCALE],
                            sources: [
                                DECORATED.contains(&held.ship).then_some((SHIP_MEDALS, 0, TRAINED_AT, RECORDED_MEDAL)),
                                damaged(held).then_some((SHIP_DAMAGE, i64::from(PART_HITS), SLOWED_AT, -13_000)),
                            ]
                            .into_iter()
                            .flatten()
                            .map(|(scope, hits, key, raw)| NavalShipModifierSource { scope, weights: [hits, 0], terms: vec![NavalShipModifierTerm { key, raw, ..Default::default() }], ..Default::default() })
                            .collect(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .collect(),
            ),
        ]);
    }
    rows
}

fn design(name: &str, hull: &str, modules: &[(&str, &str)]) -> Value {
    let modules: serde_json::Map<String, Value> = modules.iter().chain(&[("zz_engine_slot", "zz_boilers")]).map(|(slot, module)| ((*slot).to_owned(), json!(module))).collect();
    json!({ "name": name, "hull": hull, "modules": modules, "upgrades": {}, "maker": null })
}

pub fn tender() -> Value {
    design("Tender", "zz_tender_hull_1", &[])
}

pub fn designs() -> Vec<Value> {
    vec![
        design("Anvil", "zz_battle_hull_1", &[("zz_main_slot", LONG_GUN), ("zz_side_slot", "zz_quick_gun")]),
        design("Rover", "zz_cruise_hull_1", &[("zz_main_slot", "zz_quick_gun")]),
        design("Picket", "zz_picket_hull_1", &[("zz_main_slot", "zz_quick_gun"), ("zz_side_slot", "zz_tube"), ("zz_stern_slot", "zz_charge")]),
        design("Eel", "zz_diving_hull_1", &[("zz_side_slot", "zz_tube")]),
        design("Perch", "zz_deck_hull_1", &[]),
    ]
}

pub fn fleet(tag: &str, mission: &str, risk: &str, ships: &[(usize, u32)]) -> Value {
    let ships: Vec<Value> = ships.iter().map(|(design, count)| json!({ "design": design, "count": count })).collect();
    json!({
        "nations": [{
            "tag": tag,
            "technologies": ["zz_shipwrights"],
            "designs": designs(),
            "forces": [{ "name": format!("{tag} Line"), "mission": mission, "risk": risk, "ships": ships }],
        }],
    })
}

pub fn battle(sides: [Value; 2], opening: &str) -> Value {
    json!({
        "name": "",
        "sides": sides,
        "conditions": { "terrain": "zz_deeps", "month": 6, "day": 12, "start_hour": 7, "sunrise": 5, "sunset": 20, "opening": opening },
    })
}

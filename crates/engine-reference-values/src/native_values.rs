
pub mod equipment_variant {
    pub const REFERENCE_TYPE: u32 = 70;
    pub const STAT_COUNT: usize = 78;
    pub const MAX_STAT_COUNT: usize = 79;
    pub const MAX_STRENGTH_FACTOR_NATIVE: usize = 62;
}

pub mod orders_group {
    pub const REFERENCE_TYPE: u32 = 53;
}

pub mod equipment_type {
    pub const PLANE_MASK: u64 = 0x0000_001f_0037_fc00;
    pub const TANK_MASK: u64 = 0x0000_0040_8000_003c;
    pub const SHIP_MASK: u64 = 0x0000_0080_0040_03c1;
    pub const TRAIN_MASK: u64 = 0x0000_0000_8000_0000;
}

pub mod character {
    pub const REFERENCE_TYPE: u32 = 73;
}

pub mod project {
    pub const REFERENCE_TYPE: u32 = 86;
}

pub mod raid {
    pub const REFERENCE_TYPE: u32 = 84;
}

pub mod reference_registry {
    pub const HASH_MULTIPLIER: u64 = 0x4963_1a45;
}

pub mod dlc_feature {
    pub const EQUIPMENT_LOSSES_MASK: u32 = 0x0000_0002;
    pub const MAN_THE_GUNS: u32 = 0x0000_0010;
    pub const NO_STEP_BACK: u32 = 0x0000_0080;
    pub const BY_BLOOD_ALONE: u32 = 0x0000_0100;
    pub const ARMS_AGAINST_TYRANNY: u32 = 1 << 10;
    pub const THUNDER_AT_OUR_GATES: u32 = 0x0002_0000;
}

pub mod fuel_status {
    pub const QUANTITY_SCALE: i64 = 32_768;
    pub const MODIFIER_SCALE: i64 = 100_000;
    pub const HISTORY_RING_ENTRIES: u32 = 24;
}

pub mod province {
    pub const LAND_FLAG: u8 = 1;
    pub const LAKE_FLAG: u8 = 2;
}

pub mod province_buildings {
    pub const PROVINCE_FLAG: u32 = 1;
    pub const STATE_FLAG: u32 = 2;
}

pub mod land_combat {
    pub const DIVISION_CLASS: u32 = 0;
    pub const TASK_FORCE_CLASS: u32 = 1;
    pub const RAILWAY_GUN_CLASS: u32 = 13;
    pub const SKILL_HOVER_KEYS: [u32; 2] = [0x5f, 0x60];
}

pub mod technology {
    pub const CLASSIFIER_COMPLETED: u32 = 4;
}

pub mod resistance {
    pub const MAX_LEVEL: i64 = 10_000_000;
    pub const TARGET: u32 = 478;
    pub const OCCUPIED_TARGET: u32 = 479;
    pub const DECAY: u32 = 480;
    pub const GROWTH: u32 = 481;
    pub const OCCUPIED_DECAY: u32 = 482;
    pub const OCCUPIED_GROWTH: u32 = 483;
    pub const COMPLIANCE_GROWTH: u32 = 485;
    pub const OCCUPIED_COMPLIANCE_GROWTH: u32 = 486;
    pub const COMPLIANCE_GAIN: u32 = 500;
    pub const NO_COMPLIANCE_GAIN: u32 = 501;
    pub const HOVER_KEYS: [(u32, u32); 6] = [
        (TARGET, OCCUPIED_TARGET),
        (GROWTH, OCCUPIED_GROWTH),
        (DECAY, OCCUPIED_DECAY),
        (COMPLIANCE_GROWTH, OCCUPIED_COMPLIANCE_GROWTH),
        (COMPLIANCE_GAIN, 0),
        (NO_COMPLIANCE_GAIN, 0),
    ];
}

pub mod country {
    use crate::modifier_keys as keys;
    pub const AIR_MODIFIER_KEYS: [u32; 10] = [
        keys::AIR_INTERCEPT_DETECTION,
        keys::AIR_SUPERIORITY_DETECTION,
        keys::AIR_HOME_DEFENCE_FACTOR,
        keys::AIR_POWER_PROJECTION_FACTOR,
        keys::AIR_VOLUNTEER_CAPACITY,
        keys::AIR_STRATEGIC_BOMBER_NIGHT_PENALTY,
        keys::AIR_NIGHT_PENALTY,
        keys::AIR_WEATHER_PENALTY,
        keys::AIR_CARRIER_NIGHT_PENALTY_REDUCTION_FACTOR,
        keys::AIR_FUEL_CONSUMPTION_FACTOR,
    ];
    pub const AIR_COMBAT_MODIFIER_KEYS: [u32; 7] = [
        keys::AIR_SUPERIORITY_EFFICIENCY,
        keys::AIR_INTERCEPT_EFFICIENCY,
        keys::AIR_CAS_EFFICIENCY,
        keys::AIR_NAV_EFFICIENCY,
        keys::AIR_ATTACK_FACTOR,
        keys::AIR_DEFENCE_FACTOR,
        keys::AIR_STRATEGIC_BOMBER_DEFENCE_FACTOR,
    ];
    pub const RECRUITMENT_MODIFIER_KEYS: [u32; 4] = [
        keys::MOBILIZATION_SPEED,
        keys::CONSCRIPTION,
        keys::CONSCRIPTION_FACTOR,
        keys::NON_CORE_MANPOWER,
    ];
}

pub mod naval_missions {
    use crate::modifier_keys as keys;
    pub const RAIDING: u32 = 3;
    pub const ESCORT: u32 = 4;
    pub const COUNTRY_KEYS: [u32; 12] = [
        keys::NAVAL_COORDINATION,
        keys::NAVAL_SPEED_FACTOR,
        keys::NAVAL_DETECTION,
        keys::SPOTTING_CHANCE,
        keys::NAVAL_RANGE,
        keys::NAVAL_RANGE_FACTOR,
        keys::CONVOY_RAIDING_EFFICIENCY_FACTOR,
        keys::NIGHT_SPOTTING_CHANCE,
        keys::CONVOY_ESCORT_EFFICIENCY,
        keys::NAVY_VISIBILITY,
        keys::NAVY_WEATHER_PENALTY,
        keys::UNDERWAY_REPLENISHMENT_RANGE_FACTOR,
    ];
}

pub mod army_attrition {
    use crate::modifier_keys as keys;
    pub const KEYS: [u32; 10] = [
        keys::ATTRITION,
        keys::WINTER_ATTRITION_FACTOR,
        keys::WINTER_ATTRITION,
        keys::HEAT_ATTRITION,
        keys::HEAT_ATTRITION_FACTOR,
        keys::UNIT_UPKEEP_ATTRITION_FACTOR,
        keys::OUT_OF_SUPPLY_FACTOR,
        keys::SPECIAL_FORCES_OUT_OF_SUPPLY_FACTOR,
        keys::ATTRITION_FOR_CONTROLLER,
        keys::ENEMY_ATTRITION,
    ];
}

pub mod production_line {
    pub const KIND_MILITARY: u8 = 0;
    pub const KIND_NAVAL: u8 = 1;
    pub const KIND_SHIP_REFIT: u8 = 2;
    pub const KIND_RAILWAY_GUN: u8 = 3;
}

pub mod air_loss {
    pub const FAMILY_BASES: [u32; 13] = [0, 3, 10, 17, 24, 30, 40, 44, 51, 58, 65, 71, 81];
}

pub mod air_history {
    pub const DISPLAY_DIVISOR: i64 = 100_000;
    pub const BUILDINGS_BOMBED_DISPLAY_DIVISOR: i64 = 1_000;
    pub const WINDOW_SUM_LIMIT: i64 = 0x53e2_d620_fb40;
    pub const DAILY_WINDOW_CAPACITY: u32 = 30;
    pub const FIELD_COUNT: u32 = 89;
}

pub mod production_modifiers {
    use crate::modifier_keys as keys;
    pub const KEYS: [u32; 11] = [
        keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR,
        keys::OUT_OF_POWER_IMPACT_FACTOR,
        keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR,
        keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR,
        keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR,
        keys::INDUSTRIAL_CAPACITY_FACTORY,
        keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED,
        keys::INDUSTRIAL_CAPACITY_DOCKYARD,
        keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED,
        keys::EQUIPMENT_CONVERSION_SPEED,
        keys::REFIT_SPEED,
    ];
}

pub mod naval_modifiers {
    use crate::modifier_keys;
    pub const KEYS: [u32; 10] = [
        modifier_keys::SORTIE_EFFICIENCY,
        modifier_keys::NAVAL_RETREAT_SPEED_AFTER_INITIAL_COMBAT,
        modifier_keys::NAVAL_ENEMY_POSITIONING_IN_INITIAL_ATTACK,
        modifier_keys::NAVAL_RETREAT_SPEED,
        modifier_keys::SUB_RETREAT_SPEED,
        modifier_keys::CONVOY_RETREAT_SPEED,
        modifier_keys::POSITIONING,
        modifier_keys::SCREENING_WITHOUT_SCREENS,
        modifier_keys::FIGHTER_SORTIE_EFFICIENCY,
        modifier_keys::NAVAL_TORPEDO_COOLDOWN_FACTOR,
    ];
}

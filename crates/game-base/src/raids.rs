pub mod instance {
    pub const PHASE_ASSEMBLING: i32 = 1;
    pub const PHASE_PREPARING: i32 = 2;
    pub const PHASE_PREPARED: i32 = 3;
    pub const PHASE_IN_PROGRESS: i32 = 4;
    pub const PHASE_ENDED: i32 = 5;
    pub const OUTCOME_NONE: i32 = 0;
    pub const OUTCOME_FAILURE: i32 = 1;
    pub const OUTCOME_LIMITED_SUCCESS: i32 = 2;
    pub const OUTCOME_SUCCESS: i32 = 3;
    pub const OUTCOME_CRITICAL_SUCCESS: i32 = 4;
    pub const OUTCOME_CANCELED: i32 = 5;

    pub const PHASE_KEYS: [&str; 6] = [
        "RAID_INST_PHASE_NONE",
        "RAID_INST_PHASE_ASSEMBLING",
        "RAID_INST_PHASE_PREPARING",
        "RAID_INST_PHASE_PREPARED",
        "RAID_INST_PHASE_IN_PROGRESS",
        "RAID_INST_PHASE_ENDED",
    ];

    pub const fn known_phase_key(phase: i32) -> Option<&'static str> {
        match phase {
            0..=PHASE_ENDED => Some(PHASE_KEYS[phase as usize]),
            _ => None,
        }
    }

    pub const fn phase_key(phase: i32) -> &'static str {
        match known_phase_key(phase) {
            Some(key) => key,
            None => PHASE_KEYS[0],
        }
    }

    pub const OUTCOME_KEYS: [&str; 6] = [
        "RAID_INST_OUTCOME_NONE",
        "RAID_INST_OUTCOME_FAILURE",
        "RAID_INST_OUTCOME_LIMITED_SUCCESS",
        "RAID_INST_OUTCOME_SUCCESS",
        "RAID_INST_OUTCOME_CRITICAL_SUCCESS",
        "RAID_INST_OUTCOME_CANCELED",
    ];

    pub const fn known_outcome_key(outcome: i32) -> Option<&'static str> {
        match outcome {
            OUTCOME_NONE..=OUTCOME_CANCELED => Some(OUTCOME_KEYS[outcome as usize]),
            _ => None,
        }
    }

    pub const fn outcome_key(outcome: i32) -> &'static str {
        match known_outcome_key(outcome) {
            Some(key) => key,
            None => OUTCOME_KEYS[0],
        }
    }
}

pub mod source {
    pub const KIND_NAVAL_BASE: u32 = 2;
    pub const KIND_CARRIER: u32 = 3;
    pub const KIND_SUBMARINE: u32 = 4;
    pub const KIND_BUILDING: u32 = 5;
}

pub mod operands {
    pub const REFERENCES: u32 = 0;
    pub const ARMY: u32 = 1;
    pub const ARMY_STATS: u32 = 2;
    pub const MANPOWER: u32 = 3;
    pub const WING: u32 = 4;
    pub const WING_STATS: u32 = 5;
    pub const WING_MODIFIERS: u32 = 6;
    pub const WING_COUNTRY_MODIFIERS: u32 = 7;
    pub const ACE: u32 = 8;
    pub const ACE_MODIFIERS: u32 = 9;
    pub const ACE_TYPE_MODIFIERS: u32 = 10;
    pub const ACE_OWNER_MODIFIERS: u32 = 11;
    pub const ACE_WING: u32 = 12;
    pub const TARGET_STATE: u32 = 13;
    pub const TARGET_UNIT_OWNERS: u32 = 14;
    pub const CONTEXT: u32 = 15;
    pub const WEATHER_MODIFIERS: u32 = 16;
    pub const NIGHT_MODIFIERS: u32 = 17;
    pub const INTERCEPTION_ENABLED: u32 = 18;
    pub const INTERCEPTION_SUPPORTED: u32 = 19;
    pub const INTERCEPTION_REGION: u32 = 20;
    pub const INTERCEPTION_PLANES: u32 = 21;
    pub const ANTI_AIR_LEVELS: u32 = 22;
    pub const TARGET_CORES: u32 = 23;
    pub const NAME: u32 = 24;
    pub const NAME_GROUP: u32 = 25;
    pub const CUSTOM_NAME: u32 = 26;
    pub const ESSENTIAL_ORDER: u32 = 27;
    pub const ADDITIONAL_ORDER: u32 = 28;
    pub const SOURCE_NAME: u32 = 29;
    pub const SOURCE_NAME_GROUP: u32 = 30;
    pub const SOURCE_CUSTOM_NAME: u32 = 31;
    pub const SUBUNIT_ACTIVE: u32 = 32;
    pub const UNREADABLE: u32 = 33;
    pub const WING_NAME: u32 = 34;
    pub const SOURCE_CACHED_NAME: u32 = 35;

    pub const ARMY_RESOLVED: u32 = 4096;
    pub const WING_RESOLVED: u32 = 4097;
    pub const UNIT_RAID_REFERENCE: u32 = 4098;
    pub const UNIT_RAID_RESOLVED: u32 = 4099;
    pub const SOURCE_SHIP_RESOLVED: u32 = 4101;
    pub const SOURCE_AIR_BASE_KIND: u32 = 4102;

    pub const TARGET_PROVINCE: u32 = 0;
    pub const TARGET_REGION: u32 = 1;
    pub const WING_REGION: u32 = 2;
    pub const BASE_REGION: u32 = 3;
    pub const WING_MISSION_MASK: u32 = 4;
    pub const CARRIER_MISSION: u32 = 5;
    pub const NIGHT_FACTOR: u32 = 6;
    pub const TARGET_COUNTRY: u32 = 7;

    pub const ARMY_STRENGTH: u32 = 1056;
    pub const ARMY_ORGANISATION: u32 = 1064;
    pub const ARMY_EXPERIENCE: u32 = 1072;
    pub const ARMY_STATS_RECON: u32 = 208;
    pub const ARMY_STATS_MAX_STRENGTH: u32 = 648;
    pub const WING_EXPERIENCE: u32 = 536;
    pub const WING_ACE_REFERENCE: u32 = 744;
    pub const WING_STAT_AIR_DEFENCE: u32 = 47;
    pub const WING_STAT_AGILITY: u32 = 49;
    pub const WING_STAT_STRATEGIC_BOMBING: u32 = 50;
    pub const WING_STAT_RELIABILITY: u32 = 65;
    pub const WING_STAT_NIGHT_PENALTY: u32 = 76;
    pub const WING_STATS_RECORDED: [u32; 5] = [
        WING_STAT_AIR_DEFENCE,
        WING_STAT_AGILITY,
        WING_STAT_STRATEGIC_BOMBING,
        WING_STAT_RELIABILITY,
        WING_STAT_NIGHT_PENALTY,
    ];
    pub const ACE_ALIVE: u32 = 344;
    pub const ACE_WING_PLANES: u32 = 124;
    pub const TARGET_STATE_RESISTANCE: u32 = 632;
    pub const NAME_MEMBER_TYPE: u32 = 8;
    pub const NAME_MEMBER_TEMPLATE_REFERENCE: u32 = 88;
    pub const NAME_MEMBER_ORDER: u32 = 128;
    pub const NAME_MEMBER_OVERRIDE_NAME_LENGTH: u32 = 152;
    pub const NAME_MEMBER_ORDERED: u32 = 168;
    pub const NAME_MEMBER_PROGRAMMATIC: u32 = 169;

    pub const LOOKUP: u32 = 1 << 31;

    pub fn definition_key(token: u32) -> u64 {
        u64::from(token) << 32
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    #[repr(i64)]
    pub enum NameReadError {
        Header = -1,
        NullPointer = -2,
        Terminator = -3,
        Overflow = -4,
        Unreadable = -5,
    }

    impl NameReadError {
        pub const fn code(self) -> i64 {
            self as i64
        }
        pub fn from_code(code: i64) -> Option<Self> {
            [
                Self::Header,
                Self::NullPointer,
                Self::Terminator,
                Self::Overflow,
                Self::Unreadable,
            ]
            .into_iter()
            .find(|error| error.code() == code)
        }
        pub const fn reason(self) -> &'static str {
            match self {
                Self::Header => "native string length exceeds capacity or capacity is invalid",
                Self::NullPointer => "native string data pointer is null",
                Self::Terminator => "native string terminator is invalid",
                Self::Overflow => "native string address, length or chunk index overflows",
                Self::Unreadable => "native string header or bytes are unreadable",
            }
        }
    }

    pub fn wing_name_error(code: i64) -> &'static str {
        NameReadError::from_code(code)
            .map(NameReadError::reason)
            .unwrap_or("unsupported wing-name read failure code")
    }
}

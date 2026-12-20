use super::{
    DAILY_CP_ADD, DAILY_CP_RESULT, DAILY_PP_RESULT, FOCUS_REFUNDED, FOCUS_SPENT,
    GOVERNMENT_CHANGED, PROMOTION_SPENT, RECRUITMENT_SPENT, Rva,
};

pub const ADD_PP: Rva = Rva(0xf40b40);
pub const PP_SIGNAL: Rva = Rva(0xf40bd6);
pub const PP_NO_DEFICIT_STORE: Rva = Rva(0xf3a680);
pub const SET_PP: Rva = Rva(0xb81c0b);
pub const SET_PP_SIGNAL: Rva = Rva(0xb81c19);
pub const CLEAR_POLITICS: Rva = Rva(0xf36210);
pub const LOAD_PARTY: Rva = Rva(0xf37608);
pub const FALLBACK_PARTY: Rva = Rva(0xf37b0b);
pub const SETUP_PARTY: Rva = Rva(0xf37e5a);
pub const ADD_CP: Rva = Rva(0xd618f0);
pub const CP_ADDED: Rva = Rva(0xd6197d);
pub const SPEND_CP: Rva = Rva(0xd58f26);
pub const RESET_CP: Rva = Rva(0xd4fb89);
pub const ALLOCATE_CP: Rva = Rva(0xd4c78e);
pub const ALLOCATION_CLAMP: Rva = Rva(0xd4c98e);
pub const ALLOCATION_COMPLETE: Rva = Rva(0xd4c995);
pub const REFUND_CP: Rva = Rva(0xd58e19);
pub const REFUND_COMPLETE: Rva = Rva(0xd58d88);
pub const RELEASE_CLAMP: Rva = Rva(0xd58e8d);
pub const ACTIVATE_ABILITY: Rva = Rva(0xd5ba7b);
pub const ABILITY_UPKEEP: Rva = Rva(0xd5df4f);
pub const GROUND_CREW_BEGIN: Rva = Rva(0xd4c9b0);
pub const GROUND_CREW: Rva = Rva(0xd4cf8d);
pub const GROUND_CREW_END: Rva = Rva(0xd4cf94);
pub const FOCUS_TO_REFUND: Rva = Rva(0xf20a53);
pub const BLOCKADE_TAIL: Rva = Rva(0xa357b5);

pub const SITES: &[Rva] = &[
    ADD_PP,
    PP_SIGNAL,
    PP_NO_DEFICIT_STORE,
    SET_PP,
    SET_PP_SIGNAL,
    CLEAR_POLITICS,
    GOVERNMENT_CHANGED,
    LOAD_PARTY,
    FALLBACK_PARTY,
    SETUP_PARTY,
    ADD_CP,
    CP_ADDED,
    SPEND_CP,
    RESET_CP,
    DAILY_CP_ADD,
    DAILY_CP_RESULT,
    ALLOCATE_CP,
    ALLOCATION_CLAMP,
    ALLOCATION_COMPLETE,
    REFUND_CP,
    REFUND_COMPLETE,
    RELEASE_CLAMP,
    ACTIVATE_ABILITY,
    ABILITY_UPKEEP,
    GROUND_CREW_BEGIN,
    GROUND_CREW,
    GROUND_CREW_END,
    FOCUS_TO_REFUND,
    BLOCKADE_TAIL,
];

pub const ADVISOR_REMOVED: Rva = Rva(0x8cc811);
pub const ADVISOR_ALLOCATED: Rva = Rva(0x8dfa24);
pub const ATTACH_SCIENTIST: Rva = Rva(0xa0bfa0);
pub const PROMOTE_AUTONOMY: Rva = Rva(0xa3c920);
pub const REDUCE_AUTONOMY: Rva = Rva(0xa3e42a);
pub const DIPLOMACY: Rva = Rva(0xa6ea7f);
pub const DIPLOMACY_NO_DEFICIT: Rva = Rva(0xa6eaa4);
pub const JUSTIFY_WAR: Rva = Rva(0xa86638);
pub const CALL_ALLY: Rva = Rva(0xa97fcf);
pub const JOIN_ALLY: Rva = Rva(0xa9fea2);
pub const SCRIPTED_DIPLOMACY: Rva = Rva(0xaf2221);
pub const PP_EFFECT: Rva = Rva(0xb802e5);
pub const SCALED_EFFECT: Rva = Rva(0xb81a8d);
pub const CP_EFFECT: Rva = Rva(0xb89469);
pub const GROUND_CREW_RELEASE: Rva = Rva(0xd4c9ed);
pub const ABILITY_ALLOCATION: Rva = Rva(0xd5bf91);
pub const DECISION: Rva = Rva(0xedcf6d);
pub const TIMEOUT: Rva = Rva(0xede502);
pub const TARGETED: Rva = Rva(0xee844d);
pub const IDEA: Rva = Rva(0xefab59);
pub const DESTROY_STATUS: Rva = Rva(0xf3601c);
pub const TIMED_ACTIVITY: Rva = Rva(0xf386eb);
pub const MIO_POLICY: Rva = Rva(0xf8eb96);
pub const RAID_ALLOCATION: Rva = Rva(0x102caf4);
pub const RAID_SPEND: Rva = Rva(0x102d5c5);
pub const REASSIGN_LEADER: Rva = Rva(0x1457074);
pub const ASSIGN_LEADER: Rva = Rva(0x14571e3);
pub const MEDAL: Rva = Rva(0x1484a81);
pub const AIR_ALLOCATION: Rva = Rva(0x1b0b0f7);
pub const AIR_SPEND: Rva = Rva(0x1b33753);
pub const CONSOLE_CP: Rva = Rva(0x1c6389f);
pub const CONSOLE_PP: Rva = Rva(0x1c6ae8e);
pub const ADD_IDEA: Rva = Rva(0x1cf3328);
pub const ADVISOR_ROLE: Rva = Rva(0x1cf422a);
pub const HIRE_PP: Rva = Rva(0x1cf4de3);
pub const HIRE_CP: Rva = Rva(0x1cf4e2e);
pub const REMOVE_IDEA: Rva = Rva(0x1cf5c95);
pub const REPLACE_IDEA: Rva = Rva(0x1cf6b8d);
pub const REPLACE_PP: Rva = Rva(0x1cf7ad9);
pub const REPLACE_CP: Rva = Rva(0x1cf7b20);
pub const TACTIC: Rva = Rva(0x1d0f711);
pub const SCORCH: Rva = Rva(0x1d10127);
pub const OFFICER: Rva = Rva(0x1d11018);
pub const CAPTAIN: Rva = Rva(0x1d11595);
pub const PRIDE: Rva = Rva(0x22653ea);
pub const SPYMASTER: Rva = Rva(0x22dc769);
pub const ARMY_LEADER: Rva = Rva(0x233e439);
pub const TRAIT: Rva = Rva(0x2343646);
pub const RECRUIT_SCIENTIST: Rva = Rva(0x27a1844);

pub const CALLERS: &[Rva] = &[
    ADVISOR_REMOVED,
    ADVISOR_ALLOCATED,
    ATTACH_SCIENTIST,
    PROMOTE_AUTONOMY,
    REDUCE_AUTONOMY,
    DIPLOMACY,
    DIPLOMACY_NO_DEFICIT,
    JUSTIFY_WAR,
    CALL_ALLY,
    JOIN_ALLY,
    SCRIPTED_DIPLOMACY,
    PP_EFFECT,
    SCALED_EFFECT,
    CP_EFFECT,
    GROUND_CREW_RELEASE,
    ABILITY_ALLOCATION,
    DECISION,
    TIMEOUT,
    TARGETED,
    IDEA,
    FOCUS_REFUNDED,
    FOCUS_SPENT,
    DESTROY_STATUS,
    DAILY_PP_RESULT,
    TIMED_ACTIVITY,
    MIO_POLICY,
    RAID_ALLOCATION,
    RAID_SPEND,
    REASSIGN_LEADER,
    ASSIGN_LEADER,
    MEDAL,
    AIR_ALLOCATION,
    AIR_SPEND,
    CONSOLE_CP,
    CONSOLE_PP,
    ADD_IDEA,
    ADVISOR_ROLE,
    HIRE_PP,
    HIRE_CP,
    REMOVE_IDEA,
    REPLACE_IDEA,
    REPLACE_PP,
    REPLACE_CP,
    RECRUITMENT_SPENT,
    TACTIC,
    SCORCH,
    OFFICER,
    CAPTAIN,
    PRIDE,
    SPYMASTER,
    ARMY_LEADER,
    TRAIT,
    PROMOTION_SPENT,
    RECRUIT_SCIENTIST,
];

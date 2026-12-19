use super::Rva;

pub const DIPLOMACY: Rva = Rva(0xa6e0c0);
pub const DIPLOMACY_END: Rva = Rva(0xa6f0da);
pub const SCRIPTED_DIPLOMACY: Rva = Rva(0xaf2170);
pub const SCRIPTED_DIPLOMACY_END: Rva = Rva(0xaf22ab);
pub const DECISION: Rva = Rva(0xedce70);
pub const DECISION_END: Rva = Rva(0xedd21a);
pub const TARGETED_DECISION: Rva = Rva(0xee8320);
pub const TARGETED_DECISION_END: Rva = Rva(0xee856c);
pub const TIMEOUT_FRAME: Rva = Rva(0xede39d);
pub const TIMEOUT_END: Rva = Rva(0xede689);
pub const ON_ACTION: Rva = Rva(0x22b7220);
pub const ON_ACTION_END: Rva = Rva(0x22b787c);
pub const CIVIL_WAR: Rva = Rva(0x1be5940);
pub const CIVIL_WAR_END: Rva = Rva(0x1be6904);
pub const JOIN_WAR: Rva = Rva(0xa59030);
pub const JOIN_WAR_END: Rva = Rva(0xa590e1);
pub const END_WAR: Rva = Rva(0xad0f00);
pub const CREATE_CONFERENCE: Rva = Rva(0xebcb90);
pub const CREATE_CONFERENCE_END: Rva = Rva(0xebcdf6);
pub const START_CONFERENCE: Rva = Rva(0xebcdee);
pub const APPLY_CONFERENCE: Rva = Rva(0xe87570);
pub const APPLY_CONFERENCE_END: Rva = Rva(0xe87927);
pub const ANNEX: Rva = Rva(0xd7b790);
pub const ANNEX_END: Rva = Rva(0xd7d97e);
pub const ANNEX_ACTION: Rva = Rva(0xd7d7e2);

pub const LINK_WAR: Rva = Rva(0xacf6fe);
pub const WAR_LINKED: Rva = Rva(0xacf70a);

pub const SITES: &[Rva] = &[
    DIPLOMACY,
    DIPLOMACY_END,
    SCRIPTED_DIPLOMACY,
    SCRIPTED_DIPLOMACY_END,
    DECISION,
    DECISION_END,
    TARGETED_DECISION,
    TARGETED_DECISION_END,
    TIMEOUT_FRAME,
    TIMEOUT_END,
    ON_ACTION,
    ON_ACTION_END,
    CIVIL_WAR,
    CIVIL_WAR_END,
    JOIN_WAR,
    JOIN_WAR_END,
    END_WAR,
    CREATE_CONFERENCE,
    CREATE_CONFERENCE_END,
    START_CONFERENCE,
    APPLY_CONFERENCE,
    APPLY_CONFERENCE_END,
    ANNEX,
    ANNEX_END,
    ANNEX_ACTION,
    LINK_WAR,
    WAR_LINKED,
];

pub const INITIALIZE_RELATION: Rva = Rva(0xae06f1);
pub const DECLARATION: Rva = Rva(0xa58cca);
pub const JOIN: Rva = Rva(0xa593c3);
pub const TRANSFER: Rva = Rva(0x1be7a2e);
pub const DIPLOMATIC_COMMAND: Rva = Rva(0xa6db34);
pub const DECLARE_WAR_EFFECT: Rva = Rva(0xb8411f);
pub const CIVIL_WAR_DECLARATION: Rva = Rva(0x1be89ea);
pub const GIVE_GUARANTEE: Rva = Rva(0xbdbb14);
pub const GIVE_MILITARY_ACCESS: Rva = Rva(0xbdc06e);
pub const EMBARGO: Rva = Rva(0xc329ee);
pub const GIVE_MARKET_ACCESS: Rva = Rva(0xe19c6e);
pub const OFFER_JOIN_FACTION: Rva = Rva(0x9cd266);
pub const CONSOLE_DIPLOMACY: Rva = Rva(0x1c4c641);
pub const START_CIVIL_WAR: Rva = Rva(0xbd820f);
pub const COUP: Rva = Rva(0xf5928b);
pub const CONSOLE_CIVIL_WAR: Rva = Rva(0x1c70986);
pub const CONSOLE_CIVIL_WAR_SECOND: Rva = Rva(0x1c70b62);
pub const DECLARATION_JOIN: Rva = Rva(0xa82123);
pub const ADD_TO_WAR: Rva = Rva(0xb8913b);
pub const SUBJECT_JOINS_OVERLORD: Rva = Rva(0xada4f2);
pub const OVERLORD_JOINS_SUBJECT: Rva = Rva(0xada76a);
pub const JOIN_ALLY: Rva = Rva(0xa9f806);
pub const CALL_ALLY: Rva = Rva(0xa97740);
pub const CIVIL_WAR_TRANSFER_END: Rva = Rva(0x1be787a);
pub const ANNEX_END_WAR: Rva = Rva(0xd7d1ec);
pub const SUBJECT_OVERLORD_END: Rva = Rva(0xada0ea);
pub const SUBJECT_WARS_END: Rva = Rva(0xada277);
pub const STATUS_RESET_END: Rva = Rva(0xadbe62);
pub const PEACE_END: Rva = Rva(0xe96c83);
pub const CONSOLE_PEACE: Rva = Rva(0x1c3b673);
pub const START_PEACE_CONFERENCE: Rva = Rva(0xbf6be0);
pub const WHITE_PEACE: Rva = Rva(0xbf5a51);
pub const SURRENDER: Rva = Rva(0xd616bb);
pub const PEACE_PROPOSAL: Rva = Rva(0xa8baf0);
pub const CIVIL_WAR_ANNEX: Rva = Rva(0x1be872d);
pub const CONSOLE_ANNEX: Rva = Rva(0x1c51d1a);
pub const CONSOLE_ANNEX_SECOND: Rva = Rva(0x1c51f91);
pub const INTEGRATION: Rva = Rva(0xa3e83a);
pub const BORDER_ATTACKER_ANNEX: Rva = Rva(0x1b913a0);
pub const BORDER_DEFENDER_ANNEX: Rva = Rva(0x1b9130f);
pub const PEACE_ANNEX: Rva = Rva(0x2720fc8);
pub const PEACE_ANNEX_TAIL: Rva = Rva(0xe8789c);
pub const ANNEX_EFFECT: Rva = Rva(0xbd5d88);
pub const TRANSFER_STATE_TO_ANNEX: Rva = Rva(0xc69dc2);
pub const TRANSFER_STATE_ANNEX: Rva = Rva(0xbbe707);

pub const CALLERS: &[Rva] = &[
    INITIALIZE_RELATION,
    DECLARATION,
    JOIN,
    TRANSFER,
    DIPLOMATIC_COMMAND,
    DECLARE_WAR_EFFECT,
    CIVIL_WAR_DECLARATION,
    GIVE_GUARANTEE,
    GIVE_MILITARY_ACCESS,
    EMBARGO,
    GIVE_MARKET_ACCESS,
    OFFER_JOIN_FACTION,
    CONSOLE_DIPLOMACY,
    START_CIVIL_WAR,
    COUP,
    CONSOLE_CIVIL_WAR,
    CONSOLE_CIVIL_WAR_SECOND,
    DECLARATION_JOIN,
    ADD_TO_WAR,
    SUBJECT_JOINS_OVERLORD,
    OVERLORD_JOINS_SUBJECT,
    JOIN_ALLY,
    CALL_ALLY,
    CIVIL_WAR_TRANSFER_END,
    ANNEX_END_WAR,
    SUBJECT_OVERLORD_END,
    SUBJECT_WARS_END,
    STATUS_RESET_END,
    PEACE_END,
    CONSOLE_PEACE,
    START_PEACE_CONFERENCE,
    WHITE_PEACE,
    SURRENDER,
    PEACE_PROPOSAL,
    CIVIL_WAR_ANNEX,
    CONSOLE_ANNEX,
    CONSOLE_ANNEX_SECOND,
    INTEGRATION,
    BORDER_ATTACKER_ANNEX,
    BORDER_DEFENDER_ANNEX,
    PEACE_ANNEX,
    PEACE_ANNEX_TAIL,
    ANNEX_EFFECT,
    TRANSFER_STATE_TO_ANNEX,
    TRANSFER_STATE_ANNEX,
];

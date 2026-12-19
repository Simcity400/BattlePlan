use super::Rva;

pub const SET_OWNER: Rva = Rva(0xdbc8d0);
pub const OWNER_SET: Rva = Rva(0xdbd27a);
pub const RELEASE: Rva = Rva(0xd70930);
pub const RELEASE_END: Rva = Rva(0xd70a77);
pub const RELEASE_COMMAND: Rva = Rva(0xd70d20);
pub const RELEASE_COMMAND_END: Rva = Rva(0xd70e0c);

pub const SITES: &[Rva] = &[
    SET_OWNER,
    OWNER_SET,
    RELEASE,
    RELEASE_END,
    RELEASE_COMMAND,
    RELEASE_COMMAND_END,
];

pub const RELEASE_EFFECT: Rva = Rva(0xbe7c75);
pub const RELEASE_ON_CONTROLLED: Rva = Rva(0xbe7fa8);
pub const RELEASE_PUPPET: Rva = Rva(0xbe8358);
pub const RELEASE_PUPPET_ON_CONTROLLED: Rva = Rva(0xbe886b);
pub const RELEASE_AUTONOMY: Rva = Rva(0xbea0d0);
pub const RELEASE_COMMAND_CALLER: Rva = Rva(0x1cfce49);

pub const TRANSFER_STATE: Rva = Rva(0xbbe689);
pub const SET_STATE_OWNER: Rva = Rva(0xbbeb63);
pub const TRANSFER_STATE_TO: Rva = Rva(0xc69d3b);
pub const SET_STATE_OWNER_TO: Rva = Rva(0xc6a33f);
pub const STATE_RELEASE: Rva = Rva(0xd70c2c);
pub const STATE_ANNEX: Rva = Rva(0xd7c9f7);
pub const STATE_READ: Rva = Rva(0xdbc742);
pub const STATE_IMPASSABLE: Rva = Rva(0xdc6706);
pub const STATE_DAILY: Rva = Rva(0xdc727d);
pub const BORDER_DEFENDER_WINS: Rva = Rva(0x1b912b6);
pub const BORDER_ATTACKER_WINS: Rva = Rva(0x1b91349);
pub const CIVIL_WAR_TRANSFER: Rva = Rva(0x1be9a9b);
pub const CIVIL_WAR: Rva = Rva(0x1be9d40);
pub const CIVIL_WAR_SECOND: Rva = Rva(0x1be9f60);
pub const CONSOLE_OWNER: Rva = Rva(0x1c486cb);
pub const OWNER_FIX: Rva = Rva(0x210b2f6);
pub const STATE_HISTORY: Rva = Rva(0x26fdf90);
pub const PEACE_BENEFICIARY: Rva = Rva(0x271c16a);
pub const PEACE_WINNER: Rva = Rva(0x271edf7);
pub const PEACE_LIBERATED_FIRST: Rva = Rva(0x27238ed);
pub const PEACE_LIBERATED_REST: Rva = Rva(0x272393a);

pub const CALLERS: &[Rva] = &[
    RELEASE_EFFECT,
    RELEASE_ON_CONTROLLED,
    RELEASE_PUPPET,
    RELEASE_PUPPET_ON_CONTROLLED,
    RELEASE_AUTONOMY,
    RELEASE_COMMAND_CALLER,
    TRANSFER_STATE,
    SET_STATE_OWNER,
    TRANSFER_STATE_TO,
    SET_STATE_OWNER_TO,
    STATE_RELEASE,
    STATE_ANNEX,
    STATE_READ,
    STATE_IMPASSABLE,
    STATE_DAILY,
    BORDER_DEFENDER_WINS,
    BORDER_ATTACKER_WINS,
    CIVIL_WAR_TRANSFER,
    CIVIL_WAR,
    CIVIL_WAR_SECOND,
    CONSOLE_OWNER,
    OWNER_FIX,
    STATE_HISTORY,
    PEACE_BENEFICIARY,
    PEACE_WINNER,
    PEACE_LIBERATED_FIRST,
    PEACE_LIBERATED_REST,
];

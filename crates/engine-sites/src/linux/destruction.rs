use super::Rva;

pub const ARMY_REQUESTS: Rva = Rva(0x4485778);
pub const REINFORCEMENT_GROUP: Rva = Rva(0x4485428);
pub const UPGRADE_GROUP: Rva = Rva(0x4485600);

pub const DELETE: Rva = Rva(0x210bc80);
pub const QUEUE: Rva = Rva(0x210b970);
pub const FREE: Rva = Rva(0x1b5b300);
pub const RETURN: Rva = Rva(0x210c25c);
pub const RETURNED: Rva = Rva(0x210c261);
pub const HQ_RETURN: Rva = Rva(0x235af04);
pub const HQ_RETURNED: Rva = Rva(0x235af09);
pub const VOLUNTEER_TRANSFER: Rva = Rva(0xaf996d);
pub const VOLUNTEER_TRANSFERRED: Rva = Rva(0xaf9976);
pub const EXILE_TRANSFER: Rva = Rva(0x26c53f2);
pub const EXILE_TRANSFERRED: Rva = Rva(0x26c53fa);
pub const EXILE_SCALE: Rva = Rva(0x1b7d6ac);
pub const EXILE_ROUNDED: Rva = Rva(0x1b7d6b9);
pub const VOLUNTEER_SCALE: Rva = Rva(0xaf9695);
pub const VOLUNTEER_SCALED: Rva = Rva(0xaf969a);
pub const ESCAPE_SCALE: Rva = Rva(0xd6343f);
pub const ESCAPE_SCALED: Rva = Rva(0xd63444);
pub const STOCKPILE_SCALE: Rva = Rva(0xc37495);
pub const STOCKPILE_SCALED: Rva = Rva(0xc3749d);
pub const DIVISION_SCALE: Rva = Rva(0xc374cd);
pub const DIVISION_SCALED: Rva = Rva(0xc374d2);
pub const IMMEDIATE_DAMAGE: Rva = Rva(0x1b6bc31);
pub const IMMEDIATE_DAMAGED: Rva = Rva(0x1b6bdd6);
pub const MERGE_GROUP: Rva = Rva(0x2554f47);
pub const MERGED_GROUP: Rva = Rva(0x2554f4c);
pub const MERGE_SINGLE: Rva = Rva(0x2554fe1);
pub const MERGED_SINGLE: Rva = Rva(0x2554fe6);

pub const SITES: &[Rva] = &[
    DELETE,
    QUEUE,
    FREE,
    RETURN,
    RETURNED,
    HQ_RETURN,
    HQ_RETURNED,
    VOLUNTEER_TRANSFER,
    VOLUNTEER_TRANSFERRED,
    EXILE_TRANSFER,
    EXILE_TRANSFERRED,
    EXILE_SCALE,
    EXILE_ROUNDED,
    VOLUNTEER_SCALE,
    VOLUNTEER_SCALED,
    ESCAPE_SCALE,
    ESCAPE_SCALED,
    STOCKPILE_SCALE,
    STOCKPILE_SCALED,
    DIVISION_SCALE,
    DIVISION_SCALED,
    IMMEDIATE_DAMAGE,
    IMMEDIATE_DAMAGED,
    MERGE_GROUP,
    MERGED_GROUP,
    MERGE_SINGLE,
    MERGED_SINGLE,
];

pub const VOLUNTEER_CLEANUP: Rva = Rva(0xaf67a0);
pub const VOLUNTEER_READ: Rva = Rva(0xaf6f0e);
pub const FAILED_CREATE: Rva = Rva(0xbfaf37);
pub const DELETE_UNIT_EFFECT: Rva = Rva(0xbfd8e9);
pub const DELETE_UNITS_EFFECT: Rva = Rva(0xc20d0f);
pub const DESTROY_UNIT_EFFECT: Rva = Rva(0xc78343);
pub const COUNTRY_READ: Rva = Rva(0xd46b1b);
pub const COUNTRY_RESET: Rva = Rva(0xd4ff80);
pub const TEMPLATE_REMOVED: Rva = Rva(0xd57594);
pub const CAPITULATION: Rva = Rva(0xd608d5);
pub const DELETE_ALL: Rva = Rva(0xd790a3);
pub const TRANSFER_ALL: Rva = Rva(0xd795f5);
pub const DISBAND: Rva = Rva(0x2549494);
pub const MERGE_DELETE: Rva = Rva(0x2554b68);
pub const EXILE_CLEANUP: Rva = Rva(0x26c3310);
pub const EXILE_READ: Rva = Rva(0x26c3938);
pub const EXILE_TEMPLATE_REMOVED: Rva = Rva(0x26c50e5);
pub const VOLUNTEER_QUEUE: Rva = Rva(0xaf8e12);
pub const EFFECT_QUEUE: Rva = Rva(0xc2d499);
pub const UPDATE_QUEUE: Rva = Rva(0xd92ec4);
pub const UPDATE_LAST_QUEUE: Rva = Rva(0xd9333d);
pub const UNIT_QUEUE: Rva = Rva(0xdc42a2);
pub const TRANSFER_QUEUE: Rva = Rva(0x14138c6);
pub const OVERRUN_QUEUE: Rva = Rva(0x1b5ea76);
pub const ARMY_QUEUE: Rva = Rva(0x1b70884);
pub const FAKE_QUEUE: Rva = Rva(0x1c0278a);
pub const HQ_QUEUE: Rva = Rva(0x235affa);

pub const CALLERS: &[Rva] = &[
    super::ARMY_WIPE_DELETED,
    super::DEFERRED_DELETED,
    VOLUNTEER_CLEANUP,
    VOLUNTEER_READ,
    FAILED_CREATE,
    DELETE_UNIT_EFFECT,
    DELETE_UNITS_EFFECT,
    DESTROY_UNIT_EFFECT,
    COUNTRY_READ,
    COUNTRY_RESET,
    TEMPLATE_REMOVED,
    CAPITULATION,
    DELETE_ALL,
    TRANSFER_ALL,
    DISBAND,
    MERGE_DELETE,
    EXILE_CLEANUP,
    EXILE_READ,
    EXILE_TEMPLATE_REMOVED,
    VOLUNTEER_QUEUE,
    EFFECT_QUEUE,
    UPDATE_QUEUE,
    UPDATE_LAST_QUEUE,
    UNIT_QUEUE,
    TRANSFER_QUEUE,
    OVERRUN_QUEUE,
    ARMY_QUEUE,
    FAKE_QUEUE,
    HQ_QUEUE,
];

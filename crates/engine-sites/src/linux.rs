use super::Rva;
use engine_build::linux::CodeLayout;

pub struct Layout(CodeLayout);

#[derive(Clone)]
pub struct Located {
    base: usize,
    layout: CodeLayout,
}

pub const MODIFIER_FLAGS_GETTER: Rva = Rva(0x20add20);
pub const WAR_NAME_PREFIX: Rva = Rva(0x37d2d20);
pub const PEACE_TAKE_NAVY_LABEL: Rva = Rva(0x3706f04);
pub const OCEAN_KEY: Rva = Rva(0x398320f);
pub const UNSET_SPYMASTER_DATE: Rva = Rva(0x453d8e8);
pub const DAYLIGHT_SCALE: Rva = Rva(0x453da50);
pub const NEXT_UNIT_ID: Rva = Rva(0x453cd04);
pub const THEATER_GROUP_INDEX: Rva = Rva(0x453cd08);
pub const MILITARY_DEPLOYMENT_LINE_INDEX: Rva = Rva(0x453ce60);
pub const MILITARY_DEPLOYMENT_CONVEYOR_INDEX: Rva = Rva(0x453ce64);
pub const EQUIPMENT_VARIANT_INDEX: Rva = Rva(0x453cd00);
pub const COUNTRY_LEADER_INDEX: Rva = Rva(0x453ce38);
pub const MOVE_STRENGTH_THRESHOLD: Rva = Rva(0x376f2e0);
pub const MOVE_ORGANISATION_THRESHOLD: Rva = Rva(0x376f2d8);
pub const EXECUTE_BATCHED_COMMAND: Rva = Rva(0x2f3382b);
pub const EXECUTE_IMMEDIATE_COMMAND: Rva = Rva(0x2f33f57);
pub const PEACE_FINALIZER: Rva = Rva(0xe8820f);
pub const HOURLY_PROGRESS_RESET: Rva = Rva(0x20f94cd);
pub const HOURLY_TICK_COMMAND: Rva = Rva(0x448cc08);
pub const HOURLY_SESSION_MODE: Rva = Rva(0x2536193);
pub const HOURLY_AIR_START: Rva = Rva(0x20fa1d7);
pub const AIR_MISSIONS_BEGIN: Rva = Rva(0x2409164);
pub const HOURLY_AIR_END: Rva = Rva(0x20fa26e);
pub const AIR_MISSION_BRANCH: Rva = Rva(0x1b156da);
pub const AIR_MISSION_END: Rva = Rva(0x1b163b2);
pub const PARADROP_BEGIN: Rva = Rva(0x1b1666e);
pub const PARADROP_DAMAGE: Rva = Rva(0x1b166bf);
pub const PARADROP_DAMAGED: Rva = Rva(0x1b166c5);
pub const PARADROP_LANDING: Rva = Rva(0x1b166e3);
pub const HOURLY_COMBAT_START: Rva = Rva(0x20fa6f7);
pub const HOURLY_COMBAT_END: Rva = Rva(0x20fa6fc);
pub const COMBAT_ATTACK: Rva = Rva(0x1c195ec);
pub const COMBAT_ATTACK_RETURN: Rva = Rva(0x1c195f2);
pub const COMBAT_REFRESH_ALL: Rva = Rva(0x1c19b10);
pub const COMBAT_SIDE_REFRESH_ADD: Rva = Rva(0x1beac9b);
pub const COMBAT_SIDE_REFRESH_REMOVE: Rva = Rva(0x1beb2a9);
pub const COMBAT_SIDE_REFRESH_TRANSFER: Rva = Rva(0x1ae4af4);
pub const COMBAT_OPEN_ATTACKER_ADDED: Rva = Rva(0x1c1b7a1);
pub const COMBAT_OPEN_DEFENDER_ADDED: Rva = Rva(0x1c1b7b2);
pub const LAND_WITHDRAWALS: Rva = Rva(0x1bfc459);
pub const LAND_CHECK_UNITS: Rva = Rva(0x1bfc46c);
pub const LAND_ATTACK_BEGIN: Rva = Rva(0x1bfc4db);
pub const LAND_HIT: Rva = Rva(0x1bf9fd2);
pub const LAND_ATTACK_END: Rva = Rva(0x1bfc4e8);
pub const NAVAL_AA_BEGIN: Rva = Rva(0x1acc499);
pub const NAVAL_AA_END: Rva = Rva(0x1acc554);
pub const NAVAL_AIR_END: Rva = Rva(0x1acc237);
pub const TRANSPORT_DAMAGE_BEFORE: Rva = Rva(0x22a0e9b);
pub const TRANSPORT_DAMAGE_AFTER: Rva = Rva(0x22a0ea0);
pub const COMBAT_UPDATE_END: Rva = Rva(0x1c1974b);
pub const COMBAT_TERMINATION_CHECK: Rva = Rva(0x1c19895);
pub const COMBAT_TERMINATION_RESULT: Rva = Rva(0x1c198a5);
pub const COMBAT_TERMINATION_END: Rva = Rva(0x1c198bf);
pub const COMBAT_REENTRY_QUEUE: Rva = Rva(0x1c199b2);
pub const COMBAT_JOIN_BEGIN: Rva = Rva(0x1c1c206);
pub const COMBAT_JOIN_PREVIOUS: Rva = Rva(0x1c1c33b);
pub const COMBAT_JOIN_END: Rva = Rva(0x1c1c352);
pub const FAKE_DIVISION_REVEAL: Rva = Rva(0x1c025ef);
pub const COMBAT_OVERRUN_START: Rva = Rva(0x1c1c4a7);
pub const COMBAT_REENTRY_END: Rva = Rva(0x1c1c62a);
pub const RAILWAY_GUN_OVERRUN: Rva = Rva(0x14172e0);
pub const GENERAL_CAPTURE: Rva = Rva(0x145bf7e);
pub const COMBAT_FINALIZE: Rva = Rva(0x1c1a7a3);
pub const BORDER_TERMINATION_RESULT: Rva = Rva(0x1b90fdd);
pub const STRIKE_AA_BEGIN: Rva = Rva(0x1b17279);
pub const STRIKE_AA_END: Rva = Rva(0x1b17424);
pub const STRIKE_BUILDING_BRANCH: Rva = Rva(0x1b1745c);
pub const STRIKE_NAVAL_BRANCH: Rva = Rva(0x1b1749c);
pub const STRIKE_TARGET_BRANCH: Rva = Rva(0x1b177ee);
pub const STRIKE_RESOLVED: Rva = Rva(0x1b1780d);
pub const STRIKE_END: Rva = Rva(0x1b179bb);
pub const BUILDING_DAMAGE_BEFORE: Rva = Rva(0x886f00);
pub const BUILDING_DAMAGE_AFTER: Rva = Rva(0x886fad);
pub const BUILDING_LEVEL_NOTIFICATION: Rva = Rva(0x886cd0);
pub const SCORCH_RETURN: Rva = Rva(0x1d10314);
pub const CRITICAL_BOMBARDMENT_RETURN: Rva = Rva(0x1bfadf8);
pub const SCRIPTED_BUILDING_DAMAGE_RETURN: Rva = Rva(0xc63891);
pub const BUILDING_DAMAGE_RETURNS: [Rva; 7] = [
    Rva(0x1accbb0),
    Rva(0x1b1b78a),
    CRITICAL_BOMBARDMENT_RETURN,
    Rva(0x1bfafcd),
    Rva(0x1bfb04c),
    Rva(0xdc7a1c),
    SCRIPTED_BUILDING_DAMAGE_RETURN,
];
pub const SCRIPT_ROSTER: Rva = Rva(0x2104626);
pub const SCRIPT_COUNTRY: Rva = Rva(0x2104668);
pub const SCRIPT_RETURN: Rva = Rva(0x2104676);
pub const SCRIPT_END: Rva = Rva(0x2104709);
pub const SCRIPT_BEFORE: Rva = Rva(0x1ff5893);
pub const SCRIPT_ACCEPTED: Rva = Rva(0x1ff5c6a);
pub const SCRIPT_VIEWER: Rva = Rva(0x1ff5f7b);
pub const SCRIPT_PLAYER: Rva = Rva(0x1ff67b2);
pub const SCRIPT_OPEN: Rva = Rva(0x1ff688b);
pub const SCRIPT_REQUEST_RETURN: Rva = Rva(0x1ff68b0);
pub const WINDOW_BUILD: Rva = Rva(0x28b45c6);
pub const WINDOW_CREATED: Rva = Rva(0x28b4165);
pub const WINDOW_REBUILT: Rva = Rva(0x28b7a18);
pub const WINDOW_PICTURE: Rva = Rva(0x28b5ea4);
pub const WINDOW_OPTION_TEST: Rva = Rva(0x28b4b8a);
pub const WINDOW_OPTION: Rva = Rva(0x28b4bd3);
pub const WINDOW_FALLBACK_TEST: Rva = Rva(0x28b4c0b);
pub const WINDOW_FALLBACK: Rva = Rva(0x28b4d29);
pub const WINDOW_COMMIT: Rva = Rva(0x28b5493);
pub const OPERATION_COUNT: Rva = Rva(0x22ce6bd);
pub const OPERATION_ENTRY: Rva = Rva(0x22ce7dd);
pub const OPERATION_TARGET: Rva = Rva(0x22ce7f6);
pub const OPERATION_COMPLETION: Rva = Rva(0x22ce85a);
pub const LAND_COMBAT_OPENED: Rva = Rva(0x1c1b81c);
pub const ARMY_EXIT_BEFORE: Rva = Rva(0x1b79480);
pub const ARMY_EXIT_AFTER: Rva = Rva(0x1b79834);
pub const ARMY_SIDE_EXIT: Rva = Rva(0x1beba36);
pub const ARMY_SIDE_REMOVED: Rva = Rva(0x1beba53);
pub const COMBAT_SIDE_REFRESH: Rva = Rva(0x1bea860);
pub const ARMY_WIPE: Rva = Rva(0x1bebd78);
pub const ARMY_WIPE_RETURN: Rva = Rva(0x1bebd7e);
pub const ARMY_WIPE_DELETE: Rva = Rva(0x1beb6ca);
pub const ARMY_WIPE_DELETED: Rva = Rva(0x1beb6cf);
pub const ARMY_OVERRUN: Rva = Rva(0x1b5e977);
pub const HOURLY_RETIRE_ENTER: Rva = Rva(0x20f93d4);
pub const HOURLY_RETIRE_EXIT: Rva = Rva(0x20f93d9);
pub const DEFERRED_DELETE: Rva = Rva(0x2130b9a);
pub const DEFERRED_DELETED: Rva = Rva(0x2130b9f);
pub const ARMY_LOSS_BEFORE: Rva = Rva(0x1b7981d);
pub const ARMY_LOSS_AFTER: Rva = Rva(0x1b79822);
pub const ATTRITION_POSITIVE: Rva = Rva(0x1b6f911);
pub const ATTRITION_RETURN: Rva = Rva(0x1b704d7);
pub const ATTRITION_REMOVE: Rva = Rva(0x1b6fd7e);
pub const ATTRITION_REMOVED: Rva = Rva(0x1b6fd83);
pub const NUCLEAR_BEGIN: Rva = Rva(0x21053a6);
pub const NUCLEAR_END: Rva = Rva(0x21053e4);
pub const NUCLEAR_IMPACT: Rva = Rva(0x22a5ec4);
pub const NUCLEAR_NOTIFY: Rva = Rva(0x22a655d);
pub const NUCLEAR_SUPPORT: Rva = Rva(0x22a634a);
pub const NUCLEAR_SUPPORT_END: Rva = Rva(0x22a634f);
pub const NUCLEAR_UNITS: Rva = Rva(0x22a6b40);
pub const NUCLEAR_UNITS_END: Rva = Rva(0x22a6cb6);
pub const NUCLEAR_WINGS_END: Rva = Rva(0x22a6d92);
pub const NUCLEAR_WING: Rva = Rva(0x22a6e8e);
pub const NUCLEAR_WING_END: Rva = Rva(0x22a6e93);
pub const NUCLEAR_BUILDING: Rva = Rva(0x886b10);
pub const NUCLEAR_BUILDING_END: Rva = Rva(0x886cc3);
pub const FUEL_ROSTER: Rva = Rva(0x2104b72);
pub const FUEL_COUNTRY: Rva = Rva(0x2104ba8);
pub const FUEL_ENTER: Rva = Rva(0x2104bc1);
pub const FUEL_BEGIN: Rva = Rva(0x1cb74ce);
pub const LEASE_FUEL: Rva = Rva(0x12b9cbe);
pub const LEASE_FUEL_END: Rva = Rva(0x1cb751b);
pub const FUEL_DISTRIBUTE: Rva = Rva(0x1cc05b7);
pub const FUEL_SETTLED: Rva = Rva(0x1cb711d);
pub const FUEL_EXIT: Rva = Rva(0x2104c59);
pub const AIR_LOSS_BEFORE: Rva = Rva(0x23f334b);
pub const AIR_LOSS_AFTER: Rva = Rva(0x23f335e);
pub const AIR_LOSS_OWN_RETURN: Rva = Rva(0x23e8933);
pub const AIR_LOSS_CREDIT_RETURN: Rva = Rva(0x23e89a6);
pub const CAS_HISTORY_RETURN: Rva = Rva(0x1bfbcbf);
pub const WING_REMOVAL_BEFORE: Rva = Rva(0x1b32bf0);
pub const WING_REMOVAL_AFTER: Rva = Rva(0x1b33119);
pub const AIR_EQUIPMENT_RETURNS: [Rva; 13] = [
    Rva(0x1048f15),
    Rva(0x1acb7af),
    Rva(0x1b179a2),
    Rva(0x1b188fa),
    Rva(0x1b1a8bb),
    Rva(0x1b1cece),
    Rva(0x1b3f372),
    Rva(0x1b4234d),
    Rva(0x1bfbb88),
    NUCLEAR_WING_END,
    Rva(0x23e8745),
    Rva(0x23e8876),
    Rva(0x23fd6e1),
];
pub const NAVAL_RESULT_SELECT: Rva = Rva(0x1ab558c);
pub const NAVAL_RESULT_FINISH: Rva = Rva(0x1ab5802);
pub const NAVAL_STRIKE_ROSTER: Rva = Rva(0x1ae4b20);
pub const NAVAL_STRIKE_FINALIZE: Rva = Rva(0x1ab2470);
pub const NAVAL_RESULT_RETURN: Rva = Rva(0x1bed3c5);
pub const NAVAL_COMBAT_RETURN: Rva = Rva(0x1c1a7a9);
pub const NAVAL_STRIKE_RETURNS: [Rva; 3] = [Rva(0x1c1cce6), Rva(0x1c1cf18), Rva(0x1c1d182)];
pub const DAILY_RESISTANCE_ENTER: Rva = Rva(0x20fe2b2);
pub const DAILY_RESISTANCE_EXIT: Rva = Rva(0x20fe2e2);
pub const RESISTANCE_ACTIVITY: Rva = Rva(0x23a31c0);
pub const RESISTANCE_ACTIVITY_RETURN: Rva = Rva(0x23a2ee2);
pub const GARRISON_DAMAGE_BEFORE: Rva = Rva(0x23a3018);
pub const GARRISON_DAMAGE_AFTER: Rva = Rva(0x23a301d);
pub const DAILY_COUNTRY_DISPATCH: Rva = Rva(0x20fe5ad);
pub const DAILY_PRODUCTION_ROSTER: Rva = Rva(0x20ff9d9);
pub const DAILY_PRODUCTION_COUNTRY: Rva = Rva(0x20ffa33);
pub const DAILY_PP_CALCULATE: Rva = Rva(0xf3859a);
pub const DAILY_PP_MODIFIER: Rva = Rva(0xf38eb4);
pub const DAILY_PP_RELATION: Rva = Rva(0xf3922a);
pub const DAILY_PP_MIO_RESEARCH: Rva = Rva(0xfeebdc);
pub const DAILY_PP_MIO_PRODUCTION: Rva = Rva(0xfeebf2);
pub const DAILY_PP_RATE: Rva = Rva(0xf395ea);
pub const DAILY_PP_ADD: Rva = Rva(0xf385e3);
pub const DAILY_PP_RESULT: Rva = Rva(0xf385e8);
pub const DAILY_CP_ADD: Rva = Rva(0xd5efc7);
pub const DAILY_CP_RESULT: Rva = Rva(0xd5f0cb);
pub const GOVERNMENT_CHANGED: Rva = Rva(0xf3f4b0);
pub const FORCE_GOVERNMENT_RETURN: Rva = Rva(0xf3d6c0);
pub const SET_POLITICS_RETURN: Rva = Rva(0xf3d83b);
pub const GOVERNMENT_SUBJECT: Rva = Rva(0xadb4f5);
pub const GOVERNMENT_EFFECT: Rva = Rva(0xb75973);
pub const GOVERNMENT_COUP: Rva = Rva(0xf5928b);
pub const ELECTION_ON_ACTION: Rva = Rva(0xf38564);
pub const ON_ACTION_EVENT: Rva = Rva(0x22b75be);
pub const ON_ACTION_RANDOM_EVENT: Rva = Rva(0x22b7855);
pub const ON_ACTION_EFFECT: Rva = Rva(0x22b7873);
pub const GOVERNMENT_CIVIL_WAR_FIRST: Rva = Rva(0x1be602c);
pub const GOVERNMENT_CIVIL_WAR_SECOND: Rva = Rva(0x1be8011);
pub const GOVERNMENT_CIVIL_WAR_PARTY: Rva = Rva(0x1be8763);
pub const GOVERNMENT_CONSOLE_SUBJECT: Rva = Rva(0x1c52364);
pub const GOVERNMENT_CONSOLE_PARTY: Rva = Rva(0x1c7433e);
pub const GOVERNMENT_PEACE: Rva = Rva(0x2724058);
pub const DAILY_XP_RESET: Rva = Rva(0x1caff54);
pub const DAILY_MARKET_ENTER: Rva = Rva(0x21002bb);
pub const DAILY_MARKET_EXIT: Rva = Rva(0x21002c0);
pub const WEEKLY_BRANCH: Rva = Rva(0x20f8768);
pub const WEEKLY_STATES_ENTER: Rva = Rva(0x2101220);
pub const WEEKLY_STATES_EXIT: Rva = Rva(0x2101260);
pub const MARKET_DELIVERY: Rva = Rva(0xe0031a);
pub const MARKET_PAYMENT: Rva = Rva(0xe0066a);
pub const FOCUS_SPEND: Rva = Rva(0xf21280);
pub const FOCUS_SPENT: Rva = Rva(0xf21285);
pub const FOCUS_REFUND: Rva = Rva(0xf20a8c);
pub const FOCUS_REFUNDED: Rva = Rva(0xf20a91);
pub const PROMOTION_SPEND: Rva = Rva(0x2552dbe);
pub const PROMOTION_SPENT: Rva = Rva(0x2552dc3);
pub const RECRUITMENT_SPEND: Rva = Rva(0x1cffd20);
pub const RECRUITMENT_SPENT: Rva = Rva(0x1cffd25);
pub const PRODUCTION_ENTER: Rva = Rva(0xd5edc8);
pub const PRODUCTION_EXIT: Rva = Rva(0xd5edcd);
pub const PRODUCTION_CREDIT: Rva = Rva(0xf9dea0);
pub const PRODUCTION_DELIVERY: Rva = Rva(0xfc6dd0);
pub const PRODUCTION_ROCKET: Rva = Rva(0x2742c60);
pub const CONSTRUCTION_START: Rva = Rva(0xfde958);
pub const CONSTRUCTION_LINE: Rva = Rva(0xfdeb1b);
pub const CONSTRUCTION_RESULT: Rva = Rva(0xfdeba1);
pub const CONSTRUCTION_END: Rva = Rva(0xfded54);
pub const RAIL_PROGRESS: Rva = Rva(0x12176c0);
pub const BUILDING_SPEND: Rva = Rva(0xf989c8);
pub const LINKED_COMPLETION: Rva = Rva(0xf98ff7);
pub const BUILDING_RESET: Rva = Rva(0xf9aa10);
pub const DELIVERY_RETURNS: [Rva; 5] = [
    Rva(0x273c56d),
    Rva(0x273d331),
    Rva(0x273dd0a),
    Rva(0xfabc2b),
    Rva(0x2742db3),
];

const CODE: &[Rva] = &[
    MODIFIER_FLAGS_GETTER,
    EXECUTE_BATCHED_COMMAND,
    EXECUTE_IMMEDIATE_COMMAND,
    PEACE_FINALIZER,
    HOURLY_PROGRESS_RESET,
    HOURLY_SESSION_MODE,
    HOURLY_AIR_START,
    AIR_MISSIONS_BEGIN,
    HOURLY_AIR_END,
    AIR_MISSION_BRANCH,
    AIR_MISSION_END,
    PARADROP_BEGIN,
    PARADROP_DAMAGE,
    PARADROP_DAMAGED,
    PARADROP_LANDING,
    HOURLY_COMBAT_START,
    HOURLY_COMBAT_END,
    COMBAT_ATTACK,
    COMBAT_ATTACK_RETURN,
    COMBAT_REFRESH_ALL,
    COMBAT_SIDE_REFRESH_ADD,
    COMBAT_SIDE_REFRESH_REMOVE,
    COMBAT_SIDE_REFRESH_TRANSFER,
    COMBAT_OPEN_ATTACKER_ADDED,
    COMBAT_OPEN_DEFENDER_ADDED,
    LAND_WITHDRAWALS,
    LAND_CHECK_UNITS,
    LAND_ATTACK_BEGIN,
    LAND_HIT,
    LAND_ATTACK_END,
    NAVAL_AA_BEGIN,
    NAVAL_AA_END,
    NAVAL_AIR_END,
    TRANSPORT_DAMAGE_BEFORE,
    TRANSPORT_DAMAGE_AFTER,
    COMBAT_UPDATE_END,
    COMBAT_TERMINATION_CHECK,
    COMBAT_TERMINATION_RESULT,
    COMBAT_TERMINATION_END,
    COMBAT_REENTRY_QUEUE,
    COMBAT_JOIN_BEGIN,
    COMBAT_JOIN_PREVIOUS,
    COMBAT_JOIN_END,
    FAKE_DIVISION_REVEAL,
    COMBAT_OVERRUN_START,
    COMBAT_REENTRY_END,
    RAILWAY_GUN_OVERRUN,
    GENERAL_CAPTURE,
    COMBAT_FINALIZE,
    BORDER_TERMINATION_RESULT,
    STRIKE_AA_BEGIN,
    STRIKE_AA_END,
    STRIKE_BUILDING_BRANCH,
    STRIKE_NAVAL_BRANCH,
    STRIKE_TARGET_BRANCH,
    STRIKE_RESOLVED,
    STRIKE_END,
    BUILDING_DAMAGE_BEFORE,
    BUILDING_DAMAGE_AFTER,
    BUILDING_LEVEL_NOTIFICATION,
    SCORCH_RETURN,
    SCRIPT_ROSTER,
    SCRIPT_COUNTRY,
    SCRIPT_RETURN,
    SCRIPT_END,
    SCRIPT_BEFORE,
    SCRIPT_ACCEPTED,
    SCRIPT_VIEWER,
    SCRIPT_PLAYER,
    SCRIPT_OPEN,
    SCRIPT_REQUEST_RETURN,
    WINDOW_BUILD,
    WINDOW_CREATED,
    WINDOW_REBUILT,
    WINDOW_PICTURE,
    WINDOW_OPTION_TEST,
    WINDOW_OPTION,
    WINDOW_FALLBACK_TEST,
    WINDOW_FALLBACK,
    WINDOW_COMMIT,
    OPERATION_COUNT,
    OPERATION_ENTRY,
    OPERATION_TARGET,
    OPERATION_COMPLETION,
    LAND_COMBAT_OPENED,
    ARMY_EXIT_BEFORE,
    ARMY_EXIT_AFTER,
    ARMY_SIDE_EXIT,
    ARMY_SIDE_REMOVED,
    COMBAT_SIDE_REFRESH,
    ARMY_WIPE,
    ARMY_WIPE_RETURN,
    ARMY_WIPE_DELETE,
    ARMY_WIPE_DELETED,
    ARMY_OVERRUN,
    HOURLY_RETIRE_ENTER,
    HOURLY_RETIRE_EXIT,
    DEFERRED_DELETE,
    DEFERRED_DELETED,
    ARMY_LOSS_BEFORE,
    ARMY_LOSS_AFTER,
    ATTRITION_POSITIVE,
    ATTRITION_RETURN,
    ATTRITION_REMOVE,
    ATTRITION_REMOVED,
    NUCLEAR_BEGIN,
    NUCLEAR_END,
    NUCLEAR_IMPACT,
    NUCLEAR_NOTIFY,
    NUCLEAR_SUPPORT,
    NUCLEAR_SUPPORT_END,
    NUCLEAR_UNITS,
    NUCLEAR_UNITS_END,
    NUCLEAR_WINGS_END,
    NUCLEAR_WING,
    NUCLEAR_BUILDING,
    NUCLEAR_BUILDING_END,
    FUEL_ROSTER,
    FUEL_COUNTRY,
    FUEL_ENTER,
    FUEL_BEGIN,
    LEASE_FUEL,
    LEASE_FUEL_END,
    FUEL_DISTRIBUTE,
    FUEL_SETTLED,
    FUEL_EXIT,
    AIR_LOSS_BEFORE,
    AIR_LOSS_AFTER,
    AIR_LOSS_OWN_RETURN,
    AIR_LOSS_CREDIT_RETURN,
    CAS_HISTORY_RETURN,
    WING_REMOVAL_BEFORE,
    WING_REMOVAL_AFTER,
    NAVAL_RESULT_SELECT,
    NAVAL_RESULT_FINISH,
    NAVAL_STRIKE_ROSTER,
    NAVAL_STRIKE_FINALIZE,
    NAVAL_RESULT_RETURN,
    NAVAL_COMBAT_RETURN,
    DAILY_RESISTANCE_ENTER,
    DAILY_RESISTANCE_EXIT,
    RESISTANCE_ACTIVITY,
    RESISTANCE_ACTIVITY_RETURN,
    GARRISON_DAMAGE_BEFORE,
    GARRISON_DAMAGE_AFTER,
    DAILY_COUNTRY_DISPATCH,
    DAILY_PRODUCTION_ROSTER,
    DAILY_PRODUCTION_COUNTRY,
    DAILY_PP_CALCULATE,
    DAILY_PP_MODIFIER,
    DAILY_PP_RELATION,
    DAILY_PP_MIO_RESEARCH,
    DAILY_PP_MIO_PRODUCTION,
    DAILY_PP_RATE,
    DAILY_PP_ADD,
    DAILY_PP_RESULT,
    DAILY_CP_ADD,
    DAILY_CP_RESULT,
    GOVERNMENT_CHANGED,
    FORCE_GOVERNMENT_RETURN,
    SET_POLITICS_RETURN,
    GOVERNMENT_SUBJECT,
    GOVERNMENT_EFFECT,
    GOVERNMENT_COUP,
    ELECTION_ON_ACTION,
    ON_ACTION_EVENT,
    ON_ACTION_RANDOM_EVENT,
    ON_ACTION_EFFECT,
    GOVERNMENT_CIVIL_WAR_FIRST,
    GOVERNMENT_CIVIL_WAR_SECOND,
    GOVERNMENT_CIVIL_WAR_PARTY,
    GOVERNMENT_CONSOLE_SUBJECT,
    GOVERNMENT_CONSOLE_PARTY,
    GOVERNMENT_PEACE,
    DAILY_XP_RESET,
    DAILY_MARKET_ENTER,
    DAILY_MARKET_EXIT,
    WEEKLY_BRANCH,
    WEEKLY_STATES_ENTER,
    WEEKLY_STATES_EXIT,
    MARKET_DELIVERY,
    MARKET_PAYMENT,
    FOCUS_SPEND,
    FOCUS_SPENT,
    FOCUS_REFUND,
    FOCUS_REFUNDED,
    PROMOTION_SPEND,
    PROMOTION_SPENT,
    RECRUITMENT_SPEND,
    RECRUITMENT_SPENT,
    PRODUCTION_ENTER,
    PRODUCTION_EXIT,
    PRODUCTION_CREDIT,
    PRODUCTION_DELIVERY,
    PRODUCTION_ROCKET,
    CONSTRUCTION_START,
    CONSTRUCTION_LINE,
    CONSTRUCTION_RESULT,
    CONSTRUCTION_END,
    RAIL_PROGRESS,
    BUILDING_SPEND,
    LINKED_COMPLETION,
    BUILDING_RESET,
];

fn code_sites() -> impl Iterator<Item = Rva> {
    CODE.iter()
        .chain(&DELIVERY_RETURNS)
        .chain(&NAVAL_STRIKE_RETURNS)
        .chain(&BUILDING_DAMAGE_RETURNS)
        .chain(&AIR_EQUIPMENT_RETURNS)
        .copied()
}

impl Layout {
    pub fn verify(file: &[u8]) -> Result<Self, &'static str> {
        CodeLayout::verify(file).map(Self)
    }

    pub fn locate(self, base: usize) -> Option<Located> {
        base.checked_add(0x481c530)?;
        super::postern::locate(true);
        Some(Located { base, layout: self.0 })
    }
}

impl Located {
    fn data(site: Rva) -> bool {
        matches!(site.0, 0x43581b0..0x451b9f8 | 0x454c700..0x481c530)
            || [
                WAR_NAME_PREFIX,
                PEACE_TAKE_NAVY_LABEL,
                OCEAN_KEY,
                UNSET_SPYMASTER_DATE,
                DAYLIGHT_SCALE,
                NEXT_UNIT_ID,
                THEATER_GROUP_INDEX,
                MILITARY_DEPLOYMENT_LINE_INDEX,
                MILITARY_DEPLOYMENT_CONVEYOR_INDEX,
                EQUIPMENT_VARIANT_INDEX,
                COUNTRY_LEADER_INDEX,
                MOVE_STRENGTH_THRESHOLD,
                MOVE_ORGANISATION_THRESHOLD,
            ]
            .contains(&site)
    }

    pub fn which(&self, address: usize) -> Option<Rva> {
        let offset = address.checked_sub(self.base)?;
        if Self::data(Rva(offset)) {
            return Some(Rva(offset));
        }
        code_sites().find(|site| self.layout.address(site.0) == offset)
    }

    pub fn at(&self, site: Rva) -> Option<usize> {
        if Self::data(site) {
            return self.base.checked_add(site.0);
        }
        if code_sites().any(|key| key == site) {
            return self.base.checked_add(self.layout.address(site.0));
        }
        None
    }
}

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
pub const HOURLY_AIR_END: Rva = Rva(0x20fa26e);
pub const HOURLY_COMBAT_START: Rva = Rva(0x20fa6f7);
pub const HOURLY_COMBAT_END: Rva = Rva(0x20fa6fc);
pub const COMBAT_TERMINATION_CHECK: Rva = Rva(0x1c19895);
pub const COMBAT_TERMINATION_RESULT: Rva = Rva(0x1c198a5);
pub const COMBAT_TERMINATION_END: Rva = Rva(0x1c198bf);
pub const COMBAT_FINALIZE: Rva = Rva(0x1c1a7a3);
pub const STRIKE_BUILDING_BRANCH: Rva = Rva(0x1b1745c);
pub const STRIKE_NAVAL_BRANCH: Rva = Rva(0x1b1749c);
pub const STRIKE_TARGET_BRANCH: Rva = Rva(0x1b177ee);
pub const STRIKE_END: Rva = Rva(0x1b179bb);
pub const BUILDING_DAMAGE_BEFORE: Rva = Rva(0x886f00);
pub const BUILDING_DAMAGE_AFTER: Rva = Rva(0x886fad);
pub const BUILDING_DAMAGE_RETURNS: [Rva; 5] = [
    Rva(0x1accbb0),
    Rva(0x1b1b78a),
    Rva(0x1bfadf8),
    Rva(0x1bfafcd),
    Rva(0x1bfb04c),
];
pub const FUEL_ROSTER: Rva = Rva(0x2104b72);
pub const FUEL_COUNTRY: Rva = Rva(0x2104ba8);
pub const FUEL_ENTER: Rva = Rva(0x2104bc1);
pub const FUEL_BEGIN: Rva = Rva(0x1cb74ce);
pub const FUEL_DISTRIBUTE: Rva = Rva(0x1cc05b7);
pub const FUEL_SETTLED: Rva = Rva(0x1cb711d);
pub const FUEL_EXIT: Rva = Rva(0x2104c59);
pub const AIR_LOSS_BEFORE: Rva = Rva(0x23f334b);
pub const AIR_LOSS_AFTER: Rva = Rva(0x23f335e);
pub const AIR_LOSS_OWN_RETURN: Rva = Rva(0x23e8933);
pub const AIR_LOSS_CREDIT_RETURN: Rva = Rva(0x23e89a6);
pub const NAVAL_RESULT_SELECT: Rva = Rva(0x1ab558c);
pub const NAVAL_RESULT_FINISH: Rva = Rva(0x1ab5802);
pub const NAVAL_RESULT_RETURN: Rva = Rva(0x1bed3c5);
pub const NAVAL_COMBAT_RETURN: Rva = Rva(0x1c1a7a9);
pub const NAVAL_STRIKE_RETURNS: [Rva; 3] = [Rva(0x1c1cce6), Rva(0x1c1cf18), Rva(0x1c1d182)];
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
    HOURLY_AIR_END,
    HOURLY_COMBAT_START,
    HOURLY_COMBAT_END,
    COMBAT_TERMINATION_CHECK,
    COMBAT_TERMINATION_RESULT,
    COMBAT_TERMINATION_END,
    COMBAT_FINALIZE,
    STRIKE_BUILDING_BRANCH,
    STRIKE_NAVAL_BRANCH,
    STRIKE_TARGET_BRANCH,
    STRIKE_END,
    BUILDING_DAMAGE_BEFORE,
    BUILDING_DAMAGE_AFTER,
    FUEL_ROSTER,
    FUEL_COUNTRY,
    FUEL_ENTER,
    FUEL_BEGIN,
    FUEL_DISTRIBUTE,
    FUEL_SETTLED,
    FUEL_EXIT,
    AIR_LOSS_BEFORE,
    AIR_LOSS_AFTER,
    AIR_LOSS_OWN_RETURN,
    AIR_LOSS_CREDIT_RETURN,
    NAVAL_RESULT_SELECT,
    NAVAL_RESULT_FINISH,
    NAVAL_RESULT_RETURN,
    NAVAL_COMBAT_RETURN,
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

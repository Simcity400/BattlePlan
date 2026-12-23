#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Panel {
    Cost,
    Base,
    Combat,
    Misc,
}

impl Panel {
    pub const ALL: [Panel; 4] = [Panel::Cost, Panel::Base, Panel::Combat, Panel::Misc];

    pub const fn title_key(self) -> &'static str {
        match self {
            Panel::Cost => "DESIGNER_EQUIPMENT_STATS_LABEL",
            Panel::Base => "DESIGNER_BASE_STATS_LABEL",
            Panel::Combat => "DESIGNER_COMBAT_STATS_LABEL",
            Panel::Misc => "FE_MISC_STATS",
        }
    }
}

pub(crate) const PRODUCTION_COST: &str = "STAT_COMMON_BUILD_COST_IC";

struct Panels {
    base: &'static [&'static str],
    combat: &'static [&'static str],
    misc: &'static [&'static str],
}

const TANK: Panels = Panels {
    base: &["STAT_COMMON_MAXIMUM_SPEED", "STAT_COMMON_RELIABILITY", "STAT_COMMON_MAX_STRENGTH", "STAT_ARMY_SUPPLY_CONSUMPTION"],
    combat: &["STAT_ARMY_SOFT_ATTACK", "STAT_ARMY_HARD_ATTACK", "STAT_COMMON_PIERCING", "STAT_ARMY_HARDNESS", "STAT_COMMON_ARMOR", "STAT_ARMY_BREAKTHROUGH", "STAT_ARMY_DEFENSE", "STAT_AIR_ATTACK"],
    misc: &["STAT_ARMY_FUEL_CAPACITY", "STAT_COMMON_FUEL_CONSUMPTION", "STAT_ARMY_SUPRESSION", "STAT_ARMY_RECON", "STAT_ARMY_ENTRENCHMENT"],
};

const PLANE: Panels = Panels {
    base: &["STAT_COMMON_MAXIMUM_SPEED", "STAT_AIR_RANGE", "STAT_ARMY_SUPPLY_CONSUMPTION", "STAT_COMMON_WEIGHT", "STAT_COMMON_THRUST"],
    combat: &["STAT_AIR_DEFENCE", "STAT_AIR_ATTACK", "STAT_AIR_AGILITY", "STAT_AIR_SUPERIORITY", "STAT_AIR_NAVAL_STRIKE_ATTACK", "STAT_AIR_NAVAL_STRIKE_TARGETTING", "STAT_AIR_GROUND_ATTACK", "STAT_AIR_BOMBING"],
    misc: &["STAT_COMMON_RELIABILITY", "STAT_COMMON_FUEL_CONSUMPTION", "STAT_NAVY_SURFACE_DETECTION", "STAT_NAVY_SUB_DETECTION", "STAT_COMMON_NIGHT_PENALTY", "STAT_NAVY_MINES_PLANTING", "STAT_NAVY_MINES_SWEEPING"],
};

const SHIP: Panels = Panels {
    base: &["STAT_NAVY_MAXIMUM_SPEED", "STAT_NAVY_RANGE", "STAT_COMMON_MAX_ORG", "STAT_COMMON_MAX_STRENGTH", "STAT_COMMON_RELIABILITY", "STAT_ARMY_SUPPLY_CONSUMPTION"],
    combat: &["STAT_NAVY_LG_ATTACK", "STAT_NAVY_LG_ARMOR_PIERCING", "STAT_NAVY_HG_ATTACK", "STAT_NAVY_HG_ARMOR_PIERCING", "STAT_NAVY_TORPEDO_ATTACK", "STAT_NAVY_SUB_ATTACK", "STAT_COMMON_ARMOR", "STAT_NAVY_ANTI_AIR_ATTACK"],
    misc: &[
        "STAT_COMMON_FUEL_CONSUMPTION",
        "STAT_NAVY_SURFACE_VISIBILITY",
        "STAT_NAVY_SURFACE_DETECTION",
        "STAT_NAVY_SUB_VISIBILITY",
        "STAT_NAVY_SUB_DETECTION",
        "STAT_NAVY_MINES_PLANTING",
        "STAT_NAVY_MINES_SWEEPING",
        "STAT_NAVY_WEATHER_PENALTY",
        "STAT_NAVY_HIT_PROFILE",
    ],
};

const DESIGNERS: [Panels; 3] = [TANK, PLANE, SHIP];

pub fn equipment_panel(label_key: &str) -> (Panel, usize) {
    if label_key == PRODUCTION_COST {
        return (Panel::Cost, 0);
    }
    let mut order = 0;
    for panel in [Panel::Base, Panel::Combat, Panel::Misc] {
        for designer in &DESIGNERS {
            let listed = match panel {
                Panel::Base => designer.base,
                Panel::Combat => designer.combat,
                Panel::Cost | Panel::Misc => designer.misc,
            };
            for &key in listed {
                if key == label_key {
                    return (panel, order);
                }
                order += 1;
            }
        }
    }
    (Panel::Misc, order)
}

pub fn percent(keyword: &str) -> bool {
    keyword.ends_with("_factor") || matches!(keyword, "reliability" | "hardness" | "night_penalty")
}

pub fn division_percent(key: &str) -> bool {
    DIVISION.iter().any(|line| line.key == key && line.percent)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivisionSource {
    Listed,
    Headline,
    Production,
    Manpower,
    Training,
    Width,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DivisionStat {
    pub key: &'static str,
    pub label_key: &'static str,
    pub panel: Panel,
    pub source: DivisionSource,
    pub percent: bool,
}

impl DivisionStat {
    pub const fn listed(&self) -> bool {
        !matches!(self.source, DivisionSource::Headline | DivisionSource::Production)
    }

    pub const fn designer(&self) -> bool {
        matches!(self.source, DivisionSource::Listed | DivisionSource::Headline | DivisionSource::Production)
    }
}

const fn stat(key: &'static str, label_key: &'static str, panel: Panel, percent: bool) -> DivisionStat {
    DivisionStat { key, label_key, panel, source: DivisionSource::Listed, percent }
}

const fn own(key: &'static str, label_key: &'static str, panel: Panel, source: DivisionSource) -> DivisionStat {
    DivisionStat { key, label_key, panel, source, percent: false }
}

pub const DIVISION: [DivisionStat; 29] = [
    stat("speed", "STAT_COMMON_MAXIMUM_SPEED", Panel::Base, false),
    stat("hp", "STAT_COMMON_MAX_STRENGTH", Panel::Base, false),
    stat("organisation", "STAT_COMMON_MAX_ORG", Panel::Base, false),
    stat("recovery-rate", "STAT_ARMY_DEFAULT_MORALE", Panel::Base, false),
    stat("reconnaissance", "STAT_ARMY_RECON", Panel::Base, false),
    stat("suppression", "STAT_ARMY_SUPRESSION", Panel::Base, false),
    stat("weight", "STAT_COMMON_WEIGHT", Panel::Base, false),
    stat("supply-use", "STAT_ARMY_SUPPLY_CONSUMPTION", Panel::Base, false),
    stat("reliability", "STAT_COMMON_RELIABILITY", Panel::Base, true),
    stat("reliability-factor", "STAT_COMMON_RELIABILITY_FACTOR", Panel::Base, true),
    stat("trickleback", "STAT_ARMY_CASUALTY_TRICKLEBACK", Panel::Base, true),
    stat("experience-loss", "STAT_ARMY_EXPERIENCE_LOSS_FACTOR", Panel::Base, true),
    DivisionStat { key: "hardness", label_key: "STAT_ARMY_HARDNESS", panel: Panel::Combat, source: DivisionSource::Headline, percent: true },
    stat("soft-attack", "STAT_ARMY_SOFT_ATTACK", Panel::Combat, false),
    stat("hard-attack", "STAT_ARMY_HARD_ATTACK", Panel::Combat, false),
    stat("air-attack", "STAT_AIR_ATTACK", Panel::Combat, false),
    stat("defense", "STAT_ARMY_DEFENSE", Panel::Combat, false),
    stat("breakthrough", "STAT_ARMY_BREAKTHROUGH", Panel::Combat, false),
    stat("armor", "STAT_COMMON_ARMOR", Panel::Combat, false),
    stat("piercing", "STAT_COMMON_PIERCING", Panel::Combat, false),
    stat("initiative", "STAT_ARMY_INITIATIVE", Panel::Combat, true),
    stat("entrenchment", "STAT_ARMY_ENTRENCHMENT", Panel::Combat, false),
    stat("equipment-capture", "STAT_ARMY_EQUIPMENT_CAPTURE_FACTOR", Panel::Combat, true),
    own("width", "DESIGNER_COMBATWIDTH", Panel::Combat, DivisionSource::Width),
    own("production-cost", PRODUCTION_COST, Panel::Cost, DivisionSource::Production),
    own("manpower", "DESIGNER_MANPOWER", Panel::Cost, DivisionSource::Manpower),
    own("training-time", "DESIGNER_TRAINING_TIME", Panel::Cost, DivisionSource::Training),
    stat("fuel-capacity", "STAT_ARMY_FUEL_CAPACITY", Panel::Cost, false),
    stat("fuel-usage", "STAT_COMMON_FUEL_CONSUMPTION", Panel::Cost, false),
];

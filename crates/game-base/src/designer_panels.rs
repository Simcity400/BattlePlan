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

pub const PRODUCTION_COST: &str = "STAT_COMMON_BUILD_COST_IC";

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
    matches!(key, "reliability" | "hardness")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DivisionSource {
    Designer,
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
}

const fn stat(key: &'static str, label_key: &'static str, panel: Panel) -> DivisionStat {
    DivisionStat { key, label_key, panel, source: DivisionSource::Designer }
}

pub const DIVISION: [DivisionStat; 18] = [
    stat("production-cost", PRODUCTION_COST, Panel::Cost),
    stat("hp", "STAT_COMMON_MAX_STRENGTH", Panel::Base),
    stat("organisation", "STAT_COMMON_MAX_ORG", Panel::Base),
    stat("reconnaissance", "STAT_ARMY_RECON", Panel::Base),
    stat("speed", "STAT_COMMON_MAXIMUM_SPEED", Panel::Base),
    stat("reliability", "STAT_COMMON_RELIABILITY", Panel::Base),
    stat("weight", "STAT_COMMON_WEIGHT", Panel::Base),
    stat("fuel-usage", "STAT_ARMY_FUEL_CONSUMPTION", Panel::Base),
    DivisionStat { key: "manpower", label_key: "DESIGNER_MANPOWER", panel: Panel::Base, source: DivisionSource::Manpower },
    DivisionStat { key: "training-time", label_key: "DESIGNER_TRAINING_TIME", panel: Panel::Base, source: DivisionSource::Training },
    stat("soft-attack", "STAT_ARMY_SOFT_ATTACK", Panel::Combat),
    stat("hard-attack", "STAT_ARMY_HARD_ATTACK", Panel::Combat),
    stat("defense", "STAT_ARMY_DEFENSE", Panel::Combat),
    stat("breakthrough", "STAT_ARMY_BREAKTHROUGH", Panel::Combat),
    stat("armor", "STAT_COMMON_ARMOR", Panel::Combat),
    stat("piercing", "STAT_COMMON_PIERCING", Panel::Combat),
    stat("hardness", "STAT_ARMY_HARDNESS", Panel::Combat),
    DivisionStat { key: "width", label_key: "DESIGNER_COMBATWIDTH", panel: Panel::Combat, source: DivisionSource::Width },
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stat_takes_the_first_designer_panel_that_lists_it_and_others_fall_to_misc() {
        assert_eq!(equipment_panel(PRODUCTION_COST).0, Panel::Cost);
        assert_eq!(equipment_panel("STAT_COMMON_RELIABILITY").0, Panel::Base, "the tank designer lists reliability under base stats before the plane designer's misc");
        assert_eq!(equipment_panel("STAT_NAVY_LG_ATTACK").0, Panel::Combat);
        assert_eq!(equipment_panel("STAT_COMMON_FUEL_CONSUMPTION").0, Panel::Misc);
        assert_eq!(equipment_panel("STAT_UNLISTED").0, Panel::Misc, "a stat no designer panel lists sits under misc");
        assert!(equipment_panel("STAT_COMMON_MAXIMUM_SPEED").1 < equipment_panel("STAT_AIR_RANGE").1, "order follows the designers' own lists");
    }
}

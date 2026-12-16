use super::division::{Defines, Equipment, STATS, Unit, division, stat};
use super::pick::{Candidate, pick};
use replay_data::rows::{ArchetypeWeight, LocalSubunitRequirement, SubunitDesign, UnitBonusGrant, UnitBonusStat};

const INFANTRY_EQUIPMENT: u32 = 0x100;
const SUPPORT_EQUIPMENT: u32 = 0x101;
const TRUCK: u32 = 0x102;
const TANK: u32 = 0x103;
const INFANTRY: u32 = 0x200;
const SUPPORT_CATEGORY: u32 = 0x201;
const DEFENSE: usize = 0x01;
const SOFT_ATTACK: usize = 0x04;

const DEFINES: Defines = Defines {
    armor_vs_average: 30_000,
    pen_vs_average: 45_000,
    fuel_capacity_default_hours: 2_400_000,
    army_fuel_cost_mult: 100_000,
    slowest_speed: 0,
    max_casualty_trickleback: 75_000,
};

fn stats(values: &[(usize, i64)]) -> [i64; STATS] {
    let mut stats = [0; STATS];
    for &(index, value) in values {
        stats[index] = value;
    }
    stats
}

fn design(own: &[(usize, i64)], requirements: &[(u32, i64)], categories: &[u32]) -> SubunitDesign {
    SubunitDesign {
        stats: stats(own).to_vec(),
        affects_speed: 1,
        requirements: requirements.iter().map(|&(archetype_token, amount_raw)| LocalSubunitRequirement { archetype_token, amount_raw }).collect(),
        fill_weights: requirements.iter().map(|&(archetype_token, _)| ArchetypeWeight { archetype_token, weight_raw: 100_000 }).collect(),
        categories: categories.to_vec(),
        ..SubunitDesign::default()
    }
}

fn line(design: &SubunitDesign, count: i32) -> Unit<'_> {
    Unit { design, count, support_group: false, support: false }
}

fn support(design: &SubunitDesign) -> Unit<'_> {
    Unit { design, count: 1, support_group: true, support: true }
}

#[test]
fn line_battalions_sum_attacks_average_organisation_and_support_multipliers_reach_their_category() {
    let rifle = stats(&[(DEFENSE, 2_000_000), (SOFT_ATTACK, 300_000), (stat::MAXIMUM_SPEED, 400_000), (stat::RELIABILITY, 90_000), (stat::BUILD_COST_IC, 50_000)]);
    let kit = stats(&[(DEFENSE, 500_000), (stat::HARDNESS, 50_000), (stat::BUILD_COST_IC, 40_000)]);
    let mut infantry = design(&[(stat::MAXIMUM_ORGANISATION, 6_000_000)], &[(INFANTRY_EQUIPMENT, 10_000_000)], &[INFANTRY]);
    infantry.combat_width = 200_000;
    let mut engineers = design(&[(stat::MAXIMUM_ORGANISATION, 2_000_000)], &[(SUPPORT_EQUIPMENT, 1_000_000)], &[SUPPORT_CATEGORY]);
    engineers.affects_speed = 0;
    engineers.battalion_mults = vec![
        UnitBonusGrant { category_token: INFANTRY, add: 1, display_as_percentage: 0, stats: vec![UnitBonusStat { selector: stat::MAXIMUM_ORGANISATION as u32, value_raw: 500_000 }] },
        UnitBonusGrant { category_token: INFANTRY, add: 0, display_as_percentage: 1, stats: vec![UnitBonusStat { selector: DEFENSE as u32, value_raw: 10_000 }] },
        UnitBonusGrant { category_token: 0x2ff, add: 0, display_as_percentage: 1, stats: vec![UnitBonusStat { selector: DEFENSE as u32, value_raw: 900_000 }] },
    ];
    let equipment = |archetype| match archetype {
        INFANTRY_EQUIPMENT => Some(Equipment { stats: &rifle, archetype }),
        SUPPORT_EQUIPMENT => Some(Equipment { stats: &kit, archetype }),
        _ => None,
    };
    let result = division(&[line(&infantry, 3), support(&engineers)], equipment, &DEFINES).unwrap();
    assert_eq!(result.stats[DEFENSE], 6_600_000 + 500_000);
    assert_eq!(result.stats[SOFT_ATTACK], 900_000);
    assert_eq!(result.stats[stat::MAXIMUM_ORGANISATION], 5_375_000);
    assert_eq!(result.stats[stat::MAXIMUM_SPEED], 400_000);
    assert_eq!(result.stats[stat::RELIABILITY], 67_500);
    assert_eq!(result.stats[stat::HARDNESS], 0);
    assert_eq!(result.stats[stat::BUILD_COST_IC], 15_000_000 + 400_000);
    assert_eq!(result.combat_width, 600_000);
}

#[test]
fn transport_sets_speed_armor_weighs_the_strongest_and_hardness_skips_support() {
    let rifle = stats(&[(stat::MAXIMUM_SPEED, 400_000)]);
    let truck = stats(&[(stat::MAXIMUM_SPEED, 1_200_000), (stat::FUEL_CONSUMPTION, 100_000)]);
    let tank = stats(&[(stat::MAXIMUM_SPEED, 800_000), (stat::ARMOR, 4_000_000), (stat::HARDNESS, 90_000)]);
    let kit = stats(&[(stat::HARDNESS, 50_000)]);
    let mut motorized = design(&[], &[(INFANTRY_EQUIPMENT, 10_000_000), (TRUCK, 5_000_000)], &[INFANTRY]);
    motorized.transport = TRUCK;
    motorized.fuel_factor = 50_000;
    let armour = design(&[], &[(TANK, 5_000_000)], &[]);
    let mut company = design(&[], &[(SUPPORT_EQUIPMENT, 1_000_000)], &[SUPPORT_CATEGORY]);
    company.affects_speed = 0;
    let equipment = |archetype| {
        let stats = match archetype {
            INFANTRY_EQUIPMENT => &rifle,
            TRUCK => &truck,
            TANK => &tank,
            SUPPORT_EQUIPMENT => &kit,
            _ => return None,
        };
        Some(Equipment { stats, archetype })
    };
    let result = division(&[line(&motorized, 2), line(&armour, 1), support(&company)], equipment, &DEFINES).unwrap();
    assert_eq!(result.stats[stat::MAXIMUM_SPEED], 800_000);
    assert_eq!(result.stats[stat::FUEL_CONSUMPTION], 100_000);
    assert_eq!(result.stats[stat::FUEL_CAPACITY], 2_400_000);
    assert_eq!(result.stats[stat::HARDNESS], 30_000);
    assert_eq!(result.stats[stat::ARMOR], 1_200_000 + 700_000);
}

#[test]
fn equipment_without_a_usable_design_empties_its_sub_units_filled_stats_and_drops_speed_to_the_slowest() {
    let rifle = stats(&[(SOFT_ATTACK, 300_000), (stat::MAXIMUM_SPEED, 400_000), (stat::BUILD_COST_IC, 50_000)]);
    let mut infantry = design(&[], &[(INFANTRY_EQUIPMENT, 10_000_000)], &[INFANTRY]);
    infantry.essentials = vec![INFANTRY_EQUIPMENT];
    let mut heavy = design(&[(stat::MAXIMUM_ORGANISATION, 3_000_000), (0x3d, 200_000)], &[(TANK, 5_000_000)], &[]);
    heavy.essentials = vec![TANK];
    heavy.fill_weights[0].weight_raw = 200_000;
    let equipment = |archetype| (archetype == INFANTRY_EQUIPMENT).then_some(Equipment { stats: &rifle, archetype });
    let defines = Defines { slowest_speed: 150_000, ..DEFINES };
    let result = division(&[line(&infantry, 2), line(&heavy, 1)], equipment, &defines).unwrap();
    assert_eq!(result.stats[SOFT_ATTACK], 600_000, "the fully equipped battalions keep their equipment");
    assert_eq!(result.stats[0x3d], 0, "a sub-unit with none of its essential equipment adds none of its filled stats");
    assert_eq!(result.stats[stat::MAXIMUM_ORGANISATION], 1_000_000, "organisation still counts every battalion");
    assert_eq!(result.stats[stat::MAXIMUM_SPEED], 150_000, "its zero speed drops the division to the slowest-speed define");
    assert_eq!(result.stats[stat::BUILD_COST_IC], 10_000_000, "missing equipment costs nothing");
}

#[test]
fn strength_factor_applies_before_counting_battalions_without_moving_speed_or_cost() {
    let mut infantry = design(&[(0x3d, 1_500_001)], &[(INFANTRY_EQUIPMENT, 100_000)], &[INFANTRY]);
    infantry.stats.truncate(78);
    let kit = stats(&[(0x3d, 200_000), (stat::MAXIMUM_SPEED, 400_000), (stat::BUILD_COST_IC, 50_000)]);
    let equipped = |archetype| Some(Equipment { stats: &kit, archetype });
    let old = division(&[line(&infantry, 2)], equipped, &DEFINES).unwrap();
    assert_eq!(old.stats[0x3d], 3_000_002 + 6_400_004);
    infantry.stats.push(5_000);
    let updated = division(&[line(&infantry, 2)], equipped, &DEFINES).unwrap();
    assert_eq!(updated.stats[0x3d], 3_150_002 + 6_720_004);
    assert_eq!(updated.stats[stat::MAXIMUM_SPEED], old.stats[stat::MAXIMUM_SPEED]);
    assert_eq!(updated.stats[stat::BUILD_COST_IC], old.stats[stat::BUILD_COST_IC]);
}

#[test]
fn the_newest_type_then_upgrades_then_own_newest_design_is_picked() {
    let candidate = |id: u64, creator, depth, upgrade_rank| Candidate { variant: (id << 32) | 70, creator, depth, upgrade_rank, plane: false, valid: true };
    let canonical = |tag: u32| tag;
    let (old, deeper_foreign) = (candidate(5, 1, 1, 0), candidate(3, 2, 2, 0));
    assert_eq!(pick(1, &[&old, &deeper_foreign], &[], &canonical), Some(&deeper_foreign));
    let (plain, upgraded) = (candidate(9, 1, 2, 0), candidate(4, 1, 2, 2));
    assert_eq!(pick(1, &[&plain, &upgraded], &[], &canonical), Some(&upgraded));
    let (foreign, own_older, own_newer) = (candidate(20, 2, 2, 0), candidate(7, 1, 2, 0), candidate(9, 1, 2, 0));
    assert_eq!(pick(1, &[&foreign, &own_older, &own_newer], &[], &canonical), Some(&own_newer));
    assert_eq!(pick(1, &[&foreign, &own_older, &own_newer], &[own_newer.variant], &canonical), Some(&own_older));
    let invalid = Candidate { valid: false, ..own_newer };
    assert_eq!(pick(1, &[&invalid, &own_older], &[], &canonical), Some(&own_older));
    assert_eq!(
        super::pick::best(1, &[&own_older, &invalid], &canonical),
        Some(&invalid),
        "the cost estimate's best design is ordered as the pick is, with neither module validation nor the template's exclusions"
    );
    assert_eq!(super::pick::best(1, &[], &canonical), None, "a type the owner has no best design of adds nothing to the estimate");
    use super::pick::{Preference, preferred};
    let preference = |id: u64, depth, level, organisation| Preference { variant: (id << 32) | 70, depth, level, organisation };
    let (shallow, deep) = (preference(9, 1, 5, 4), preference(2, 2, 0, 0));
    assert_eq!(preferred(&[&deep, &shallow]), Some(&shallow), "the designer's lower estimate takes the lowest-ranked design: the shallower type first");
    let (plain, upgraded) = (preference(9, 2, 0, 4), preference(4, 2, 2, 0));
    assert_eq!(preferred(&[&upgraded, &plain]), Some(&plain), "then the lower level");
    let (unmarked, marked) = (preference(9, 2, 0, 0), preference(4, 2, 0, 3));
    assert_eq!(preferred(&[&marked, &unmarked]), Some(&unmarked), "then the lower design company marker");
    let (older, newer) = (preference(4, 2, 0, 0), preference(9, 2, 0, 0));
    assert_eq!((preferred(&[&newer, &older]), preferred(&[&older, &newer])), (Some(&older), Some(&older)), "then the lower id, whatever the roster's order");
    assert_eq!(preferred(&[]), None, "a type the owner has no design of adds nothing to the lower estimate");
    assert_eq!(Preference::level(true, 2, 5, 7, 1), 2, "a plane's level is its version");
    assert_eq!(Preference::level(false, 2, 5, 7, 1), 13, "any other design's is its upgrade levels plus its module priorities plus its module count");
}

#[test]
fn a_local_sub_unit_reads_a_figure_only_when_its_composition_country_alone_holds_that_clone() {
    use super::clones::Holders;
    use replay_data::rows::SubunitDesignRow;
    const INFANTRY: u32 = 7;
    const ARTILLERY: u32 = 8;
    const ENGINEER: u32 = 9;
    let (own, other) = (200, 201);
    let holders = Holders::of([
        (SubunitDesignRow::GLOBAL, INFANTRY),
        (own, INFANTRY),
        (own, ARTILLERY),
        (other, ARTILLERY),
        (other, ENGINEER),
    ]);
    assert!(holders.attributed(own, INFANTRY), "no other country holds a clone, so the template's pointer is its own country's");
    assert!(!holders.attributed(own, ARTILLERY), "another country also holds a clone, and the recording cannot tell which one the template points at");
    assert!(!holders.attributed(own, ENGINEER), "only another country holds a clone, so the template points at a clone that is not its own");
    assert!(!holders.attributed(own, 10), "no country holds a clone");
}

use replay_data::rows::{SubunitDesign, VariantStatsRow};

pub const STATS: usize = VariantStatsRow::MAX_STAT_COUNT;
const SCALE: i64 = 100_000;
const UNREPRESENTABLE: i64 = 0xffff_ffff;

pub mod stat {
    pub const HARDNESS: usize = 0x03;
    pub const CASUALTY_TRICKLEBACK: usize = 0x09;
    pub(crate) const SUPPLY_CONSUMPTION_FACTOR: usize = 0x0a;
    pub const SUPPLY_CONSUMPTION: usize = 0x0b;
    pub(crate) const SUPPRESSION: usize = 0x0c;
    pub(crate) const SUPPRESSION_FACTOR: usize = 0x0d;
    pub const FUEL_CAPACITY: usize = 0x10;
    pub const MAXIMUM_ORGANISATION: usize = 0x3c;
    pub const MAX_STRENGTH: usize = 0x3d;
    pub const MAXIMUM_SPEED: usize = 0x3e;
    pub(crate) const ARMOR: usize = 0x3f;
    pub const PIERCING: usize = 0x40;
    pub const RELIABILITY: usize = 0x41;
    pub const FUEL_CONSUMPTION: usize = 0x45;
    pub(crate) const FUEL_CONSUMPTION_FACTOR: usize = 0x46;
    pub const BUILD_COST_IC: usize = 0x4d;
    pub const MAX_STRENGTH_FACTOR: usize = super::VariantStatsRow::BASE_STAT_COUNT;
}

const SUMMED_BY_COUNT: [usize; 2] = [0x00, stat::MAXIMUM_ORGANISATION];
const SUMMED_BY_FILLED_COUNT: [usize; 29] = [
    0x06, 0x07, 0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x0e, 0x0f, 0x23, 0x24, 0x2b, 0x25, 0x26, 0x27, 0x28, 0x29, 0x2a, 0x38, 0x39, 0x3a, 0x3b,
    stat::MAX_STRENGTH, 0x41, 0x42, 0x43, 0x4a, 0x4b,
];
const SUMMED_ONCE: [usize; 3] = [0x10, stat::FUEL_CONSUMPTION, stat::FUEL_CONSUMPTION_FACTOR];
const AVERAGED_OVER_ALL: [usize; 12] = [stat::MAXIMUM_ORGANISATION, 0x00, stat::ARMOR, stat::PIERCING, 0x22, 0x13, 0x14, 0x15, 0x16, 0x2b, 0x2c, 0x2d];
const AVERAGED_OVER_LINE: [usize; 3] = [stat::HARDNESS, 0x4a, 0x4b];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Defines {
    pub armor_vs_average: i64,
    pub pen_vs_average: i64,
    pub fuel_capacity_default_hours: i64,
    pub army_fuel_cost_mult: i64,
    pub slowest_speed: i64,
    pub max_casualty_trickleback: i64,
}

pub struct Unit<'a> {
    pub design: &'a SubunitDesign,
    pub count: i32,
    pub support_group: bool,
    pub support: bool,
}

pub struct Equipment<'a> {
    pub stats: &'a [i64; STATS],
    pub archetype: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Division {
    pub stats: [i64; STATS],
    pub combat_width: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoFillWeight(pub u32);

struct Pool<'w> {
    needs: std::collections::HashMap<u32, i64>,
    weights: std::collections::HashMap<u32, i64>,
    present: &'w dyn Fn(u32) -> bool,
}

impl Pool<'_> {
    fn need(&self, archetype: u32) -> i64 {
        self.needs.get(&archetype).copied().unwrap_or(0)
    }

    fn fill(&self, archetypes: impl Iterator<Item = u32>) -> Result<i64, NoFillWeight> {
        let (mut held, mut wanted) = (0_i64, 0_i64);
        for archetype in archetypes {
            let weight = *self.weights.get(&archetype).ok_or(NoFillWeight(archetype))?;
            let need = self.need(archetype);
            let quantity = if (self.present)(archetype) { need } else { 0 };
            held = held.wrapping_add(scaled(weight, quantity));
            wanted = wanted.wrapping_add(scaled(weight, need));
        }
        Ok(if wanted < 1 { SCALE } else { ratio(held, wanted) }.min(SCALE))
    }
}

fn scaled(value: i64, factor: i64) -> i64 {
    value.wrapping_mul(factor).wrapping_div(SCALE)
}

fn representable(value: i64) -> bool {
    (value.wrapping_add(0x7fff_ffff_ffff_fffe) as u64) < 0xffff_ffff_ffff_fffd
}

fn ratio(value: i64, denominator: i64) -> i64 {
    if denominator == 0 || !representable(value) {
        UNREPRESENTABLE
    } else {
        value.wrapping_mul(SCALE).wrapping_div(denominator)
    }
}

struct Modifier {
    stat: usize,
    value: i64,
    add: bool,
}

fn multiply(stats: &mut [i64; STATS], modifiers: &[Modifier]) {
    let mut factors = [SCALE; STATS];
    for modifier in modifiers.iter().filter(|modifier| !modifier.add) {
        factors[modifier.stat] = factors[modifier.stat].wrapping_add(modifier.value);
    }
    for (value, factor) in stats.iter_mut().zip(factors) {
        *value = scaled(factor, *value);
    }
}

fn add_equipment(unit: &mut [i64; STATS], design: &SubunitDesign, equipment: &Equipment<'_>, amount: i64, support: bool) {
    let takes_speed = design.transport == 0 || design.transport == equipment.archetype;
    let requirements = design.requirements.len() as i64;
    for (index, (&value, multiplier)) in equipment.stats[..stat::MAX_STRENGTH_FACTOR].iter().zip(&design.stats).enumerate() {
        if value == 0 || (index == stat::MAXIMUM_SPEED && !takes_speed) || (index == stat::HARDNESS && support) {
            continue;
        }
        let mut factor = scaled(multiplier.wrapping_add(SCALE), amount);
        if index == stat::MAX_STRENGTH && let Some(bonus) = design.stats.get(stat::MAX_STRENGTH_FACTOR) {
            factor = scaled(factor, bonus.wrapping_add(SCALE));
        }
        if index == stat::FUEL_CONSUMPTION {
            factor = scaled(factor, design.fuel_factor);
        } else if index != stat::FUEL_CAPACITY {
            factor = scaled(factor, SCALE);
            if index == stat::RELIABILITY {
                factor = ratio(factor, requirements.wrapping_mul(SCALE));
            }
        }
        unit[index] = unit[index].wrapping_add(scaled(factor, value));
    }
}

fn add_definition(division: &mut [i64; STATS], width: &mut i64, design: &SubunitDesign, filled: i64, count: i64, modifiers: &[Modifier], defines: &Defines) {
    let mut own = [0_i64; STATS];
    own[..design.stats.len()].copy_from_slice(&design.stats);
    for modifier in modifiers.iter().filter(|modifier| modifier.add) {
        own[modifier.stat] = own[modifier.stat].wrapping_add(modifier.value);
    }
    multiply(&mut own, modifiers);
    if design.stats.len() > stat::MAX_STRENGTH_FACTOR {
        own[stat::MAX_STRENGTH] = scaled(own[stat::MAX_STRENGTH], own[stat::MAX_STRENGTH_FACTOR].wrapping_add(SCALE));
    }
    for index in SUMMED_BY_COUNT {
        division[index] = division[index].wrapping_add(scaled(count, own[index]));
    }
    for index in SUMMED_BY_FILLED_COUNT {
        division[index] = division[index].wrapping_add(scaled(filled, own[index]));
    }
    for index in SUMMED_ONCE {
        division[index] = division[index].wrapping_add(own[index]);
    }
    *width = width.wrapping_add(scaled(count, design.combat_width));
    division[stat::BUILD_COST_IC] = division[stat::BUILD_COST_IC].max(10_000);
    division[stat::RELIABILITY] = division[stat::RELIABILITY].max(0);
    division[stat::SUPPLY_CONSUMPTION] = division[stat::SUPPLY_CONSUMPTION].max(0);
    division[stat::CASUALTY_TRICKLEBACK] = division[stat::CASUALTY_TRICKLEBACK].min(defines.max_casualty_trickleback);
}

fn average(division: &mut [i64; STATS], total: i64, support: i64) {
    let line = total.wrapping_sub(support);
    for index in AVERAGED_OVER_ALL.into_iter().chain([stat::RELIABILITY]) {
        division[index] = if total == 0 { UNREPRESENTABLE } else { ratio(division[index], total) };
    }
    if line != 0 {
        for index in AVERAGED_OVER_LINE {
            division[index] = ratio(division[index], line);
        }
    }
}

pub fn division<'a>(units: &[Unit<'_>], equipment: impl Fn(u32) -> Option<Equipment<'a>>, defines: &Defines) -> Result<Division, NoFillWeight> {
    let mut stats = [0_i64; STATS];
    let mut width = 0_i64;
    if units.is_empty() {
        return Ok(Division { stats, combat_width: width });
    }
    let present = |archetype: u32| equipment(archetype).is_some();
    let mut pool = Pool { needs: std::collections::HashMap::new(), weights: std::collections::HashMap::new(), present: &present };
    for unit in units {
        for need in &unit.design.requirements {
            let total = pool.needs.entry(need.archetype_token).or_default();
            *total = total.wrapping_add(need.amount_raw.wrapping_mul(i64::from(unit.count)));
        }
        for weight in &unit.design.fill_weights {
            pool.weights.insert(weight.archetype_token, weight.weight_raw);
        }
    }
    let mut giving = Vec::with_capacity(units.len());
    for unit in units {
        let gives = unit.support_group && !unit.design.battalion_mults.is_empty();
        giving.push(if gives { pool.fill(unit.design.requirements.iter().map(|need| need.archetype_token))? } else { SCALE });
    }
    let (mut total, mut support) = (0_i64, 0_i64);
    let (mut build_cost, mut speed, mut strongest_armor, mut strongest_piercing) = (0_i64, 0_i64, 0_i64, 0_i64);
    for unit in units {
        let design = unit.design;
        let count = i64::from(unit.count).wrapping_mul(SCALE);
        let before = stats[stat::MAXIMUM_SPEED];
        let essential = if design.essentials.is_empty() { SCALE } else { pool.fill(design.essentials.iter().copied())? };
        let mut own = [0_i64; STATS];
        for need in &design.requirements {
            let Some(picked) = equipment(need.archetype_token) else {
                continue;
            };
            let total_need = pool.need(need.archetype_token);
            let share = scaled(ratio(total_need, total_need), essential).min(SCALE);
            add_equipment(&mut own, design, &picked, scaled(count, share), unit.support);
            build_cost = build_cost.wrapping_add(scaled(scaled(need.amount_raw, picked.stats[stat::BUILD_COST_IC]), count));
        }
        own[stat::MAXIMUM_SPEED] = ratio(own[stat::MAXIMUM_SPEED], count);
        strongest_armor = strongest_armor.max(ratio(own[stat::ARMOR], count));
        strongest_piercing = strongest_piercing.max(ratio(own[stat::PIERCING], count));
        let modifiers: Vec<Modifier> = units
            .iter()
            .zip(&giving)
            .filter(|(giver, _)| giver.support_group)
            .flat_map(|(giver, &fill)| giver.design.battalion_mults.iter().map(move |mult| (mult, fill)))
            .filter(|(mult, _)| design.categories.contains(&mult.category_token))
            .flat_map(|(mult, fill)| mult.stats.iter().map(move |entry| Modifier { stat: entry.selector as usize, value: scaled(entry.value_raw, fill), add: mult.add != 0 }))
            .collect();
        let mut carried = own;
        multiply(&mut carried, &modifiers);
        for (total, value) in stats.iter_mut().zip(carried) {
            *total = total.wrapping_add(value);
        }
        add_definition(&mut stats, &mut width, design, scaled(essential.min(SCALE), count), count, &modifiers, defines);
        if unit.support {
            support = support.wrapping_add(i64::from(unit.count));
        }
        total = total.wrapping_add(i64::from(unit.count));
        let own_speed = stats[stat::MAXIMUM_SPEED].wrapping_sub(speed);
        let mut next = before;
        if design.affects_speed != 0 {
            next = own_speed;
            if before <= own_speed && before != 0 {
                next = before;
            }
        }
        speed = next.max(defines.slowest_speed);
        stats[stat::MAXIMUM_SPEED] = speed;
    }
    stats[stat::SUPPRESSION] = scaled(stats[stat::SUPPRESSION_FACTOR].wrapping_add(SCALE), stats[stat::SUPPRESSION]);
    stats[stat::SUPPLY_CONSUMPTION] = scaled(stats[stat::SUPPLY_CONSUMPTION_FACTOR].wrapping_add(SCALE), stats[stat::SUPPLY_CONSUMPTION]);
    let fuel = stats[stat::FUEL_CONSUMPTION];
    stats[stat::FUEL_CONSUMPTION] = scaled(fuel, stats[stat::FUEL_CONSUMPTION_FACTOR].wrapping_add(SCALE).max(0));
    average(&mut stats, total.wrapping_mul(SCALE), support.wrapping_mul(SCALE));
    stats[stat::BUILD_COST_IC] = build_cost;
    stats[stat::ARMOR] = scaled(strongest_armor, defines.armor_vs_average).wrapping_add(scaled(SCALE - defines.armor_vs_average, stats[stat::ARMOR]));
    stats[stat::PIERCING] = scaled(strongest_piercing, defines.pen_vs_average).wrapping_add(scaled(SCALE - defines.pen_vs_average, stats[stat::PIERCING]));
    if fuel > 0 {
        stats[stat::FUEL_CAPACITY] = scaled(scaled(fuel, defines.fuel_capacity_default_hours).wrapping_add(stats[stat::FUEL_CAPACITY]), defines.army_fuel_cost_mult);
    }
    Ok(Division { stats, combat_width: width })
}

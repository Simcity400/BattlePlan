pub const SCALE: i64 = 100_000;

pub const SUPPLY_CONSUMPTION: usize = 0x0b;
pub const MAX_STRENGTH: usize = 0x3d;
pub const MAX_STRENGTH_FACTOR: usize = 78;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModuleNeed {
    pub group: u32,
    pub token: u32,
    pub amount: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct Candidate<'a> {
    pub ordinal: u32,
    pub unlocked: bool,
    pub needs: &'a [(u32, i64)],
    pub types: u64,
    pub module_needs: &'a [ModuleNeed],
}

#[derive(Clone, Copy)]
pub struct Design<'a> {
    pub archetype: u32,
    pub categories: u64,
    pub fitted: &'a dyn Fn(u32) -> i32,
}

impl Candidate<'_> {
    pub fn takes(&self, design: &Design<'_>) -> bool {
        let positive = self.needs.iter().filter(|(_, amount)| *amount > 0).count();
        let archetype = self.needs.iter().find(|(token, _)| *token == design.archetype).map_or(0, |(_, amount)| *amount);
        self.unlocked
            && positive == 1
            && archetype > 0
            && self.types & design.categories != 0
            && self.module_needs_met(design)
    }

    fn module_needs_met(&self, design: &Design<'_>) -> bool {
        let mut groups = self.module_needs.iter().map(|need| need.group).collect::<Vec<_>>();
        groups.dedup();
        groups.into_iter().all(|group| {
            self.module_needs
                .iter()
                .filter(|need| need.group == group)
                .any(|need| (design.fitted)(need.token) >= need.amount)
        })
    }
}

pub fn designer_subunit(candidates: &[Candidate<'_>], design: &Design<'_>) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| candidate.takes(design))
        .min_by_key(|(_, candidate)| candidate.ordinal)
        .map(|(at, _)| at)
}

fn scaled(value: i64, factor: i64) -> i64 {
    value.wrapping_mul(factor).wrapping_div(SCALE)
}

const HARDNESS: usize = 3;
const FUEL_CONSUMPTION: usize = 69;

#[derive(Clone, Copy, Debug)]
pub struct Subunit<'a> {
    pub stats: &'a [i64],
    pub support: bool,
    pub fuel_factor: i64,
}

fn adds_own(index: usize) -> bool {
    matches!(index, 0 | 6..=16 | 35..=43 | 56..=61 | 65..=67 | 69 | 70 | 74 | 75)
}

pub fn shown_stat(subunit: &[i64], index: usize, equipment: i64) -> i64 {
    designer_stat(Subunit { stats: subunit, support: false, fuel_factor: SCALE }, index, equipment)
}

pub fn designer_stat(subunit: Subunit<'_>, index: usize, equipment: i64) -> i64 {
    let own = subunit.stats.get(index).copied().unwrap_or(0);
    let factor = subunit.stats.get(MAX_STRENGTH_FACTOR).filter(|_| index == MAX_STRENGTH).map_or(SCALE, |bonus| bonus.wrapping_add(SCALE));
    let mut multiplier = scaled(own.wrapping_add(SCALE), SCALE);
    if index == FUEL_CONSUMPTION {
        multiplier = scaled(multiplier, subunit.fuel_factor);
    }
    let carried = if index == HARDNESS && subunit.support { 0 } else { scaled(scaled(multiplier, factor), equipment) };
    let value = carried.wrapping_add(if adds_own(index) { scaled(own, factor) } else { 0 });
    if index == SUPPLY_CONSUMPTION { value.max(0) } else { value }
}

pub const CASUALTY_TRICKLEBACK: usize = 0x09;
const FUEL_CAPACITY: usize = 0x10;
const ADDED_WHOLE_AND_LIMITED: usize = 0x22;
const RELIABILITY: usize = 0x41;
const BUILD_COST_IC: usize = 0x4d;
const STAT_LIMIT: i64 = 0x53e2_d620_fb40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Limits {
    pub max_casualty_trickleback: i64,
}

pub fn limited_stat(index: usize, value: i64, limits: Limits) -> i64 {
    match index {
        BUILD_COST_IC => value.max(10_000),
        RELIABILITY | SUPPLY_CONSUMPTION => value.max(0),
        CASUALTY_TRICKLEBACK => value.min(limits.max_casualty_trickleback),
        _ => value,
    }
}

pub fn add_scaled(stats: &mut [i64], added: &std::collections::BTreeMap<usize, i64>, scale: i64, limits: Limits) {
    for (&index, &value) in added {
        let Some(held) = stats.get_mut(index) else { continue };
        *held = match index {
            FUEL_CAPACITY | FUEL_CONSUMPTION => held.wrapping_add(value),
            ADDED_WHOLE_AND_LIMITED => held.wrapping_add(value).clamp(-STAT_LIMIT, STAT_LIMIT),
            _ => held.wrapping_add(scaled(value, scale)),
        };
    }
    for index in [BUILD_COST_IC, RELIABILITY, SUPPLY_CONSUMPTION, CASUALTY_TRICKLEBACK] {
        if let Some(held) = stats.get_mut(index) {
            *held = limited_stat(index, *held, limits);
        }
    }
}

pub fn rounded_whole(raw: i64) -> i64 {
    let (whole, rest) = (raw / SCALE, raw % SCALE);
    if rest > 49_999 {
        whole + 1
    } else if rest < -49_999 {
        whole - 1
    } else {
        whole
    }
}

pub fn plane_supply_use(wing_size: i32, need_factor: i64) -> i64 {
    i64::from(wing_size).wrapping_mul(need_factor).wrapping_mul(1_000).wrapping_div(SCALE)
}

#[cfg(test)]
mod tests;

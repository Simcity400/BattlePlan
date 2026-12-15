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

pub fn plane_supply_use(wing_size: i32, need_factor: i64) -> i64 {
    i64::from(wing_size).wrapping_mul(need_factor).wrapping_mul(1_000).wrapping_div(SCALE)
}

#[cfg(test)]
mod tests;

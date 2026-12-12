use std::collections::BTreeMap;

pub const UNSELECTED_COMPOSITION: u32 = 0x4c17;
pub const ANY_CLASS: i32 = -1;

pub fn composition_chosen(token: u32) -> bool {
    token != UNSELECTED_COMPOSITION
}

pub fn rejoins(target: u64, is_task_force: impl Fn(u64) -> bool) -> Option<u64> {
    (target != 0 && is_task_force(target)).then_some(target)
}

pub fn ships_by_task_force(witnessed: impl IntoIterator<Item = u64>) -> BTreeMap<u64, u32> {
    let mut counts = BTreeMap::new();
    for task_force in witnessed {
        *counts.entry(task_force).or_insert(0) += 1;
    }
    counts
}

pub fn position(ordinal: u32) -> u64 {
    u64::from(ordinal) + 1
}

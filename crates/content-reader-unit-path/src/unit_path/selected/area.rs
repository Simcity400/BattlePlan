use super::super::Fact;
use std::collections::BTreeSet;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AreaNode {
    pub label: u32,
    pub first_land_province: Fact<u32>,
    pub nonsea_index: Fact<i32>,
    pub land_count: Fact<i32>,
    pub neighbors: Fact<Vec<u32>>,
}

pub(crate) fn area_cost(
    land_count: Fact<i32>,
    owner_raw: i32,
    mut first_land_state_owner: impl FnMut() -> Fact<i32>,
    mut access: impl FnMut() -> Fact<bool>,
    mut same_country: impl FnMut(i32, i32) -> Fact<bool>,
) -> Fact<i64> {
    if land_count? == 0 {
        return Ok(-100_000);
    }
    let state_owner = first_land_state_owner()?;
    if state_owner <= 0 {
        return Ok(-100_000);
    }
    if access()? {
        return Ok(100_000);
    }
    if owner_raw == state_owner {
        return Ok(0);
    }
    if owner_raw != 0 && same_country(owner_raw, state_owner)? {
        return Ok(0);
    }
    Ok(200_000)
}

fn valid_index(index: i32, count: u32) -> Fact<i32> {
    if index < 0 || index as u32 >= count {
        Err("area nonsea index outside snapshot domain".into())
    } else {
        Ok(index)
    }
}

#[derive(Clone, Copy)]
struct QueueEntry {
    cost: i64,
    province: u32,
    label: u32,
}
fn before_or_equal(a: QueueEntry, b: QueueEntry) -> bool {
    (a.cost, a.province) <= (b.cost, b.province)
}

#[derive(Default)]
struct AreaQueue(Vec<QueueEntry>);
impl AreaQueue {
    fn push(&mut self, entry: QueueEntry) {
        let mut hole = self.0.len();
        self.0.push(entry);
        while hole > 0 {
            let parent = (hole - 1) / 2;
            if before_or_equal(self.0[parent], entry) {
                break;
            }
            self.0[hole] = self.0[parent];
            hole = parent;
        }
        self.0[hole] = entry;
    }
    fn pop(&mut self) -> Option<QueueEntry> {
        let result = *self.0.first()?;
        let last = self.0.pop().unwrap();
        if self.0.is_empty() {
            return Some(result);
        }
        let mut hole = 0;
        while hole * 2 + 2 < self.0.len() {
            let left = hole * 2 + 1;
            let right = left + 1;
            let child = if (self.0[left].cost, self.0[left].province)
                < (self.0[right].cost, self.0[right].province)
            {
                left
            } else {
                right
            };
            self.0[hole] = self.0[child];
            hole = child;
        }
        let left = hole * 2 + 1;
        if left < self.0.len() {
            self.0[hole] = self.0[left];
            hole = left;
        }
        while hole > 0 {
            let parent = (hole - 1) / 2;
            if before_or_equal(self.0[parent], last) {
                break;
            }
            self.0[hole] = self.0[parent];
            hole = parent;
        }
        self.0[hole] = last;
        Some(result)
    }
}
pub(crate) fn areas_connect(
    start: u32,
    target: u32,
    nonsea_count: u32,
    mut node: impl FnMut(u32) -> Fact<AreaNode>,
    mut cost: impl FnMut(&AreaNode) -> Fact<i64>,
) -> Fact<bool> {
    if start == target {
        return Ok(true);
    }
    let start_node = node(start)?;
    let start_index = start_node.nonsea_index.clone()?;
    if start_index < 0 {
        return Ok(false);
    }
    let mut visited = BTreeSet::new();
    visited.insert(valid_index(start_index, nonsea_count)?);
    let mut queue = AreaQueue::default();
    for label in start_node.neighbors? {
        let neighbor = node(label)?;
        let value = cost(&neighbor)?;
        if value < 0 {
            continue;
        }
        let index = valid_index(neighbor.nonsea_index.clone()?, nonsea_count)?;
        let province = neighbor.first_land_province.clone()?;
        queue.push(QueueEntry {
            cost: value,
            province,
            label,
        });
        visited.insert(index);
    }
    while let Some(QueueEntry {
        cost: accumulated,
        label,
        ..
    }) = queue.pop()
    {
        if label == target {
            return Ok(true);
        }
        let current = node(label)?;
        for next in current.neighbors? {
            let neighbor = node(next)?;
            let index = valid_index(neighbor.nonsea_index.clone()?, nonsea_count)?;
            if visited.contains(&index) {
                continue;
            }
            let value = cost(&neighbor);
            let value = if next == target { 0 } else { value? };
            if value < 0 {
                continue;
            }
            let province = neighbor.first_land_province.clone()?;
            queue.push(QueueEntry {
                cost: accumulated.wrapping_add(value),
                province,
                label: next,
            });
            visited.insert(index);
        }
    }
    Ok(false)
}

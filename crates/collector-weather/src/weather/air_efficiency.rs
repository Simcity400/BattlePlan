use super::*;
use std::sync::Arc;

pub(super) type Tree = Option<Arc<Vec<rows::ModifierBreakdownNode>>>;

pub(super) fn allocated_bytes(trees: &Vec<Tree>) -> usize {
    trees.capacity() * size_of::<Tree>()
        + trees
            .iter()
            .flatten()
            .map(|tree| {
                tree.capacity() * size_of::<rows::ModifierBreakdownNode>()
                    + tree.iter().map(|node| node.name.capacity()).sum::<usize>()
            })
            .sum::<usize>()
}

fn kept(held: Option<&Tree>, read: Option<Vec<rows::ModifierBreakdownNode>>) -> Tree {
    match (held.and_then(Option::as_ref), read) {
        (Some(held), Some(read)) if **held == read => Some(Arc::clone(held)),
        (_, read) => read.map(Arc::new),
    }
}

pub(super) fn capture(memory: &impl Memory, base: usize, job: &mut WeatherJob) {
    let Some(array) = job.regions.array else {
        return;
    };
    let count = array.count as usize;
    if engine_allocation::reserve_exact(&mut job.air_efficiency, count).is_err() {
        return;
    }
    let read = |slot| {
        array
            .element(slot, sweather_per_region::STRIDE)
            .and_then(|record| record.checked_add(sweather_per_region::MODIFIERS))
            .and_then(|root| {
                engine_native_politics::modifier_breakdown::printed_nodes(
                    memory,
                    base,
                    root,
                    sweather_per_region::SORTIE_MODIFIER_KEY,
                )
                .ok()
            })
            .and_then(|nodes| rows::printed_tree(&nodes).ok())
    };
    if let Some(carry) = job.carry.as_deref_mut()
        && let Some((first, visits)) = carry.region_window()
        && carry.air_efficiency.len() == count
        && carry.air_efficiency.iter().all(Option::is_some)
    {
        for visit in 0..visits {
            let slot = (first + visit) % array.count;
            let held = &mut carry.air_efficiency[slot as usize];
            *held = kept(Some(&*held), read(slot));
        }
        job.air_efficiency
            .extend(carry.air_efficiency.iter().cloned());
    } else {
        let previous = job
            .carry
            .as_deref()
            .map(|carry| carry.air_efficiency.as_slice())
            .filter(|held| held.len() == count);
        job.air_efficiency.extend((0..array.count).map(|slot| {
            kept(
                previous.and_then(|held| held.get(slot as usize)),
                read(slot),
            )
        }));
        if let Some(carry) = job.carry.as_deref_mut() {
            carry.air_efficiency.clear();
            if engine_allocation::reserve_exact(&mut carry.air_efficiency, count).is_ok() {
                carry
                    .air_efficiency
                    .extend(job.air_efficiency.iter().cloned());
            }
        }
    }
}

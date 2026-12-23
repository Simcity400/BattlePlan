use super::*;
use engine_native_memory::certified_read::{Certified, Decision};
use crate::corders_group_member::MembershipSignals;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    base: usize,
    division: u64,
    query: MembershipQuery,
    authenticated: bool,
}
#[derive(PartialEq, Eq)]
struct Certificate {
    key: Key,
    own: (u64, u64),
    parent: Option<(usize, (u64, u64))>,
}
#[derive(Default)]
struct Value {
    parent: Option<usize>,
    has_order: bool,
}
struct Slots {
    own: usize,
    parent: usize,
}
impl Default for Slots {
    fn default() -> Self {
        Self {
            own: usize::MAX,
            parent: usize::MAX,
        }
    }
}
struct Leaf {
    value: Certified<Value, Certificate>,
    slots: Slots,
}
impl Default for Leaf {
    fn default() -> Self {
        Self {
            value: Certified::new(Value::default()),
            slots: Slots::default(),
        }
    }
}
fn signal(
    signals: &impl MembershipSignals,
    key: Key,
    value: &Value,
    slots: &mut Slots,
) -> Option<Certificate> {
    let (own, slot) = signals.group(key.query.own_group, slots.own)?;
    slots.own = slot;
    let parent = match value.parent? {
        0 => None,
        receiver => {
            let (stamp, slot) = signals.group(receiver, slots.parent)?;
            slots.parent = slot;
            Some((receiver, stamp))
        }
    };
    Some(Certificate { key, own, parent })
}

struct Entry {
    division: u64,
    taken: bool,
    leaf: Leaf,
}

fn take_leaf(
    leaves: &mut [Entry],
    lookup: &mut Vec<(u64, u32)>,
    lookup_built: &mut bool,
    shift: &mut isize,
    index: usize,
    division: u64,
) -> Leaf {
    if let Some(at) = index.checked_add_signed(*shift)
        && let Some(entry) = leaves.get_mut(at)
        && !entry.taken
        && entry.division == division
    {
        entry.taken = true;
        return std::mem::take(&mut entry.leaf);
    }
    for delta in [1isize, -1, 2, -2, 3, -3, 4, -4] {
        if let Some(at) = index.checked_add_signed(*shift + delta)
            && let Some(entry) = leaves.get_mut(at)
            && !entry.taken
            && entry.division == division
        {
            entry.taken = true;
            *shift = at as isize - index as isize;
            return std::mem::take(&mut entry.leaf);
        }
    }
    if !*lookup_built && !leaves.is_empty() {
        *lookup_built = true;
        let ok = engine_allocation::advisory(|| {
            if lookup.capacity() < leaves.len() {
                engine_allocation::reserve(lookup, leaves.len())
            } else {
                Ok(())
            }
        })
        .is_ok();
        if ok {
            lookup.extend(
                leaves
                    .iter()
                    .enumerate()
                    .filter(|(_, entry)| !entry.taken)
                    .map(|(at, entry)| (entry.division, at as u32)),
            );
            lookup.sort_unstable_by_key(|entry| entry.0);
        }
    }
    if let Ok(pos) = lookup.binary_search_by_key(&division, |entry| entry.0) {
        let at = lookup[pos].1 as usize;
        let entry = &mut leaves[at];
        if !entry.taken && entry.division == division {
            entry.taken = true;
            *shift = at as isize - index as isize;
            return std::mem::take(&mut entry.leaf);
        }
    }
    Leaf::default()
}

pub(super) struct Cache {
    leaves: Vec<Entry>,
    next: Vec<Entry>,
    lookup: Vec<(u64, u32)>,
    last_quiet: Option<(u64, u64)>,
}
impl Default for Cache {
    fn default() -> Self {
        Self {
            leaves: Vec::new(),
            next: Vec::new(),
            lookup: Vec::new(),
            last_quiet: None,
        }
    }
}
impl Cache {
    pub fn allocated_bytes(&self) -> usize {
        let bytes = (self.leaves.capacity() + self.next.capacity()) * std::mem::size_of::<Entry>()
            + self.lookup.capacity() * std::mem::size_of::<(u64, u32)>();
        bytes
    }
    pub fn acquire(
        &mut self,
        memory: &impl Memory,
        base: usize,
        seeds: &[DivisionSeed],
        packet: &mut StatusPacket,
        signals: &impl MembershipSignals,
    ) -> Result<(), &'static str> {
        let count = packet
            .units
            .iter()
            .position(|unit| unit.failure.is_some())
            .unwrap_or(packet.units.len());
        let quiet_before = signals.quiet();
        let mut available = quiet_before.is_some() || signals.available();
        let fast_quiet = quiet_before.is_some() && quiet_before == self.last_quiet;
        let key_at = |index: usize, unit: &StatusUnitInputs| -> Result<Key, &'static str> {
            Ok(Key {
                base,
                division: seeds[index].division,
                query: MembershipQuery {
                    member: seeds[index]
                        .pointer
                        .checked_add(cunit::SCHEDULED_MEMBER)
                        .ok_or("division membership address overflow")?,
                    own_group: unit.group,
                },
                authenticated: super::status_parts::census_authenticated(&seeds[index]),
            })
        };
        if fast_quiet && available && self.leaves.len() == count {
            let mut all_matched = true;
            for index in 0..count {
                let entry = &self.leaves[index];
                let unit = &mut packet.units[index];
                let key = key_at(index, unit)?;
                if entry.division == key.division
                    && let Some((value, cert)) = entry.leaf.value.current()
                    && cert.key == key
                {
                    unit.has_order = Some(Ok(value.has_order));
                    unit.membership = usize::MAX;
                } else {
                    all_matched = false;
                    break;
                }
            }
            if all_matched {
                if signals.quiet() == quiet_before {
                    self.last_quiet = quiet_before;
                    return Ok(());
                }
                self.last_quiet = None;
                return self.acquire(memory, base, seeds, packet, signals);
            }
        }
        self.next.clear();
        self.lookup.clear();
        if available {
            available = engine_allocation::advisory(|| {
                if self.next.capacity() < count {
                    engine_allocation::reserve(&mut self.next, count)
                } else {
                    Ok(())
                }
            })
            .is_ok();
        }
        let mut lookup_built = false;
        let mut shift: isize = 0;
        let leaves = &mut self.leaves;
        let next = &mut self.next;
        let lookup = &mut self.lookup;
        let mut fast_carried = false;
        for index in 0..count {
            let key = key_at(index, &packet.units[index])?;
            packet.units[index].has_order = None;
            packet.units[index].membership = usize::MAX;
            if available {
                let mut leaf = take_leaf(
                    leaves,
                    lookup,
                    &mut lookup_built,
                    &mut shift,
                    index,
                    key.division,
                );
                let carried = if fast_quiet
                    && let Some((value, cert)) = leaf.value.current()
                    && cert.key == key
                {
                    fast_carried = true;
                    Some(value.has_order)
                } else {
                    match leaf
                        .value
                        .begin(|value| signal(signals, key, value, &mut leaf.slots))
                    {
                        Decision::Carried(value) => Some(value.has_order),
                        Decision::Read => None,
                    }
                };
                next.push(Entry {
                    division: key.division,
                    taken: false,
                    leaf,
                });
                if let Some(has_order) = carried {
                    packet.units[index].has_order = Some(Ok(has_order));
                    continue;
                }
            }
            if key.authenticated {
                let _ = packet.membership.admit_group(key.query.own_group);
            }
            let query = packet.membership.push_query(key.query)?;
            packet.units[index].membership = query;
        }
        packet.membership.acquire(memory, base);
        for index in 0..count {
            if packet.units[index].has_order.is_some() {
                continue;
            }
            let query = packet.units[index].membership;
            let outcome = packet.membership.outcome(query);
            packet.units[index].has_order = Some(outcome);
            if available {
                let key = key_at(index, &packet.units[index])?;
                let parent = packet.membership.parent(query);
                let leaf = &mut next[index].leaf;
                let _ = leaf.value.finish(
                    |value| signal(signals, key, value, &mut leaf.slots),
                    |value| {
                        let has_order = outcome?;
                        let parent = parent.ok_or("status membership parent unavailable")?;
                        *value = Value {
                            parent: Some(parent),
                            has_order,
                        };
                        Ok::<(), &'static str>(())
                    },
                );
            }
        }
        if available {
            std::mem::swap(&mut self.leaves, &mut self.next);
            self.next.clear();
            let quiet_after = signals.quiet();
            if quiet_before.is_some() && quiet_after == quiet_before {
                self.last_quiet = quiet_after;
            } else {
                self.last_quiet = None;
                if fast_carried {
                    packet.membership.clear();
                    return self.acquire(memory, base, seeds, packet, signals);
                }
            }
        } else {
            self.last_quiet = None;
        }
        Ok(())
    }
}

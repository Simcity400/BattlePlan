use super::appointed::{Domains, Key, key, publish};
use crate::advisor_pool_changes::{Counts, Table};
use engine_allocation as allocation;
use engine_native_memory::{Memory, walk::Outcome};
use engine_native_politics::ccountry_characters as native;

pub const CARRY: bool = cfg!(feature = "character_record_changes");

#[derive(Default)]
pub struct Records {
    key: Option<Key>,
    active: Vec<native::ActiveRow>,
    retired: Vec<native::ActiveRow>,
    generation: u64,
    published: Option<u64>,
}

impl Records {
    pub fn forget(&mut self) {
        self.key = None;
        self.active.clear();
        self.retired.clear();
        self.published = None;
    }

    pub fn published(&self) -> Option<u64> {
        self.published
    }

    pub fn measure(&self) -> usize {
        (self.active.capacity() + self.retired.capacity()) * size_of::<native::ActiveRow>()
    }

    fn hold(&mut self, key: Key, active: &[native::ActiveRow], retired: &[native::ActiveRow]) {
        self.forget();
        let stored = allocation::advisory(|| {
            allocation::reserve(&mut self.active, active.len())?;
            allocation::reserve(&mut self.retired, retired.len())
        });
        if stored.is_ok() {
            self.active.extend_from_slice(active);
            self.retired.extend_from_slice(retired);
            self.key = Some(key);
            self.generation = collector_projection::projection::generation();
            self.published = Some(self.generation);
        }
    }
}

pub fn capture(
    memory: &impl Memory,
    base: usize,
    game_state: usize,
    held: &mut Records,
    domains: &dyn Domains,
    active: &mut Vec<native::ActiveRow>,
    retired: &mut Vec<native::ActiveRow>,
) -> [Outcome; 2] {
    let before = key(memory, base, game_state, domains);
    let quiet = before.is_some() && before == held.key;
    let mut counts = Counts::default();
    let rows = |active: usize, retired: usize| (active + retired) as u64;
    held.published = None;
    if quiet && publish(&held.active, active) && publish(&held.retired, retired) {
        held.published = Some(held.generation);
        counts.reused = 1;
        counts.reused_rows = rows(held.active.len(), held.retired.len());
        // SAFETY: Called from admitted character-records capture with no pool-demand override.
        unsafe { crate::advisor_pool_changes::record(Table::CharacterRecords, &counts, None) };
        return [&held.active, &held.retired].map(|held| Outcome::Rows { len: held.len() });
    }
    let outcomes = native::walk_records(memory, base, game_state, active, retired);
    counts.read = 1;
    counts.read_rows = rows(outcomes[0].len(), outcomes[1].len());
    let complete = match outcomes {
        [
            Outcome::Rows { len: active_len },
            Outcome::Rows { len: retired_len },
        ] => active.get(..active_len).zip(retired.get(..retired_len)),
        _ => None,
    };
    match (complete, before) {
        (Some((walked, retired)), Some(before))
            if key(memory, base, game_state, domains) == Some(before) =>
        {
            held.hold(before, walked, retired)
        }
        _ => held.forget(),
    }
    // SAFETY: Called from admitted character-records capture with no pool-demand override.
    unsafe { crate::advisor_pool_changes::record(Table::CharacterRecords, &counts, None) };
    outcomes
}

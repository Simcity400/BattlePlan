
use crate::table_capture::{Arena, grow_vec};
use collector_observers::retreat_ban_changes;
use engine_native_memory::{Memory, walk::Outcome};
use engine_native::carmy;
use std::collections::HashMap;

#[derive(Clone, Copy, Default)]
struct Row {
    division: u64,
    factor: Option<Result<(i64, u8), &'static str>>,
}

type Terms = HashMap<(usize, usize), ((u64, u64), i64), foldhash::fast::FixedState>;

pub struct Captured {
    rows: Arena<Row>,
    memo: carmy::DigInMemo,
    held: Terms,
    next: Terms,
    blocks: [u64; 3],
}

fn memo(divisions: usize) -> Option<carmy::DigInMemo> {
    carmy::DigInMemo::try_with_capacity(divisions)
        .map_err(crate::allocation::io)
        .ok()
}

impl Captured {
    pub fn new(rows: usize) -> Self {
        Self {
            rows: Arena::new(rows),
            memo: memo(rows).unwrap_or_else(carmy::DigInMemo::vacant),
            held: Terms::default(),
            next: Terms::default(),
            blocks: [0; 3],
        }
    }

    pub fn allocated_bytes(&self) -> usize {
        self.rows.allocated_bytes()
            + self.memo.allocated_bytes()
            + (self.held.capacity() + self.next.capacity())
                * (size_of::<((usize, usize), ((u64, u64), i64))>() + 1)
    }

    pub fn reserve_rows(&mut self, count: usize) {
        grow_vec(&mut self.rows.first, count);
        self.reserve_memo(count);
    }

    pub fn grow(&mut self, capacity: &mut usize) {
        self.rows.grow(capacity);
        self.reserve_memo(*capacity);
    }

    fn reserve_memo(&mut self, divisions: usize) {
        if self.memo.capacity() < divisions
            && let Some(memo) = memo(divisions)
        {
            self.memo = memo;
        }
    }

    pub fn reset(&mut self) {
        self.rows.reset();
    }

    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        seeds: &[carmy::DivisionSeed],
        outcome: Outcome,
    ) {
        self.capture_with(memory, base, seeds, outcome, &retreat_ban_changes::Observer);
    }

    fn capture_with(
        &mut self,
        memory: &impl Memory,
        base: usize,
        seeds: &[carmy::DivisionSeed],
        outcome: Outcome,
        changes: &dyn retreat_ban_changes::Changes,
    ) {
        self.reset();
        self.memo.clear();
        self.blocks = [0; 3];
        self.rows.required = outcome.len();
        if !grow_vec(&mut self.rows.first, outcome.len())
            || !matches!(outcome, Outcome::Rows { .. })
            || outcome.len() > seeds.len()
        {
            return;
        }
        if self.held.len() > outcome.len().saturating_mul(2).max(512) {
            self.held.clear();
        }
        let (held, blocks) = (&mut self.held, &mut self.blocks);
        for (index, seed) in seeds[..outcome.len()].iter().enumerate() {
            let leader = seed
                .selected
                .and_then(|selected| selected.leader)
                .and_then(Result::ok)
                .filter(|&leader| leader != 0);
            let factor =
                carmy::counter_dig_in_selection_with(memory, base, seed, &mut self.memo, |root| {
                    let Some((leader, certificate)) =
                        leader.and_then(|leader| Some((leader, changes.sequence(leader)?)))
                    else {
                        blocks[2] += 1;
                        return carmy::commander_entrenchment(memory, base, root);
                    };
                    match held.get(&(leader, root)) {
                        Some(&(read_under, term)) if read_under == certificate => {
                            blocks[0] += 1;
                            return Ok(term);
                        }
                        _ => {}
                    }
                    blocks[1] += 1;
                    let term = carmy::commander_entrenchment(memory, base, root);
                    if let Ok(term) = term
                        && engine_allocation::advisory(|| {
                            engine_allocation::reserve_map(&mut *held, 1)
                        })
                        .is_ok()
                    {
                        held.insert((leader, root), (certificate, term));
                    }
                    term
                });
            self.rows.first[index] = Row {
                division: seed.division,
                factor: Some(factor),
            };
            self.rows.len += 1;
        }
        if self.blocks[2] != 0 {
            self.held.clear();
        }
    }

    pub fn blocks(&self) -> [u64; 3] {
        self.blocks
    }

    pub fn settle(&mut self, outcome: Outcome) {
        self.rows.required = outcome.len();
        self.rows.len = if matches!(outcome, Outcome::Rows { .. }) && outcome.len() <= self.rows.len
        {
            outcome.len()
        } else {
            0
        };
    }

    pub fn factor(&self, division: u64, index: usize) -> Option<i64> {
        self.selection(division, index).map(|(factor, _)| factor)
    }

    pub fn commander_block(&self, division: u64, index: usize) -> Option<u8> {
        self.selection(division, index).map(|(_, block)| block)
    }

    fn selection(&self, division: u64, index: usize) -> Option<(i64, u8)> {
        let row = self.rows.first.get(index)?;
        if index >= self.rows.len || row.division != division {
            return None;
        }
        row.factor?.ok()
    }
}

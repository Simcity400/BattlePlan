use collector_observers::wing_changes::{Changes, Counts};
use engine_allocation as allocation;
use engine_mutations::air_wing_equipment_mutations::POOL;
use engine_native_memory::walk::Outcome;
use replay_data::rows::WingEquipmentRow;
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Certificate {
    epoch: u64,
    sequence: u64,
    wing: usize,
    id: u64,
}

#[derive(Clone, Debug)]
struct Entry {
    certificate: Certificate,
    slot: usize,
    rows: Range<usize>,
    fresh: bool,
}

#[derive(Default, Debug)]
struct Held {
    entries: Vec<Entry>,
    rows: Vec<WingEquipmentRow>,
}

impl Held {
    fn clear(&mut self) {
        self.entries.clear();
        self.rows.clear();
    }

    fn measure(&self) -> usize {
        self.entries.capacity() * size_of::<Entry>()
            + self.rows.capacity() * size_of::<WingEquipmentRow>()
    }
}

#[derive(Default, Debug)]
pub struct WingStore {
    current: Held,
    previous: Held,
    previous_index: Vec<(usize, u32)>,
    previous_index_ready: bool,
    previous_unique: bool,
    in_order: bool,
    cursor: usize,
    counts: Counts,
    wings: usize,
    bytes: usize,
    forgotten: bool,
    fresh: Vec<WingEquipmentRow>,
    last_quiet: Option<(u64, u64)>,
    current_quiet: Option<(u64, u64)>,
    all_quiet: bool,
}

impl WingStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn forget(&mut self) {
        self.forgotten = true;
    }

    pub fn allocated_bytes(&self) -> usize {
        self.bytes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn counts(&self) -> Counts {
        self.counts
    }

    #[cfg(test)]
    pub(super) fn held_rows(&self) -> &[WingEquipmentRow] {
        &self.current.rows
    }

    fn begin(&mut self, quiet: Option<(u64, u64)>) {
        if std::mem::take(&mut self.forgotten) {
            self.current.clear();
            self.previous.clear();
            self.last_quiet = None;
            self.previous_unique = false;
        }
        std::mem::swap(&mut self.current, &mut self.previous);
        self.current.clear();
        self.previous_index_ready = false;
        self.in_order = true;
        self.cursor = 0;
        self.counts = Counts::default();
        self.wings = 0;
        self.fresh.clear();
        self.current_quiet = quiet;
        self.all_quiet = quiet.is_some() && quiet == self.last_quiet;
    }

    fn find_previous(&mut self, wing: usize) -> Option<&Entry> {
        if let Some(entry) = self.previous.entries.get(self.cursor)
            && entry.certificate.wing == wing
        {
            let idx = self.cursor;
            self.cursor = idx + 1;
            return Some(&self.previous.entries[idx]);
        }
        self.in_order = false;
        if self.previous.entries.is_empty() {
            return None;
        }
        if !self.previous_index_ready {
            self.previous_index.clear();
            let need = self.previous.entries.len();
            if need <= self.previous_index.capacity()
                || allocation::advisory(|| allocation::reserve(&mut self.previous_index, need))
                    .is_ok()
            {
                self.previous_index.extend(
                    self.previous
                        .entries
                        .iter()
                        .enumerate()
                        .map(|(i, entry)| (entry.certificate.wing, i as u32)),
                );
                self.previous_index.sort_unstable_by_key(|&(w, _)| w);
                self.previous_index_ready = true;
            }
        }
        if self.previous_index_ready {
            let pos = self
                .previous_index
                .binary_search_by_key(&wing, |&(w, _)| w)
                .ok()?;
            let idx = self.previous_index[pos].1 as usize;
            self.cursor = idx + 1;
            Some(&self.previous.entries[idx])
        } else {
            let idx = self
                .previous
                .entries
                .iter()
                .position(|entry| entry.certificate.wing == wing)?;
            self.cursor = idx + 1;
            Some(&self.previous.entries[idx])
        }
    }

    fn settle(&mut self) {
        if !(self.in_order && self.previous_unique) && self.current.entries.len() > 1 {
            self.previous_index.clear();
            self.previous_index_ready = false;
            let entries = &mut self.current.entries;
            let need = entries.len();
            if need <= self.previous_index.capacity()
                || allocation::advisory(|| allocation::reserve(&mut self.previous_index, need))
                    .is_ok()
            {
                self.previous_index.extend(
                    entries
                        .iter()
                        .enumerate()
                        .map(|(i, entry)| (entry.certificate.wing, i as u32)),
                );
                self.previous_index.sort_unstable_by_key(|&(w, _)| w);
                let mut has_dup = false;
                let mut index = 0;
                while index < self.previous_index.len() {
                    let mut end = index + 1;
                    while end < self.previous_index.len()
                        && self.previous_index[end].0 == self.previous_index[index].0
                    {
                        end += 1;
                    }
                    if end > index + 1 {
                        has_dup = true;
                        for &(_, idx) in &self.previous_index[index..end] {
                            entries[idx as usize].certificate.wing = 0;
                        }
                    }
                    index = end;
                }
                if has_dup {
                    entries.retain(|entry| entry.certificate.wing != 0);
                }
            } else {
                entries.sort_unstable_by_key(|entry| entry.certificate.wing);
                let mut index = 0;
                while index < entries.len() {
                    let wing = entries[index].certificate.wing;
                    let end = entries[index..]
                        .iter()
                        .position(|entry| entry.certificate.wing != wing)
                        .map_or(entries.len(), |offset| index + offset);
                    if end - index > 1 {
                        entries.drain(index..end);
                    } else {
                        index = end;
                    }
                }
            }
        }
        self.previous_unique = true;
        let live_rows = self
            .current
            .entries
            .iter()
            .map(|entry| entry.rows.len())
            .sum();
        let carried = self.current.entries.iter().all(|entry| !entry.fresh);
        let fresh = self.current.entries.iter().all(|entry| entry.fresh);
        if carried && live_rows == self.previous.rows.len() {
            std::mem::swap(&mut self.current.rows, &mut self.previous.rows);
        } else if fresh && live_rows == self.fresh.len() {
            std::mem::swap(&mut self.current.rows, &mut self.fresh);
        } else if allocation::advisory(|| allocation::reserve(&mut self.current.rows, live_rows))
            .is_ok()
        {
            for entry in &mut self.current.entries {
                let source = if entry.fresh {
                    &self.fresh
                } else {
                    &self.previous.rows
                };
                let start = self.current.rows.len();
                self.current
                    .rows
                    .extend_from_slice(&source[entry.rows.clone()]);
                entry.rows = start..self.current.rows.len();
            }
        } else {
            self.current.clear();
        }
        if !carried {
            for entry in &mut self.current.entries {
                entry.fresh = false;
            }
        }
        self.previous.clear();
        self.fresh.clear();
        self.measure();
    }

    fn hold_carried(&mut self, certificate: Certificate, slot: usize, rows: Range<usize>) {
        if allocation::advisory(|| allocation::reserve(&mut self.current.entries, 1)).is_ok() {
            self.current.entries.push(Entry {
                certificate,
                slot,
                rows,
                fresh: false,
            });
        }
    }

    fn hold_read(&mut self, certificate: Certificate, slot: usize, rows: &[WingEquipmentRow]) {
        let stored = allocation::advisory(|| {
            allocation::reserve(&mut self.current.entries, 1)?;
            allocation::reserve(&mut self.fresh, rows.len())
        });
        if stored.is_ok() {
            let start = self.fresh.len();
            self.fresh.extend_from_slice(rows);
            self.current.entries.push(Entry {
                certificate,
                slot,
                rows: start..self.fresh.len(),
                fresh: true,
            });
        }
    }

    fn measure(&mut self) {
        self.bytes = self.current.measure()
            + self.previous.measure()
            + self.previous_index.capacity() * size_of::<(usize, u32)>()
            + self.fresh.capacity() * size_of::<WingEquipmentRow>();
    }

    pub fn tally(&self) -> (Counts, usize) {
        (self.counts, self.wings)
    }

    pub fn conclude(&mut self, complete: bool) {
        if !complete {
            self.current.clear();
            self.last_quiet = None;
        } else {
            self.last_quiet = self.current_quiet;
        }
        self.measure();
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    certificate: Option<Certificate>,
    slot: usize,
    held: Option<Range<usize>>,
}

impl Plan {
    pub fn carry_rows(&self) -> Option<usize> {
        self.held.as_ref().map(Range::len)
    }
}

pub struct WingReuse<'a> {
    store: &'a mut WingStore,
    changes: &'a dyn Changes,
}

impl<'a> WingReuse<'a> {
    pub fn begin(store: &'a mut WingStore, changes: &'a dyn Changes) -> Self {
        let quiet = changes.quiet();
        store.begin(quiet);
        Self { store, changes }
    }

    pub fn plan(&mut self, wing: usize, id: u64) -> Plan {
        self.store.wings += 1;
        let found = self.store.find_previous(wing).cloned();
        let found = found.as_ref();
        if self.store.all_quiet
            && let Some(entry) = found
            && entry.certificate.id == id
        {
            return Plan {
                certificate: Some(entry.certificate),
                slot: entry.slot,
                held: Some(entry.rows.clone()),
            };
        }
        let held_slot = found.map_or(usize::MAX, |entry| entry.slot);
        let (certificate, slot) = match self
            .changes
            .sequence_at(wing.wrapping_add(POOL), held_slot)
        {
            Some(((epoch, sequence), slot)) => (
                Some(Certificate {
                    epoch,
                    sequence,
                    wing,
                    id,
                }),
                slot,
            ),
            None => (None, usize::MAX),
        };
        let held = certificate.and_then(|certificate| {
            found
                .filter(|entry| entry.certificate == certificate)
                .map(|entry| entry.rows.clone())
        });
        Plan {
            certificate,
            slot,
            held,
        }
    }

    pub fn carry(&mut self, plan: &Plan) -> &[WingEquipmentRow] {
        let (Some(certificate), Some(range)) = (plan.certificate, plan.held.clone()) else {
            return &[];
        };
        self.store.counts.reused += 1;
        self.store.counts.reused_rows += range.len() as u64;
        self.store.hold_carried(certificate, plan.slot, range.clone());
        &self.store.previous.rows[range]
    }

    pub fn read(&mut self, plan: &Plan, outcome: Outcome, rows: &[WingEquipmentRow]) {
        let store = &mut *self.store;
        store.counts.read += 1;
        store.counts.read_rows += rows.len() as u64;
        if let (Some(certificate), Outcome::Rows { .. }) = (plan.certificate, outcome) {
            store.hold_read(certificate, plan.slot, rows);
        }
    }

    pub fn settle(self) {
        if self.store.current_quiet.is_some()
            && self.changes.quiet() != self.store.current_quiet
        {
            self.store.current_quiet = None;
        }
        self.store.settle();
    }
}

use crate::ship_model_changes::Changes;
use engine_allocation as allocation;
use engine_native_memory::Memory;
use engine_native::cship;

#[derive(Clone, Copy)]
struct Entry {
    pointer: usize,
    ship: u64,
    certificate: (u64, u64),
    kind: Option<u32>,
}

#[derive(Default)]
pub(crate) struct Store {
    previous: Vec<Entry>,
    current: Vec<Entry>,
}
impl Store {
    pub fn begin(&mut self, ships: usize) {
        std::mem::swap(&mut self.previous, &mut self.current);
        self.current.clear();
        let _ = allocation::advisory(|| allocation::reserve(&mut self.current, ships));
    }
    pub fn clear(&mut self) {
        self.previous.clear();
        self.current.clear();
    }
    pub fn finish(&mut self) {
        if !self.current.windows(2).all(|w| w[0].pointer < w[1].pointer) {
            self.current.sort_unstable_by_key(|row| row.pointer);
            let mut index = 0;
            while index < self.current.len() {
                let mut end = index + 1;
                while end < self.current.len()
                    && self.current[end].pointer == self.current[index].pointer
                {
                    end += 1;
                }
                if end > index + 1 {
                    self.current.drain(index..end);
                } else {
                    index = end;
                }
            }
        }
        self.previous.clear();
    }
    pub fn len(&self) -> usize {
        self.current.len()
    }
    pub fn allocated_bytes(&self) -> usize {
        (self.previous.capacity() + self.current.capacity()) * size_of::<Entry>()
    }
    pub fn capture(
        &mut self,
        memory: &impl Memory,
        base: usize,
        pointer: usize,
        row: &cship::ModelRow,
        changes: &dyn Changes,
    ) -> Option<u32> {
        if row.carrier_air_base == 0 {
            return None;
        }
        if row.formation_flags & 0x80 != 0 {
            return None;
        }
        self.capture_with(
            pointer,
            row.ship,
            |at| changes.sequence(at),
            || cship::air_capacity_kind(memory, base, pointer, row.formation_flags).ok(),
        )
    }
    fn capture_with(
        &mut self,
        pointer: usize,
        ship: u64,
        mut sequence: impl FnMut(usize) -> Option<(u64, u64)>,
        read: impl FnOnce() -> Option<u32>,
    ) -> Option<u32> {
        if self.current.len() == self.current.capacity() {
            return None;
        }
        let receiver = pointer.checked_add(engine_sites::after_strength(cship::MODULE_PREDICATE))?;
        let certificate = sequence(receiver)?;
        let held = self
            .previous
            .binary_search_by_key(&pointer, |row| row.pointer)
            .ok()
            .map(|at| self.previous[at])
            .filter(|row| row.ship == ship && row.certificate == certificate);
        let kind = match held {
            Some(row) => row.kind,
            None => {
                let value = read();
                if sequence(receiver) != Some(certificate) {
                    return None;
                }
                value
            }
        };
        if self.current.len() < self.current.capacity() {
            self.current.push(Entry {
                pointer,
                ship,
                certificate,
                kind,
            });
        }
        kind
    }
}

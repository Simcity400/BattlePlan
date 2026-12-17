use engine_native_memory::{Memory, read};
use engine_allocation as allocation;
use engine_native_parts::cequipment_type as equipment;

#[derive(Default)]
pub struct VolunteerAir {
    certificate: Option<(u64, u64, u64)>,
    categories: equipment::CategoryCache,
    totals: Vec<(u32, Option<i32>)>,
}
impl VolunteerAir {
    pub fn prepare(&mut self, certificate: Option<(u64, u64, u64)>) {
        self.categories.prepare(certificate);
        self.certificate = certificate;
        self.totals.clear();
    }
    pub fn allocated_bytes(&self) -> usize {
        self.categories.allocated_bytes() + self.totals.capacity() * size_of::<(u32, Option<i32>)>()
    }
    pub(super) fn begin(&mut self, memory: &impl Memory, slot: u32, country: usize) {
        let demanded = self.certificate.is_some()
            && country
                .checked_add(engine_native::ccountry::VOLUNTEER_HOSTS_COUNT)
                .and_then(|at| read::<i32>(memory, at))
                .is_some_and(|count| count > 0);
        if demanded && allocation::reserve(&mut self.totals, 1).is_ok() {
            self.totals.push((slot, Some(0)));
        }
    }
    pub(super) fn add(&mut self, memory: &impl Memory, base: usize, slot: u32, bytes: &[u8]) {
        let Some(index) = self
            .totals
            .len()
            .checked_sub(1)
            .filter(|&index| self.totals[index].0 == slot && self.totals[index].1.is_some())
        else {
            return;
        };
        for row in bytes.chunks_exact(super::ROW) {
            let pointer = u64::from_le_bytes(row[..8].try_into().unwrap()) as usize;
            let class = self
                .categories
                .classify(memory, base, pointer, equipment::PLANE_MASK);
            match class {
                Ok(true) => {
                    let amount = i64::from_le_bytes(
                        row[engine_native_parts::allocation_equipment_row::AMOUNT..super::ROW]
                            .try_into()
                            .unwrap(),
                    );
                    self.totals[index].1 = self.totals[index]
                        .1
                        .map(|sum| sum.wrapping_add((amount / 100_000) as i32));
                }
                Ok(false) => {}
                Err(_) => {
                    self.totals[index].1 = None;
                    break;
                }
            }
        }
    }
    pub(super) fn total(&self, slot: u32) -> Option<i32> {
        self.totals
            .binary_search_by_key(&slot, |entry| entry.0)
            .ok()
            .and_then(|index| self.totals[index].1)
    }
}

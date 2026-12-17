use super::SelectedModelVariant;
use engine_native_memory::{Memory, read};
use engine_allocation as allocation;
use engine_native_parts::cequipment_type;
use crate::cequipment_variant;

pub(super) const HEAVY_ATTACK: usize = 0x1d8;
pub(super) const SPEED_RANGE: usize = 0x208;
pub(super) const CARRIER_SIZE: usize = 0x340;
const DOMINANCE_WEIGHT: usize = 0x450;
pub(super) const CARRIER_SIZE_SELECTOR: u64 = 1 << 7;

#[derive(Default)]
pub struct NavalPowerCache {
    certificate: Option<(u64, u64, u64)>,
    categories: cequipment_type::CategoryCache,
    definitions: Vec<(usize, Option<i64>)>,
}
impl NavalPowerCache {
    pub fn prepare(&mut self, certificate: Option<(u64, u64, u64)>) -> bool {
        let changed = self.certificate != certificate;
        if changed || certificate.is_none() {
            self.definitions.clear();
        }
        self.categories.prepare(certificate);
        self.certificate = certificate;
        changed
    }
    pub fn allocated_bytes(&self) -> usize {
        self.categories.allocated_bytes()
            + self.definitions.capacity() * size_of::<(usize, Option<i64>)>()
    }
    fn weight(&mut self, memory: &impl Memory, base: usize, definition: usize) -> Option<i64> {
        self.certificate?;
        match self
            .definitions
            .binary_search_by_key(&definition, |entry| entry.0)
        {
            Ok(index) => self.definitions[index].1,
            Err(index) => {
                let value = self
                    .categories
                    .classify(memory, base, definition, cequipment_type::SHIP_MASK)
                    .ok()
                    .and_then(|ship| {
                        if ship {
                            definition
                                .checked_add(engine_sites::after_strength(DOMINANCE_WEIGHT))
                                .and_then(|at| read(memory, at))
                        } else {
                            Some(0)
                        }
                    });
                allocation::reserve(&mut self.definitions, 1).ok()?;
                self.definitions.insert(index, (definition, value));
                value
            }
        }
    }
}

pub fn read_naval_power(
    memory: &impl Memory,
    base: usize,
    source: &SelectedModelVariant,
    cache: &mut NavalPowerCache,
) -> Option<[i64; 5]> {
    let weight = cache.weight(memory, base, source.definition)?;
    if weight == 0 {
        return Some([0; 5]);
    }
    let at = |offset| source.pointer.checked_add(offset);
    let pair: [u8; 16] = read(memory, at(SPEED_RANGE)?)?;
    let speed = i64::from_le_bytes(pair[..8].try_into().unwrap());
    let range = i64::from_le_bytes(pair[8..].try_into().unwrap());
    let attack: i64 = read(memory, at(HEAVY_ATTACK)?)?;
    let flags: u64 = read(memory, at(engine_sites::after_strength(cequipment_variant::CLASSIFIER_FLAGS))?)?;
    let carrier: i64 = read(
        memory,
        at(engine_sites::after_strength(CARRIER_SIZE) + usize::from(flags & CARRIER_SIZE_SELECTOR != 0) * 8)?,
    )?;
    Some([weight, range, speed, carrier, attack])
}

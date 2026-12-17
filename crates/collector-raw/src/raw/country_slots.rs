
use super::RawLog;
use engine_native_memory::{Memory, cpdx_array::Array};
use engine_native::ccountry;

pub struct CountrySlots {
    countries: Array,
    links: Array,
    vtable: u64,
    reserved: Option<usize>,
}

impl CountrySlots {
    pub fn new(countries: Array, links: Array, base: usize) -> Option<Self> {
        if countries.count < 2 || links.count == 0 {
            return None;
        }
        Some(Self {
            countries,
            links,
            vtable: engine_sites::at(base, ccountry::VTABLE_RVA)? as u64,
            reserved: None,
        })
    }

    pub fn count(&self) -> u32 {
        self.countries.count
    }

    pub fn links(&self) -> Array {
        self.links
    }

    pub fn resolve<const N: usize>(
        &self,
        log: &mut RawLog<N>,
        memory: &impl Memory,
        raw: u32,
        mask: u32,
    ) -> Option<()> {
        let slot = self.canonical(log, memory, raw, mask)?;
        let pointer = self.pointer(log, memory, slot, mask)?;
        if pointer == 0 || u64_at(log, memory, Some(pointer), mask)? != self.vtable {
            return None;
        }
        let id = u32_at(log, memory, pointer.checked_add(ccountry::ID), mask)?;
        let canonical = self.canonical(log, memory, id, mask)?;
        if self.canonical(log, memory, slot, mask)? != canonical
            || self.canonical(log, memory, canonical, mask)? != canonical
        {
            return None;
        }
        self.pointer(log, memory, canonical, mask)?;
        Some(())
    }

    pub fn take<const N: usize>(
        &mut self,
        log: &mut RawLog<N>,
        memory: &impl Memory,
        slot: u32,
        mask: u32,
    ) -> Option<Option<usize>> {
        self.take_country(log, memory, slot, mask)
            .map(|country| country.map(|country| country.pointer))
    }

    pub fn take_country<const N: usize>(
        &mut self,
        log: &mut RawLog<N>,
        memory: &impl Memory,
        slot: u32,
        mask: u32,
    ) -> Option<Option<engine_native_memory::country_identity::Country>> {
        let pointer = self.pointer(log, memory, slot, mask)?;
        if pointer == 0 || self.reserved == Some(pointer) {
            return Some(None);
        }
        let vtable = u64_at(log, memory, Some(pointer), mask)?;
        let id = u32_at(log, memory, pointer.checked_add(ccountry::ID), mask)?;
        if vtable != self.vtable {
            return None;
        }
        if id == 0 {
            let root = self.pointer(log, memory, 0, mask)?;
            if root == 0
                || u64_at(log, memory, Some(root), mask)? != self.vtable
                || u32_at(log, memory, root.checked_add(ccountry::ID), mask)? != 0
                || root != pointer
            {
                return None;
            }
            self.reserved = Some(root);
            return Some(None);
        }
        let canonical = self.canonical(log, memory, id, mask)?;
        if self.canonical(log, memory, slot, mask)? != canonical
            || self.canonical(log, memory, canonical, mask)? != canonical
            || self.pointer(log, memory, canonical, mask)? != pointer
        {
            return None;
        }
        Some((slot == canonical).then_some(engine_native_memory::country_identity::Country {
            pointer, id, canonical_slot: slot,
        }))
    }

    fn pointer<const N: usize>(
        &self,
        log: &mut RawLog<N>,
        memory: &impl Memory,
        slot: u32,
        mask: u32,
    ) -> Option<usize> {
        usize::try_from(u64_at(log, memory, self.countries.element(slot, 8), mask)?).ok()
    }

    fn canonical<const N: usize>(
        &self,
        log: &mut RawLog<N>,
        memory: &impl Memory,
        raw: u32,
        mask: u32,
    ) -> Option<u32> {
        if raw == 0 {
            return None;
        }
        let slot = u32_at(log, memory, self.links.element(raw, 4), mask)?;
        (slot != 0 && slot < self.countries.count).then_some(slot)
    }
}

fn u64_at<const N: usize>(
    log: &mut RawLog<N>,
    memory: &impl Memory,
    address: Option<usize>,
    mask: u32,
) -> Option<u64> {
    let start = log.take(memory, address?, 8, mask)?;
    Some(u64::from_le_bytes(
        log.bytes[start..start + 8].try_into().unwrap(),
    ))
}

fn u32_at<const N: usize>(
    log: &mut RawLog<N>,
    memory: &impl Memory,
    address: Option<usize>,
    mask: u32,
) -> Option<u32> {
    let start = log.take(memory, address?, 4, mask)?;
    Some(u32::from_le_bytes(
        log.bytes[start..start + 4].try_into().unwrap(),
    ))
}

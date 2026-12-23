use engine_native_memory::Memory;
use std::collections::BTreeMap;

pub const AREA: std::ops::Range<usize> = 0x5000_0000_0000..0x5100_0000_0000;

pub struct Grafted<'a, M> { pub inner: &'a M, pub objects: Vec<(usize, Vec<u8>)>, pub changed: BTreeMap<usize, u8> }
impl<M: Memory> Memory for Grafted<'_, M> {
    fn copy(&self, address: usize, to: &mut [u8]) -> bool {
        if to.is_empty() { return true }
        let Some(end) = address.checked_add(to.len()) else { return false };
        if AREA.contains(&address) {
            let nth = self.objects.partition_point(|object| object.0 <= address);
            let Some((start, bytes)) = nth.checked_sub(1).map(|nth| &self.objects[nth]) else { return false };
            let Some(part) = bytes.get(address - start..end - start) else { return false };
            to.copy_from_slice(part);
            return true;
        }
        if !self.inner.copy(address, to) && self.changed.range(address..end).count() != to.len() { return false }
        for (at, value) in self.changed.range(address..end) { to[at - address] = *value }
        true
    }
    fn prefetch(&self, _address: usize, _len: usize) {}
}

pub fn graft<M: Memory>(inner: &M, _base: usize, _state: usize, _hour: i32, _seed: u64) -> Grafted<'_, M> { Grafted { inner, objects: Vec::new(), changed: BTreeMap::new() } }

pub fn write(of: &Grafted<'_, impl Memory>, out: &mut Vec<u8>) {
    let long = |out: &mut Vec<u8>, value: usize| out.extend_from_slice(&(value as u64).to_le_bytes());
    long(out, of.objects.len());
    for (at, bytes) in &of.objects { long(out, *at); long(out, bytes.len()); out.extend_from_slice(bytes) }
    long(out, of.changed.len());
    for (at, value) in &of.changed { long(out, *at); long(out, usize::from(*value)) }
}

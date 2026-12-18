pub use engine_native_memory::cgame_date::*;
pub use engine_native_parts::cgame_date_layout::*;
use engine_native_memory::{Memory, read};

pub fn read_raw(
    memory: &impl Memory,
    base: usize,
    address: usize,
) -> Result<i32, &'static str> {
    let primary = engine_sites::at(base, VTABLE_RVA).ok_or("game date vtable withheld")? as u64;
    let persistent =
        engine_sites::at(base, PERSISTENT_VTABLE_RVA).ok_or("game date vtable withheld")? as u64;
    if read::<u64>(memory, address) != Some(primary)
        || address
            .checked_add(PERSISTENT_BASE)
            .and_then(|at| read::<u64>(memory, at))
            != Some(persistent)
    {
        return Err("game date vtable mismatch or unreadable");
    }
    address
        .checked_add(DATE_BASE)
        .and_then(|at| read(memory, at))
        .ok_or("game date raw hour unreadable")
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_native_memory::memory::SliceMemory;

    #[test]
    fn an_unlocated_vtable_site_is_withheld_not_an_address_overflow() {
        let memory = SliceMemory {
            base: 0x1000,
            bytes: &[0; 0x18],
        };
        for key in [VTABLE_RVA, PERSISTENT_VTABLE_RVA] {
            assert_eq!(
                engine_sites::with_synthetic_withheld(key, || read_raw(&memory, 0, 0x1000)),
                Err("game date vtable withheld")
            );
        }
    }
}

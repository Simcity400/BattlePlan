use engine_native_memory::{Memory, read};
use engine_native::cship;
use engine_native_air::cair_wing;

pub fn ship(
    memory: &impl Memory,
    ship: usize,
    quiet: impl Fn() -> Option<(u64, u64)>,
) -> Option<[i32; 2]> {
    certified(quiet, || {
        let bytes = read::<[u8; 8]>(memory, ship.checked_add(engine_sites::after_strength(cship::ACQUIRED_MANPOWER))?)?;
        let [a, b, c, d, e, f, g, h] = bytes;
        Some([
            i32::from_le_bytes([a, b, c, d]),
            i32::from_le_bytes([e, f, g, h]),
        ])
    })
}

pub fn wing(
    memory: &impl Memory,
    wing: usize,
    quiet: impl Fn() -> Option<(u64, u64)>,
) -> Option<[i32; 2]> {
    certified(quiet, || {
        let mut manpower = [0_u8; 4];
        let mut exile = [0_u8; 4];
        let copied = memory.copy_scattered(
            [
                wing.checked_add(cair_wing::ACQUIRED_MANPOWER)?,
                wing.checked_add(engine_sites::after_strength(cair_wing::EXILE_COUNTRY))?,
            ],
            &mut [&mut manpower, &mut exile],
        );
        (copied == 2).then(|| [i32::from_le_bytes(manpower), i32::from_le_bytes(exile)])
    })
}

fn certified(
    quiet: impl Fn() -> Option<(u64, u64)>,
    acquire: impl FnOnce() -> Option<[i32; 2]>,
) -> Option<[i32; 2]> {
    let token = quiet()?;
    let value = acquire()?;
    (quiet() == Some(token)).then_some(value)
}

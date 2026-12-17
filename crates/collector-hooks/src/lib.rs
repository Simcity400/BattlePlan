use collector_primitives::clock;
use collector_status::status;

pub mod hook;

pub fn located_hook(
    base: usize,
    key: engine_sites::Rva,
) -> Result<(usize, [u8; 16]), &'static str> {
    engine_sites::hook(base, key)
        .and_then(|code| Ok((code.address, code.sentinel::<16>()?)))
        .inspect_err(|cause| {
            hook::installation::refused(hook::installation::Kind::Sentinel, None, cause)
        })
}

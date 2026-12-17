
use collector_certificates::slicing;
use collector_extended_support::outcomes::failed_capture;
use collector_hooks::hook;
use collector_memory::read_accounting;
use collector_memory::terminal as allocation;
use collector_observers::opinion_changes;
use collector_primitives::clock;
use collector_primitives::country_slots as country_scale;
use collector_primitives::table_capture;
use collector_projection::table_conversion;
use collector_status::status;
use collector_timing::hook_timing;

#[cfg(all(debug_assertions, windows, target_env = "msvc", target_arch = "x86_64"))]
#[doc(hidden)]
pub mod instances;
pub mod combat_log;
pub mod combat_log_prune;
pub mod history_capture;
pub mod history_events;
pub mod history_reducer;
mod history_projection;
pub mod observer_projection;

fn located(base: usize, key: engine_sites::Rva) -> Result<(), &'static str> {
    engine_sites::hook(base, key)
        .and_then(|code| code.sentinel::<16>().map(drop))
        .inspect_err(|cause| {
            hook::installation::refused(hook::installation::Kind::Sentinel, None, cause);
        })
}

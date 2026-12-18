use collector_observers::division_panel_changes as changes;
use collector_production::production::design_changes::{
    self, Availability, Forwarder, Phase, Writer,
};
use collector_ship_models::ship_model_changes as ships;
static RECEIVER: Forwarder = Forwarder {
    call: receive,
    enabled,
};
fn enabled(availability: Availability) {
    changes::variant_availability(
        availability.stamp(),
        design_changes::availability_is_current,
    );
    ships::variant_availability(
        availability.stamp(),
        design_changes::availability_is_current,
    );
}
/// # Safety
/// `receiver` is an opaque identity in every phase: this handler uses it only as a registry key,
/// so any value, zero included, meets the contract.
unsafe fn receive(writer: Writer, receiver: usize, phase: Phase) {
    let every = !matches!(
        writer,
        Writer::RebuildStats
            | Writer::RefreshDerivedState
            | Writer::MoveAssign
            | Writer::Update
            | Writer::Publish
            | Writer::Destroy
            | Writer::Edit
    );
    match (every, phase) {
        (true, Phase::Before) => ships::variants_before(),
        (true, Phase::After) => ships::variants_after(false),
        (true, Phase::Unwound) => ships::variants_after(true),
        (false, Phase::Before) => ships::variant_before(receiver),
        (false, Phase::After) => ships::variant_after(receiver, false),
        (false, Phase::Unwound) => ships::variant_after(receiver, true),
    }
    match writer {
        Writer::Edit | Writer::Roster => return,
        Writer::SourceInvalidation
        | Writer::IdeaInvalidation
        | Writer::ProviderInvalidation
        | Writer::CountryInvalidation
        | Writer::ContentInvalidation => {
            match phase {
                Phase::Before => changes::variant_invalidation_before(),
                Phase::After => changes::variant_invalidation_after(false),
                Phase::Unwound => changes::variant_invalidation_after(true),
            }
            return;
        }
        _ => {}
    }
    match phase {
        Phase::Before => {
            changes::variant_before(receiver);
            if matches!(writer, Writer::MoveAssign | Writer::Destroy) {
                changes::variant_retiring(receiver);
            }
        }
        Phase::After => changes::variant_after(receiver, false),
        Phase::Unwound => changes::variant_after(receiver, true),
    }
}
pub struct Registration;
pub(crate) fn attach() -> Registration {
    design_changes::forwarder(Some(&RECEIVER));
    Registration
}
impl Drop for Registration {
    fn drop(&mut self) {
        design_changes::forwarder(None);
    }
}

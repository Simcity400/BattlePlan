use super::*;
use engine_native::cgame_state;
use engine_native_memory::memory::SliceMemory;
use engine_native_naval::{cstrategic_navy, cstrategic_navy_manager};

fn empty_navy(capture: &mut Captured, hour: Option<i32>) {
    let mut bytes = vec![0; 0x4000];
    let pointer = |bytes: &mut [u8], address: usize, value: usize| {
        bytes[address..address + 8].copy_from_slice(&(value as u64).to_le_bytes());
    };
    pointer(
        &mut bytes,
        0x1000 + cgame_state::STRATEGIC_NAVY_MANAGER,
        0x2000,
    );
    pointer(&mut bytes, 0x2000, cstrategic_navy_manager::VTABLE_RVA.0);
    pointer(&mut bytes, 0x2000 + cstrategic_navy_manager::NAVIES, 0x2100);
    bytes[0x2010..0x2014].copy_from_slice(&1_u32.to_le_bytes());
    bytes[0x2014..0x2018].copy_from_slice(&1_u32.to_le_bytes());
    pointer(&mut bytes, 0x2100, 0x3000);
    pointer(&mut bytes, 0x3000, cstrategic_navy::VTABLE_RVA.0);
    pointer(
        &mut bytes,
        0x3000 + cstrategic_navy::SECONDARY,
        cstrategic_navy::SECONDARY_VTABLE_RVA.0,
    );
    pointer(
        &mut bytes,
        0x3000 + engine_naval_history::country_naval_movement_inputs::MANAGER,
        0x2000,
    );
    let memory = SliceMemory {
        base: 0,
        bytes: &bytes,
    };
    let mut navies = naval::Captured::new(naval::Capacities::default());
    let mut reader = navies.begin(&memory, 0, 0x1000, hour, capture.launch_sources_mut());
    navies.finish();
    reader.clear();
}

#[test]
fn packet_projection_keeps_independent_vectors_and_refuses_without_hour() {
    let mut capture = Captured::vacant();
    capture.reserved.outcome = Outcome::Rows { len: 1 };
    capture.launch_state_result = Err("test state roster refusal");
    empty_navy(&mut capture, Some(71));
    let TableView::Complete(replay_data::rows::TableRows::ReservedCountryNaming(rows)) =
        capture.reserved_table(None)
    else {
        panic!("healthy naming prefix");
    };
    let replay_data::rows::Recorded::Value(Some(packet)) = &rows[0].launch_sources else {
        panic!("current packet");
    };
    assert_eq!(packet.sample_hour, replay_data::rows::PacketHour::Host);
    assert_eq!(
        packet.naval_bases,
        replay_data::rows::LaunchNavalBases::Bases(vec![])
    );
    assert!(packet.owned_states.is_none());
    capture.launch_state_result = Ok(0);
    let packet = capture.launch_projection().unwrap().unwrap();
    assert_eq!(
        (packet.naval_bases, packet.owned_states),
        (
            replay_data::rows::LaunchNavalBases::Bases(vec![]),
            Some(vec![])
        )
    );
    empty_navy(&mut capture, None);
    assert!(capture.launch_projection().unwrap().is_none());
}

#[test]
fn healthy_internal_launch_cannot_publish_after_mandatory_naming_failure() {
    let mut capture = Captured::vacant();
    capture.launch_state_result = Ok(0);
    empty_navy(&mut capture, Some(71));
    assert!(capture.launch_projection().unwrap().is_some());
    capture.reserved.outcome = Outcome::Unavailable {
        reason: "test mandatory naming refusal",
    };
    assert!(matches!(
        capture.reserved_table(None),
        TableView::Unavailable { .. }
    ));
}

use super::*;
fn manpower_fixture(values: &[i32]) -> PresentationMemory {
    let mut source = presentation_fixture();
    source
        .bytes
        .resize(source.bytes.len().max(0x16000 + values.len() * 8), 0);
    array(
        &mut source.bytes,
        A1 + carmy::MANPOWER_DATA,
        0x16000,
        values.len() as u32,
    );
    for (index, &value) in values.iter().enumerate() {
        p32(&mut source.bytes, 0x16000 + index * 8, 0xfeed_beef);
        p32(&mut source.bytes, 0x16004 + index * 8, value as u32);
    }
    p64(
        &mut source.bytes,
        A1 + carmy::EXPERIENCE,
        values.len() as u64 * 150,
    );
    source
}

fn packet(manpower: usize) -> carmy::StatusPacket {
    carmy::StatusPacket::with_capacities(carmy::StatusCapacities {
        membership: crate::corders_group_member::MembershipCapacity {
            queries: 2,
            groups: 1,
            ..Default::default()
        },
        manpower,
        thresholds: 3,
        modifiers: engine_native_parts::modifier_accumulator::SnapshotCapacity {
            nodes: 2,
            entries: 1,
        },
        ..carmy::StatusCapacities::new(2)
    })
    .unwrap()
}

#[test]
fn unavailable_air_supply_is_local_to_the_noncore_movement_operand() {
    let source = manpower_fixture(&[1; 2]);
    for (exiled, bypass) in [(0, 0), (1, 0), (0, 1)] {
        let mut seed = carmy::DivisionSeed {
            pointer: A1,
            division: presentation_source()[0].division,
            ..Default::default()
        };
        carmy::capture_division_seeds(&source, std::slice::from_mut(&mut seed));
        seed.air_supply = None;
        seed.exiled = Some(exiled);
        seed.noncore_supply_bypass = Some(bypass);
        let mut packet = packet(65);
        let outcome = packet.capture_holding(
            &source,
            0,
            GS,
            &[seed],
            Outcome::Rows { len: 1 },
            &[],
            &[],
        );
        assert_eq!(outcome, Outcome::Rows { len: 1 });
        assert_eq!(packet.units[0].air_supply, None);
        let mut rows = [carmy::StatusRow::default()];
        assert_eq!(
            carmy::project_status(&packet, &mut rows),
            Outcome::Rows { len: 1 }
        );
        assert_ne!(
            rows[0].move_flags & carmy::StatusRow::MOVE_NONCORE_AIR_REFUSED,
            0
        );
    }
}

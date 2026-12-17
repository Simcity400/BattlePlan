use super::*;

const ZERO_NAVY: usize = 0x18000;
const LAUNCH_HEADER: usize = 0x18;
const LAUNCH_POINTERS: usize = 0x17200;

fn launch_world() -> TestMemory {
    let mut memory = world();
    pointer(&mut memory.bytes, 0xa100, ZERO_NAVY);
    pointer(&mut memory.bytes, ZERO_NAVY, cstrategic_navy::VTABLE_RVA.0);
    pointer(
        &mut memory.bytes,
        ZERO_NAVY + cstrategic_navy::SECONDARY,
        cstrategic_navy::SECONDARY_VTABLE_RVA.0,
    );
    pointer(&mut memory.bytes, ZERO_NAVY + native::MANAGER, MANAGER);
    word(
        &mut memory.bytes,
        ZERO_NAVY + engine_native_parts::cnaval_base_layout::HOLDER_COUNTRY,
        999,
    );
    header(
        &mut memory.bytes,
        ZERO_NAVY + LAUNCH_HEADER,
        LAUNCH_POINTERS,
        3,
    );
    for (object, id) in [(0x17080, (-1_i32) as u32), (0x17100, 0)] {
        pointer(&mut memory.bytes, object, engine_native_parts::cnaval_base_layout::VTABLE_RVA.0);
        pointer(&mut memory.bytes, object + engine_native_parts::cnaval_base_layout::HOLDER, ZERO_NAVY);
        word(&mut memory.bytes, object + engine_native_parts::cnaval_base_layout::PROVINCE_ID, id);
    }
    for (ordinal, object) in [0x17080, 0x17100, 0x17080].into_iter().enumerate() {
        pointer(&mut memory.bytes, LAUNCH_POINTERS + ordinal * 8, object);
    }
    memory
}

fn words(launch: &Launch) -> Option<Vec<(i32, u32)>> {
    match launch
        .projection_launch(Some(vec![9, 3, 9]))
        .unwrap()
        .unwrap()
        .naval_bases
    {
        replay_data::rows::LaunchNavalBases::Bases(rows) => Some(
            rows.into_iter()
                .map(|row| (row.base_province as i32, row.country))
                .collect(),
        ),
        replay_data::rows::LaunchNavalBases::Unavailable => None,
        replay_data::rows::LaunchNavalBases::NativeNull => {
            panic!("expected a list or read refusal")
        }
    }
}

fn launch_capacity() -> (Capacities, LaunchCapacities) {
    let (capacity, mut launch_capacity) = capacity();
    launch_capacity.launch_bases = 3;
    (capacity, launch_capacity)
}

#[test]
fn unreadable_countries_short_physical_arenas_or_area_faults_cannot_suppress_launch_zero() {
    for scenario in 0..4 {
        let mut memory = launch_world();
        let (mut capacity, launch_capacity) = launch_capacity();
        match scenario {
            1 => {
                for table in [cgame_state::COUNTRIES, cgame_state::COUNTRY_LINKS] {
                    pointer(&mut memory.bytes, STATE + table, usize::MAX);
                }
            }
            2 => capacity = Capacities::default(),
            3 => memory.fault = Some(PROVINCES[0]),
            _ => {}
        }
        let mut captured = Captured::new(capacity);
        let mut launch = Launch::new(launch_capacity);
        pass(&mut captured, &mut launch, &memory, Some(71));
        assert_eq!(words(&launch), Some(vec![(-1, 999), (0, 999), (-1, 999)]));
        assert_eq!(
            launch
                .projection_launch(Some(vec![9, 3, 9]))
                .unwrap()
                .unwrap()
                .owned_states,
            Some(vec![9, 3, 9])
        );
        assert_eq!(launch.launch_sample_hour(), Some(71));
        assert_eq!(memory.count(0xa100), 1);
    }
}

#[test]
fn native_null_projection_is_fresh_and_distinct_from_lists_and_read_faults() {
    use replay_data::rows::LaunchNavalBases;

    let mut memory = launch_world();
    let (capacity, launch_capacity) = launch_capacity();
    let mut captured = Captured::new(capacity);
    let mut launch = Launch::new(launch_capacity);
    for hour in 71..=74 {
        if hour == 72 {
            pointer(&mut memory.bytes, 0xa100, 0);
        } else if hour == 73 {
            memory.fault = Some(0xa100);
        } else if hour == 74 {
            memory.fault = None;
            pointer(&mut memory.bytes, 0xa100, ZERO_NAVY);
            header(&mut memory.bytes, ZERO_NAVY + LAUNCH_HEADER, 0, 0);
        }
        memory.calls.borrow_mut().clear();
        pass(&mut captured, &mut launch, &memory, Some(hour));
        let packet = launch
            .projection_launch(Some(vec![9, 3, 9]))
            .unwrap()
            .unwrap();
        assert_eq!(packet.sample_hour, replay_data::rows::PacketHour::Host);
        assert_eq!(packet.owned_states, Some(vec![9, 3, 9]));
        match hour {
            71 => assert!(
                matches!(packet.naval_bases, LaunchNavalBases::Bases(bases) if bases.len() == 3)
            ),
            72 => {
                assert_eq!(packet.naval_bases, LaunchNavalBases::NativeNull);
                assert_eq!(launch.required().launch_bases, 0);
                assert_eq!(launch.launch_bases.len, 0);
                assert_eq!(memory.count(ZERO_NAVY + LAUNCH_HEADER), 0);
            }
            73 => assert_eq!(packet.naval_bases, LaunchNavalBases::Unavailable),
            74 => assert_eq!(packet.naval_bases, LaunchNavalBases::Bases(vec![])),
            _ => unreachable!(),
        }
        assert_eq!(memory.count(0xa100), 1);
    }
    launch.reset();
    assert!(launch.projection_launch(None).unwrap().is_none());
}

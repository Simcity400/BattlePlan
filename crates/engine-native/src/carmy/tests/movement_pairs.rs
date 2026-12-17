use super::*;

fn staging(paths: usize) -> Vec<u8> {
    Vec::with_capacity(paths * 4)
}





#[cfg(all(windows, target_env = "msvc"))]
#[test]
fn native_pairs_keep_ordered_failure_prefixes() {
    use engine_native_memory::cpdx_array::Array;
    let memory = unsafe { engine_native_memory::memory::LiveMemory::new() };
    let values = [3_u32, 9, 27];
    let route = Array {
        data: values.as_ptr() as usize,
        count: 3,
    };
    let bad = Array { data: 1, count: 1 };
    for (first, second, expected) in [(route, bad, [3, 9]), (bad, route, [0xdead_beef; 2])] {
        let mut path = [0xdead_beef; 2];
        let mut alternate = [0xdead_beef];
        assert_eq!(
            carmy::movement_route_prefixes(
                &memory,
                first,
                second,
                &mut staging(path.len() + alternate.len()),
                &mut path,
                &mut alternate
            ),
            Err("movement route unreadable"),
        );
        assert_eq!(path, expected);
        assert_eq!(alternate, [0xdead_beef]);
    }
    let mut path = [0; 3];
    carmy::movement_route_prefixes(
        &memory,
        bad,
        route,
        &mut staging(path.len()),
        &mut [],
        &mut path,
    )
    .unwrap();
    assert_eq!(path, values);
}

#[test]
fn worker_routes_grow_from_first_and_later_mod_sized_original_seed_headers() {
    let mut source = shared_geometry_fixture();
    source.bytes.resize(0x70000, 0);
    let mut packet = carmy::MovementPacket::new(0, 0);
    for length in [50_u32, 120] {
        array(
            &mut source.bytes,
            A1 + crate::cunit::ORDINARY_ROUTE_DATA,
            0x30000,
            length,
        );
        array(
            &mut source.bytes,
            A1 + crate::cunit::ALTERNATE_ROUTE_DATA,
            0x50000,
            length,
        );
        for index in 0..length {
            p32(&mut source.bytes, 0x30000 + index as usize * 4, 1);
            p32(&mut source.bytes, 0x50000 + index as usize * 4, 77 + index);
        }
        let mut seeds = [carmy::DivisionSeed {
            pointer: A1,
            division: presentation_source()[0].division,
            ..Default::default()
        }];
        carmy::capture_division_seeds(&source, &mut seeds);
        let mut geometry = cprovince::GeometryPacket::default();
        geometry.begin(&source, 0, GS).unwrap();
        let outcome = carmy::capture_movement_inputs(
            &source,
            0,
            GS,
            &seeds,
            Outcome::Rows { len: 1 },
            &mut geometry,
            &mut packet,
        );
        assert_eq!(outcome.outcome, Outcome::Rows { len: 1 });
        assert_eq!(packet.paths.len(), length as usize * 2);
        assert_eq!(packet.paths[..length as usize], vec![1; length as usize]);
        assert_eq!(
            packet.paths[length as usize..],
            (77..77 + length).collect::<Vec<_>>()
        );
        packet.clear();
    }
}

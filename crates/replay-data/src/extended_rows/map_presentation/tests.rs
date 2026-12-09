use super::*;

#[test]
fn weather_suspension_none_is_distinct_from_zero_and_opaque_tags_are_strict() {
    let before = SimulationFeatureRow {
        dlc_mask: 0x1234,
        human_ai: 7,
        weather_suspend: crate::rows::Recorded::Value(None),
        ..Default::default()
    };
    let after = SimulationFeatureRow {
        weather_suspend: crate::rows::Recorded::Value(Some([0, 0])),
        ..before
    };
    let delta = after.delta(Some(&before)).unwrap().unwrap();
    assert_eq!(delta.mask, 1 << 2);
    assert_eq!(
        SimulationFeatureRow::apply_delta(&delta, Some(before)).unwrap(),
        after
    );
    let mut bytes = Vec::new();
    after.encode_fields(&mut bytes).unwrap();
    assert_eq!(
        SimulationFeatureRow::decode_fields(0, &mut Decoder::new(&bytes)).unwrap(),
        after
    );
    let tag = bytes.len() - 4;
    bytes[tag] = 2;
    assert!(SimulationFeatureRow::decode_fields(0, &mut Decoder::new(&bytes)).is_err());
    bytes[tag] = 1;
    bytes.pop();
    assert!(SimulationFeatureRow::decode_fields(0, &mut Decoder::new(&bytes)).is_err());
}

#[test]
fn task_force_supply_suffix_keeps_signed_inputs_and_independent_origin_refusal() {
    let previous = TaskForceCounterInputRow {
        task_force: u64::MAX,
        repair_last_mission: i32::MIN,
        name: Some(vec![0xff, 0]).into(),
        supply: None.into(),
        ..Default::default()
    };
    let pack = UnitSupplyInputs {
        asked: i64::MIN,
        received: i64::MAX,
        from_state: -1_000,
        air_drops: 0,
        disruption: -7_000,
        division_demand: UnitSupplyDemand {
            count: i32::MIN,
            value: i64::MAX,
        },
        airplane_demand: UnitSupplyDemand {
            count: 0,
            value: i64::MIN,
        },
        ship_demand: UnitSupplyDemand {
            count: i32::MAX,
            value: -1_000,
        },
        origins: Some(vec![
            UnitSupplyOrigin {
                province: -3,
                requested: i64::MIN,
                received: 0,
            },
            UnitSupplyOrigin {
                province: -3,
                requested: 0,
                received: i64::MAX,
            },
        ]),
    };
    for supply in [
        None,
        Some(pack.clone()),
        Some(UnitSupplyInputs {
            origins: None,
            ..pack
        }),
    ] {
        let row = TaskForceCounterInputRow {
            supply: supply.into(),
            ..previous.clone()
        };
        let mut bytes = Vec::new();
        row.encode_fields(&mut bytes).unwrap();
        let mut input = Decoder::new(&bytes);
        assert_eq!(
            TaskForceCounterInputRow::decode_fields(row.key(), &mut input).unwrap(),
            row
        );
        input.finish().unwrap();
        if row != previous {
            for (old, new) in [(&previous, &row), (&row, &previous)] {
                let delta = new.delta(Some(old)).unwrap().unwrap();
                assert_eq!(delta.mask, 1 << 11);
                assert_eq!(delta.apply(Some(old.clone())).unwrap(), *new);
            }
        }
    }
}

#[test]
fn pride_name_suffix_preserves_empty_bytes_and_clears_without_changing_handle() {
    let previous = CountryCounterInputRow {
        forward_visibility: crate::rows::Recorded::Value(None),
        country: u32::MAX,
        pride_of_the_fleet: u64::MAX,
        pride_name: None.into(),
        ..Default::default()
    };
    for name in [Vec::new(), vec![0xff, 0, b'N']] {
        let row = CountryCounterInputRow {
            pride_name: Some(name).into(),
            ..previous.clone()
        };
        let mut bytes = Vec::new();
        row.encode_fields(&mut bytes).unwrap();
        let mut input = Decoder::new(&bytes);
        assert_eq!(
            CountryCounterInputRow::decode_fields(row.key(), &mut input).unwrap(),
            row
        );
        input.finish().unwrap();
        for (old, new) in [(&previous, &row), (&row, &previous)] {
            let delta = new.delta(Some(old)).unwrap().unwrap();
            assert_eq!(delta.mask, 1 << 15);
            assert_eq!(delta.apply(Some(old.clone())).unwrap(), *new);
        }
    }
}




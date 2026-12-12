use super::*;
use crate::value::Value;

fn native() -> DivisionSupplyFooter {
    DivisionSupplyFooter {
        asked: 123_456,
        received: 1_499,
        from_state: 1_500,
        air_drops: 3,
        disruption: -4,
        division_demand: UnitSupplyDemand {
            count: 7,
            value: 2_500,
        },
        airplane_demand: UnitSupplyDemand {
            count: -1,
            value: 0,
        },
        ship_demand: UnitSupplyDemand {
            count: i32::MIN,
            value: i64::MAX,
        },
        origins: Some(vec![
            UnitSupplyOrigin {
                province: 5,
                requested: 10_499,
                received: 4_999,
            },
            UnitSupplyOrigin {
                province: 5,
                requested: -1,
                received: 0,
            },
        ]),
    }
}

fn displayed() -> DivisionSupplyFooter {
    DivisionSupplyFooter {
        asked: 123_000,
        received: 1_000,
        from_state: 2_000,
        air_drops: 1_000,
        disruption: -1_000,
        division_demand: UnitSupplyDemand {
            count: 7,
            value: 3_000,
        },
        airplane_demand: UnitSupplyDemand {
            count: -1,
            value: 0,
        },
        ship_demand: UnitSupplyDemand {
            count: i32::MIN,
            value: i64::MAX,
        },
        origins: Some(vec![
            UnitSupplyOrigin {
                province: 5,
                requested: 10_000,
                received: 5_000,
            },
            UnitSupplyOrigin {
                province: 5,
                requested: -1_000,
                received: 0,
            },
        ]),
    }
}

fn status(supply: Option<DivisionSupplyFooter>) -> DivisionStatusRow {
    DivisionStatusRow {
        division: 0x1234_5678_0000_0035,
        supply: Recorded::Value(supply),
        ..Default::default()
    }
}

fn stored_payload(row: &DivisionStatusRow) -> Vec<u8> {
    let mut bytes = Vec::new();
    encode_row(row, 0, &mut bytes).unwrap();
    let mut input = Decoder::new(&bytes);
    input.varint().unwrap();
    for (index, kind) in DivisionStatusRow::SCHEMA.iter().enumerate() {
        let field = kind.decode(&mut input).unwrap();
        if index == 19 {
            let Field::Opaque(Opaque::Encoded(payload, _)) = field else {
                panic!("DivisionStatus.supply is not Opaque");
            };
            return payload.to_vec();
        }
    }
    unreachable!("DivisionStatus has field 19")
}

#[test]
fn division_supply_footer_rounds_to_the_printed_hundredth() {
    let mut row = status(Some(native()));
    assert!(row.has_display_steps());
    row.round_to_display();
    assert_eq!(row, status(Some(displayed())));
    row.round_to_display();
    assert_eq!(row, status(Some(displayed())), "rounding is idempotent");
    assert_eq!(
        DivisionSupplyFooter::STEP.describe(),
        "0.01 (fixed5, half away from zero, nonzero kept)"
    );
}

#[test]
fn division_supply_footer_stores_hundredths_and_round_trips() {
    let exact = stored_payload(&status(Some(native())));
    assert_eq!(exact, stored_payload(&status(Some(displayed()))));
    let mut expected = vec![1];
    for units in [123_i64, 122, 2, 1, -1] {
        expected.extend(units.to_le_bytes());
    }
    expected.extend(7_i32.to_le_bytes());
    expected.extend(3_i64.to_le_bytes());
    assert_eq!(&exact[..expected.len()], expected.as_slice());

    for supply in [Some(displayed()), None] {
        let row = status(supply);
        let mut bytes = Vec::new();
        encode_row(&row, 0, &mut bytes).unwrap();
        let mut input = Decoder::new(&bytes);
        assert_eq!(decode_row::<DivisionStatusRow>(0, &mut input).unwrap(), row);
        input.finish().unwrap();
    }
}

#[test]
fn an_unchanged_division_supply_footer_writes_no_change() {
    let previous = status(Some(displayed()));
    let mut drifted = status(Some(DivisionSupplyFooter {
        asked: 123_499,
        received: 501,
        origins: Some(vec![
            UnitSupplyOrigin {
                province: 5,
                requested: 9_500,
                received: 5_499,
            },
            UnitSupplyOrigin {
                province: 5,
                requested: -499,
                received: 0,
            },
        ]),
        ..native()
    }));
    drifted.round_to_display();
    assert_eq!(drifted, previous);
    assert!(
        !drifted
            .encode_change(Some(&previous), 0, &mut Vec::new())
            .unwrap()
    );
    let mut moved = previous.clone();
    if let Recorded::Value(Some(footer)) = &mut moved.supply {
        footer.received = 2_000;
    }
    let delta = moved.delta(Some(&previous)).unwrap().unwrap();
    assert_eq!(delta.mask, 1 << 19);
    assert_eq!(delta.apply(Some(previous)).unwrap(), moved);
}

fn encoded(footer: &DivisionSupplyFooter) -> Vec<u8> {
    let mut bytes = Vec::new();
    Value::encode(footer, &mut bytes).unwrap();
    bytes
}


#[test]
fn earlier_provisional_captures_decode_their_received_amounts_exactly() {
    for footer in [
        displayed(),
        DivisionSupplyFooter {
            origins: None,
            ..displayed()
        },
    ] {
        let mut earlier = Vec::new();
        Value::encode(&UnitSupplyInputs::from(footer.clone()), &mut earlier).unwrap();
        let current = encoded(&footer);
        assert_eq!(earlier.len(), current.len());
        assert_ne!(earlier, current);
        assert_eq!(earlier[76] | 2, current[76]);
        let mut input = Decoder::new(&earlier);
        assert_eq!(
            <DivisionSupplyFooter as Value>::decode(&mut input).unwrap(),
            footer
        );
        input.finish().unwrap();
        let mut input = Decoder::new(&current);
        let error = <UnitSupplyInputs as Value>::decode(&mut input).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
        assert_eq!(error.to_string(), "invalid nested option tag");
    }
}

#[test]
fn every_amount_pair_round_trips_through_its_shortfall() {
    let step = DivisionSupplyFooter::STEP;
    let amounts = [
        i64::MIN,
        i64::MIN + 1,
        i64::MIN + 2,
        -1_000,
        -1,
        0,
        1,
        500,
        2_000,
        i64::MAX - 1,
        i64::MAX,
    ]
    .map(|amount| step.round(amount));
    for asked in amounts {
        for received in amounts {
            let footer = DivisionSupplyFooter {
                asked,
                received,
                origins: Some(vec![
                    UnitSupplyOrigin {
                        province: -1,
                        requested: asked,
                        received,
                    },
                    UnitSupplyOrigin {
                        province: 7,
                        requested: received,
                        received: asked,
                    },
                ]),
                ..displayed()
            };
            let bytes = encoded(&footer);
            assert_eq!(bytes.len(), Value::encoded_bytes(&footer).unwrap());
            assert_eq!(
                bytes[8..16],
                step.units(asked)
                    .wrapping_sub(step.units(received))
                    .to_le_bytes(),
                "{asked} {received}"
            );
            let mut input = Decoder::new(&bytes);
            assert_eq!(
                <DivisionSupplyFooter as Value>::decode(&mut input).unwrap(),
                footer,
                "{asked} {received}"
            );
            input.finish().unwrap();
        }
    }
}




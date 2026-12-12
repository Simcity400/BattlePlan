use super::*;
use crate::value::Value;

fn samples() -> [i64; 24] {
    std::array::from_fn(|slot| match slot {
        0 => i64::MAX,
        1 => 3,
        2 => -1,
        slot => slot as i64 * 100_003,
    })
}

fn side(sum: i64, count: u32) -> LandCombatSideDetails {
    LandCombatSideDetails {
        committed: vec![0x8000_0041_0000_0001, 2, 3],
        tactic_id: 3,
        damage: [7, -7],
        organisation_loss_sum: sum,
        organisation_loss_count: count,
        commander: 0x8000_0041_0000_0035,
        ..LandCombatSideDetails::default()
    }
}

fn encoded(side: &LandCombatSideDetails) -> Vec<u8> {
    let mut bytes = Vec::new();
    Value::encode(side, &mut bytes).unwrap();
    assert_eq!(bytes.len(), Value::encoded_bytes(side).unwrap());
    bytes
}

fn decoded(bytes: &[u8], format: u16) -> LandCombatSideDetails {
    let mut input = Decoder::new(bytes);
    input.format = format;
    let side = <LandCombatSideDetails as Value>::decode(&mut input).unwrap();
    input.finish().unwrap();
    side
}

#[test]
fn the_loss_sum_wraps_as_the_survival_estimate_adds() {
    let expected = (3..24).fold(i64::MAX.wrapping_add(3).wrapping_sub(1), |sum, slot| {
        sum.wrapping_add(slot as i64 * 100_003)
    });
    assert_eq!(LandCombatSideDetails::loss_sum(&samples()), expected);
    let mut edge = [0; 24];
    edge[0] = i64::MAX;
    edge[1] = 1;
    assert_eq!(LandCombatSideDetails::loss_sum(&edge), i64::MIN);
    assert_eq!(LandCombatSideDetails::loss_sum(&[0; 24]), 0);
}


#[test]
fn any_sum_count_and_committed_list_round_trips() {
    for sum in [i64::MIN, i64::MIN + 1, -1, 0, 1, i64::MAX] {
        for count in [0, 23, 24, 1_000, u32::MAX] {
            for committed in [Vec::new(), vec![u64::MAX; 40]] {
                let side = LandCombatSideDetails {
                    committed,
                    ..side(sum, count)
                };
                let bytes = encoded(&side);
                assert!(u32::from_le_bytes(bytes[..4].try_into().unwrap()) > u32::MAX / 2);
                assert_eq!(
                    decoded(&bytes, crate::FORMAT_VERSION),
                    side,
                    "{sum} {count}"
                );
            }
        }
    }
}

#[test]
fn a_reader_older_than_the_sum_refuses_a_marked_side() {
    let bytes = encoded(&side(5, 30));
    let mut input = Decoder::new(&bytes);
    let error = <Vec<u64> as Value>::decode(&mut input).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    assert_eq!(
        error.to_string(),
        "nested collection length exceeds remaining payload"
    );
}

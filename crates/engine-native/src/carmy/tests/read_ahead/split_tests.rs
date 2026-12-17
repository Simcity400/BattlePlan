use super::*;
use carmy::{StatusPacket, StatusPart};

struct Fault<'a> {
    source: &'a PresentationMemory,
    address: Option<usize>,
}
impl Memory for Fault<'_> {
    fn copy(&self, address: usize, output: &mut [u8]) -> bool {
        !self
            .address
            .is_some_and(|at| address <= at && at - address < output.len())
            && self.source.copy(address, output)
    }
}

fn serial(
    memory: &impl Memory,
    seeds: &[carmy::DivisionSeed],
    outcome: Outcome,
    held: &[Option<engine_native_parts::csub_unit_definition::DivisionMaxima>],
) -> (StatusPacket, Vec<carmy::StatusRow>, u64) {
    let mut packet = StatusPacket::new(seeds.len()).unwrap();
    packet.capture_holding(memory, 0, GS, seeds, outcome, held, &[]);
    let refused = packet.capture_movement_organisation(memory, 0, GS, seeds);
    let mut rows = vec![carmy::StatusRow::default(); seeds.len()];
    let outcome = packet.project(&mut rows);
    rows.truncate(outcome.len());
    (packet, rows, refused)
}

fn split_hour(
    memory: &(impl Memory + Sync),
    seeds: &[carmy::DivisionSeed],
    source: Outcome,
    held: &[Option<engine_native_parts::csub_unit_definition::DivisionMaxima>],
    packet: &mut StatusPacket,
    parts: &mut [StatusPart],
) -> (Vec<carmy::StatusRow>, u64, u64) {
    let growths_before = engine_allocation::growths();
    packet.prepare_holding(memory, 0, GS, seeds, source, held, &[]);
    let admitted = packet.prepared_units();
    let count = parts.len();
    for (index, part) in parts.iter_mut().enumerate() {
        part.range = admitted * index / count..admitted * (index + 1) / count;
    }
    let part_growths = std::thread::scope(|scope| {
        let jobs: Vec<_> = parts
            .iter_mut()
            .rev()
            .map(|part| {
                let packet = &*packet;
                scope.spawn(move || {
                    let before = engine_allocation::growths();
                    part.capture(memory, 0, GS, seeds, packet);
                    engine_allocation::growths() - before
                })
            })
            .collect();
        jobs.into_iter().map(|job| job.join().unwrap()).sum::<u64>()
    });
    let refused = parts.iter().map(|part| part.organisation_refused).sum();
    packet.stitch_status_parts(parts);
    let mut rows = vec![carmy::StatusRow::default(); seeds.len()];
    let outcome = packet.project(&mut rows);
    rows.truncate(outcome.len());
    (
        rows,
        refused,
        engine_allocation::growths() - growths_before + part_growths,
    )
}

fn assert_same(
    memory: &(impl Memory + Sync),
    seeds: &[carmy::DivisionSeed],
    source: Outcome,
    held: &[Option<engine_native_parts::csub_unit_definition::DivisionMaxima>],
) {
    let (expected, rows, refused) = serial(memory, seeds, source, held);
    for count in [1, 2, 3, 7, 15, 23] {
        let mut packet = StatusPacket::new(seeds.len()).unwrap();
        let mut parts: Vec<_> = (0..count).map(|_| StatusPart::vacant()).collect();
        let mut warmed = None;
        for hour in 0..4 {
            let actual = split_hour(memory, seeds, source, held, &mut packet, &mut parts);
            assert_eq!(
                packet.outcome(),
                expected.outcome(),
                "parts={count}, hour={hour}"
            );
            assert_eq!(actual.0, rows, "parts={count}, hour={hour}");
            assert_eq!(actual.1, refused, "parts={count}, hour={hour}");
            for (index, seed) in seeds.iter().enumerate() {
                assert_eq!(
                    packet.unit_maxima(index),
                    expected.unit_maxima(index),
                    "{}",
                    seed.division
                );
            }
            for row in &actual.0 {
                assert_eq!(packet.supply_origins(row), expected.supply_origins(row));
            }
            let bytes = packet.allocated_bytes()
                + parts.iter().map(StatusPart::allocated_bytes).sum::<usize>();
            if hour >= 2 {
                assert_eq!(actual.2, 0, "steady parts must not reallocate");
                assert_eq!(
                    *warmed.get_or_insert(bytes),
                    bytes,
                    "steady parts retain their storage"
                );
            }
        }
        let demanded: Vec<_> = seeds
            .iter()
            .step_by((seeds.len() / 3).max(1))
            .map(|seed| seed.division)
            .collect();
        let (mut border_expected, _, _) = serial(memory, seeds, source, held);
        assert_eq!(
            packet.capture_border_stats(memory, 0, demanded.iter().copied()),
            border_expected.capture_border_stats(memory, 0, demanded.iter().copied()),
        );
        let mut actual = vec![carmy::StatusRow::default(); seeds.len()];
        let mut baseline = actual.clone();
        assert_eq!(
            packet.project(&mut actual),
            border_expected.project(&mut baseline)
        );
        assert_eq!(actual, baseline, "border stats join across parts");
    }
}

#[test]
fn status_split_distinct_divisions_and_countries_match_serial() {
    let (source, mut seeds, mut held) = distinct_status_world(129);
    for index in [1, 63, 64, 65, 100, 128] {
        seeds[index].stat_block = seeds[0].stat_block;
        held[index] = held[0].map(|mut value| {
            value.organisation = -17;
            value
        });
    }
    assert_same(&source, &seeds, Outcome::Rows { len: seeds.len() }, &held);
}

#[test]
fn status_split_empty_truncated_and_failed_sources_match_serial() {
    let (source, seeds, _) = distinct_status_world(65);
    assert_same(&source, &[], Outcome::Rows { len: 0 }, &[]);
    assert_same(
        &source,
        &seeds,
        Outcome::Truncated {
            len: seeds.len(),
            unread_rows: 17,
        },
        &[],
    );
    assert_same(
        &source,
        &[],
        Outcome::Unavailable {
            reason: "synthetic census failure",
        },
        &[],
    );
}

#[test]
fn status_split_failed_part_keeps_the_first_range_reason() {
    let (memory, seeds, _) = distinct_status_world(65);
    let mut packet = StatusPacket::new(seeds.len()).unwrap();
    let mut parts = [
        StatusPart::vacant(),
        StatusPart::vacant(),
        StatusPart::vacant(),
    ];
    split_hour(
        &memory,
        &seeds,
        Outcome::Rows { len: seeds.len() },
        &[],
        &mut packet,
        &mut parts,
    );
    packet.prepare_holding(
        &memory,
        0,
        GS,
        &seeds,
        Outcome::Rows { len: seeds.len() },
        &[],
        &[],
    );
    parts[2].fail("later worker failed");
    parts[1].fail("first worker failed");
    assert_eq!(
        packet.stitch_status_parts(&parts),
        Outcome::Unavailable {
            reason: "first worker failed"
        }
    );
}

#[test]
fn status_split_nonempty_supply_origins_and_footer_faults_rebase_exactly() {
    use engine_native_parts::cunit_supply_inputs as supply;
    let (mut source, mut seeds, _) = distinct_status_world(65);
    let origins = 0x4200_0000;
    let mut rows = vec![0; 2 * supply::ORIGIN_STRIDE];
    for index in 0..2 {
        p64(
            &mut rows,
            index * supply::ORIGIN_STRIDE + supply::ORIGIN_REQUESTED,
            100_003 + index as u64,
        );
        p64(
            &mut rows,
            index * supply::ORIGIN_STRIDE + supply::ORIGIN_RECEIVED,
            77_007 + index as u64,
        );
        p32(
            &mut rows,
            index * supply::ORIGIN_STRIDE + supply::ORIGIN_PROVINCE,
            17 + index as u32,
        );
    }
    source.globals.insert(origins, rows);
    array(&mut source.bytes, A1 + supply::ORIGINS, origins, 2);
    let primary = source.bytes.len();
    let prototype = source.bytes[A1..A1 + 0x6000].to_vec();
    source.bytes.extend_from_slice(&prototype);
    seeds[33].pointer = primary;
    for address in [
        None,
        Some(primary + supply::ASKED),
        Some(primary + supply::ORIGINS),
        Some(origins + supply::ORIGIN_RECEIVED),
    ] {
        let memory = Fault {
            source: &source,
            address,
        };
        let (packet, rows, _) = serial(&memory, &seeds, Outcome::Rows { len: seeds.len() }, &[]);
        assert_eq!(packet.outcome(), Outcome::Rows { len: seeds.len() });
        assert_eq!(rows.len(), seeds.len());
        assert_same(&memory, &seeds, Outcome::Rows { len: seeds.len() }, &[]);
    }
}

#[test]
fn native_border_join_before_owned_stitch_keeps_exact_rows() {
    let (memory, seeds, held) = distinct_status_world(65);
    let outcome = Outcome::Rows { len: seeds.len() };
    let (mut expected, _, _) = serial(&memory, &seeds, outcome, &held);
    let mut packet = StatusPacket::new(seeds.len()).unwrap();
    let mut parts: Vec<_> = (0..7).map(|_| StatusPart::vacant()).collect();
    split_hour(&memory, &seeds, outcome, &held, &mut packet, &mut parts);
    packet.prepare_holding(&memory, 0, GS, &seeds, outcome, &held, &[]);
    assert_eq!(packet.prepare_status_stitch(&parts), expected.outcome());
    let demanded = [seeds[1].division, seeds[33].division, seeds[64].division];
    assert_eq!(
        packet.capture_border_stats(&memory, 0, demanded),
        expected.capture_border_stats(&memory, 0, demanded)
    );
    packet.finish_status_stitch(&parts);
    let mut actual = vec![carmy::StatusRow::default(); seeds.len()];
    let mut baseline = actual.clone();
    assert_eq!(packet.project(&mut actual), expected.project(&mut baseline));
    assert_eq!(actual, baseline);
}

mod support;

use proptest::prelude::*;
use std::{fs, io::Write};
use support::{Keyed, Profile, Rng, Scratch, Table, bake_coarse, bake_fine, key, table_states};
use timeline::{Cursor, Error, Quality, Span, Writer};

const EPOCH: i32 = 43_800_000;

fn verify(path: &std::path::Path, states: &[Table]) -> Result<(), TestCaseError> {
    let mut cursor = Cursor::open(path, &key("crash"), Keyed::default()).expect("open");
    let span = cursor.span();
    let frontier = cursor.frontier();
    for hour in span.first()..=frontier.fine_through {
        let position = cursor.seek(hour).expect("seek");
        prop_assert_eq!(position.quality, Quality::Exact);
        prop_assert_eq!(cursor.state(), Some(&states[(hour - span.first()) as usize]), "hour {}", hour);
    }
    if let Some(coarse) = frontier.coarse_through {
        for day in 0..=span.day_of(coarse) {
            let hour = span.day_end(day);
            let position = cursor.seek(hour).expect("seek");
            prop_assert_eq!(position.quality, Quality::Exact);
            prop_assert_eq!(cursor.state(), Some(&states[(hour - span.first()) as usize]), "day {}", day);
        }
    }
    Ok(())
}

fn finish(writer: &mut Writer<Keyed>, states: &[Table], rng: &mut Rng) {
    bake_coarse(writer, states, writer.span().day_count(), rng, 100);
    bake_fine(writer, states, writer.span().last(), rng, 100);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn truncating_at_any_offset_resumes_to_a_correct_prefix(
        seed in any::<u64>(),
        hours in 1usize..700,
        profile in (1usize..40, 1usize..5, 0u64..1000).prop_map(|(rows, columns, change)| Profile {
            rows, columns, change_per_mille: change, rows_per_change: 3, churn_per_mille: 100,
        }),
        coarse_share in 0u32..=100,
        cuts in proptest::collection::vec(any::<u64>(), 12),
    ) {
        let scratch = Scratch::new("truncate");
        let path = scratch.file("full.bptl");
        let first = EPOCH + 24 * 3 + (seed % 24) as i32;
        let span = Span::new(first, first + hours as i32 - 1).expect("span");
        let states = table_states(seed, profile, hours);
        let mut rng = Rng(seed);
        let mut writer = Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
        let initial_end = fs::metadata(&path).expect("metadata").len() as usize;
        bake_coarse(&mut writer, &states, span.day_count() * coarse_share / 100, &mut rng, 150);
        bake_fine(&mut writer, &states, span.last(), &mut rng, 80);
        let full = writer.close().expect("close");
        let bytes = fs::read(&path).expect("read");
        let mut offsets: Vec<usize> = cuts.iter().map(|cut| (*cut % (bytes.len() as u64 + 1)) as usize).collect();
        offsets.extend([0, 1, 255, 256, bytes.len() - 1, bytes.len()]);
        for cut in offsets {
            let cut_path = scratch.file(&format!("cut-{cut}.bptl"));
            fs::write(&cut_path, &bytes[..cut]).expect("write prefix");
            match Writer::resume(&cut_path, &key("crash"), Keyed::default()) {
                Ok(mut resumed) => {
                    let frontier = resumed.frontier();
                    prop_assert!(frontier.fine_through <= full.fine_through);
                    prop_assert!(frontier.coarse_through <= full.coarse_through);
                    verify(&cut_path, &states)?;
                    finish(&mut resumed, &states, &mut rng);
                    prop_assert_eq!(resumed.close().expect("close").fine_through, full.fine_through);
                    verify(&cut_path, &states)?;
                }
                Err(Error::Corrupt(_) | Error::Mismatch(_)) => prop_assert!(cut < initial_end, "cut {cut} of {}", bytes.len()),
                Err(error) => prop_assert!(false, "cut {cut}: {error}"),
            }
        }
    }

    #[test]
    fn a_crash_keeps_the_last_commit_and_ignores_torn_bytes(
        seed in any::<u64>(),
        hours in 30usize..600,
        tear_current in any::<bool>(),
        garbage in proptest::collection::vec(any::<u8>(), 0..300),
    ) {
        let scratch = Scratch::new("torn");
        let path = scratch.file("t.bptl");
        let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
        let profile = Profile { rows: 20, columns: 3, change_per_mille: 700, rows_per_change: 2, churn_per_mille: 50 };
        let states = table_states(seed, profile, hours);
        let mut rng = Rng(seed);
        let mut writer = Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
        let middle = span.first() + hours as i32 / 3;
        bake_fine(&mut writer, &states, middle, &mut rng, 30);
        let before = writer.commit().expect("commit");
        bake_fine(&mut writer, &states, middle + hours as i32 / 3, &mut rng, 0);
        let committed = writer.commit().expect("commit");
        bake_fine(&mut writer, &states, span.last(), &mut rng, 0);
        drop(writer);
        let mut file = fs::OpenOptions::new().append(true).open(&path).expect("open");
        file.write_all(&garbage).expect("garbage tail");
        drop(file);
        let mut bytes = fs::read(&path).expect("read");
        let slots = [64usize, 128];
        let seq_slot = |bytes: &[u8], at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("seq"));
        let newest = if seq_slot(&bytes, 64) > seq_slot(&bytes, 128) { 64 } else { 128 };
        let torn = if tear_current { newest } else { slots[usize::from(newest == 64)] };
        for (index, byte) in bytes[torn + 20..torn + 50].iter_mut().enumerate() {
            *byte ^= 0x5a ^ index as u8;
        }
        fs::write(&path, &bytes).expect("write torn");
        let mut resumed = Writer::resume(&path, &key("crash"), Keyed::default()).expect("resume");
        let expected = if tear_current { before } else { committed };
        prop_assert_eq!(resumed.frontier(), expected);
        verify(&path, &states)?;
        finish(&mut resumed, &states, &mut rng);
        resumed.close().expect("close");
        verify(&path, &states)?;
    }
}

#[test]
fn one_writer_per_file() {
    let scratch = Scratch::new("one-writer");
    let path = scratch.file("t.bptl");
    let span = Span::new(EPOCH, EPOCH + 99).expect("span");
    let states = table_states(1, Profile { rows: 4, columns: 2, change_per_mille: 500, rows_per_change: 1, churn_per_mille: 0 }, 100);
    let writer = Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
    assert!(matches!(Writer::resume(&path, &key("crash"), Keyed::default()), Err(Error::WriterBusy)));
    assert!(matches!(
        Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]),
        Err(Error::Exists)
    ));
    drop(writer);
    let resumed = Writer::resume(&path, &key("crash"), Keyed::default()).expect("resume after the writer is gone");
    assert!(matches!(Writer::resume(&path, &key("crash"), Keyed::default()), Err(Error::WriterBusy)));
    drop(resumed);
    let leftovers = fs::read_dir(&scratch.0).expect("list").count();
    assert_eq!(leftovers, 1);
}

#[test]
fn resume_truncates_the_torn_tail_while_a_reader_has_the_file_mapped() {
    let scratch = Scratch::new("mapped-resume");
    let path = scratch.file("t.bptl");
    let hours = 24 * 20;
    let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
    let profile = Profile { rows: 30, columns: 3, change_per_mille: 800, rows_per_change: 3, churn_per_mille: 50 };
    let states = table_states(9, profile, hours);
    let mut writer = Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
    let mut rng = Rng(3);
    bake_fine(&mut writer, &states, span.first() + 200, &mut rng, 0);
    let committed = writer.commit().expect("commit");
    let mut cursor = Cursor::open(&path, &key("crash"), Keyed::default()).expect("open");
    cursor.seek(span.first() + 150).expect("seek");
    bake_fine(&mut writer, &states, span.first() + 300, &mut rng, 0);
    writer.append_day(0, Some(&states[23])).expect("coarse day");
    drop(writer);
    let mut file = fs::OpenOptions::new().append(true).open(&path).expect("open");
    file.write_all(&[7u8; 5000]).expect("garbage tail");
    drop(file);
    let mut resumed = Writer::resume(&path, &key("crash"), Keyed::default()).expect("resume");
    assert_eq!(resumed.frontier(), committed);
    bake_fine(&mut resumed, &states, span.last(), &mut rng, 20);
    resumed.close().expect("close");
    for hour in span.first()..=span.last() {
        cursor.seek(hour).expect("seek");
        assert_eq!(cursor.state(), Some(&states[(hour - span.first()) as usize]), "hour {hour}");
    }
}

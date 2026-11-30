mod support;

use proptest::prelude::*;
use std::{fs, io::Write};
use support::{Keyed, Profile, Rng, Scratch, Table, bake_coarse, bake_fine, key, table_states};
use timeline::{Codec, Cursor, Error, Quality, Span, Writer};

const EPOCH: i32 = 43_800_000;

fn verify(path: &std::path::Path, span: Span, states: &[Table]) -> Result<(), TestCaseError> {
    let mut cursor = Cursor::open(path, &key("crash"), span, Keyed::default()).expect("open");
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

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn a_file_cut_at_any_offset_is_never_read_wrong_and_resumes_only_when_whole(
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
        bake_coarse(&mut writer, &states, span.day_count() * coarse_share / 100, &mut rng, 150);
        bake_fine(&mut writer, &states, span.last(), &mut rng, 80);
        writer.close().expect("close");
        let bytes = fs::read(&path).expect("read");
        let mut offsets: Vec<usize> = cuts.iter().map(|cut| (*cut % (bytes.len() as u64 + 1)) as usize).collect();
        offsets.extend([0, 1, 255, 256, bytes.len() - 1, bytes.len()]);
        for cut in offsets {
            let cut_path = scratch.file(&format!("cut-{cut}.bptl"));
            fs::write(&cut_path, &bytes[..cut]).expect("write prefix");
            if let Ok(mut cursor) = Cursor::open(&cut_path, &key("crash"), span, Keyed::default()) {
                for hour in span.first()..=span.last() {
                    if let Ok(position) = cursor.seek(hour) {
                        prop_assert_eq!(cursor.state(), Some(&states[(position.shows - span.first()) as usize]), "cut {} hour {}", cut, hour);
                        if position.quality == Quality::Exact {
                            prop_assert_eq!(position.shows, hour, "cut {} labelled another hour exact", cut);
                        }
                    }
                }
            }
            match Writer::resume(&cut_path, &key("crash"), Keyed::default()) {
                Ok(resumed) => {
                    prop_assert_eq!(cut, bytes.len());
                    drop(resumed);
                    verify(&cut_path, span, &states)?;
                }
                Err(Error::Corrupt(_) | Error::Mismatch(_)) => prop_assert!(cut < bytes.len(), "cut {cut} of {}", bytes.len()),
                Err(error) => prop_assert!(false, "cut {cut}: {error}"),
            }
        }
    }

    #[test]
    fn a_torn_slot_makes_resume_corrupt_while_readers_keep_the_valid_commit(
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
        prop_assert!(matches!(Writer::resume(&path, &key("crash"), Keyed::default()), Err(Error::Corrupt(_))));
        let expected = if tear_current { before } else { committed };
        let cursor = Cursor::open(&path, &key("crash"), span, Keyed::default()).expect("open");
        prop_assert_eq!(cursor.frontier(), expected);
        drop(cursor);
        verify(&path, span, &states)?;
    }
}

fn append_hour(writer: &mut Writer<Keyed>, states: &[Table], hour: i32, deltas: bool) {
    let at = (hour - writer.span().first()) as usize;
    if !deltas {
        writer.append_hour(hour, Some(&states[at])).expect("append hour");
        return;
    }
    let delta = (states[at] != states[at - 1]).then(|| {
        let mut out = Vec::new();
        Keyed.encode_delta(&states[at - 1], &states[at], &mut out);
        out
    });
    writer.append_hour_delta(hour, delta.as_deref(), || states[at].clone()).expect("append hour delta");
}

fn append_day(writer: &mut Writer<Keyed>, states: &[Table], day: u32, deltas: bool) {
    let span = writer.span();
    let state = &states[(span.day_end(day) - span.first()) as usize];
    if !deltas {
        writer.append_day(day, Some(state)).expect("append day");
        return;
    }
    let previous = &states[day.checked_sub(1).map_or(0, |day| (span.day_end(day) - span.first()) as usize)];
    let delta = (state != previous).then(|| {
        let mut out = Vec::new();
        Keyed.encode_delta(previous, state, &mut out);
        out
    });
    writer.append_day_delta(day, delta.as_deref(), || state.clone()).expect("append day delta");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(16))]

    #[test]
    fn a_resume_from_any_commit_finishes_a_file_that_reads_back_on_both_paths(
        seed in any::<u64>(),
        hours in 2usize..500,
        profile in (1usize..40, 1usize..5, 0u64..1000).prop_map(|(rows, columns, change)| Profile {
            rows, columns, change_per_mille: change, rows_per_change: 3, churn_per_mille: 100,
        }),
        coarse_share in 0u32..=100,
        deltas in any::<bool>(),
    ) {
        let scratch = Scratch::new("resume-cuts");
        let path = scratch.file("full.bptl");
        let first = EPOCH + 24 * 3 + (seed % 24) as i32;
        let span = Span::new(first, first + hours as i32 - 1).expect("span");
        let states = table_states(seed, profile, hours);
        let mut rng = Rng(seed);
        let mut writer = Writer::create(&path, &key("crash"), span, Keyed, &states[0]).expect("create");
        let mut cuts = Vec::new();
        let coarse_days = span.day_count() * coarse_share / 100;
        loop {
            match (writer.next_day().filter(|&day| day < coarse_days), writer.next_hour()) {
                (Some(day), _) => append_day(&mut writer, &states, day, deltas),
                (None, Some(hour)) => append_hour(&mut writer, &states, hour, deltas),
                (None, None) => break,
            }
            if rng.chance(40) {
                let frontier = writer.commit().expect("commit");
                let cut = scratch.file(&format!("cut-{}.bptl", cuts.len()));
                fs::copy(&path, &cut).expect("the file as a crash after this commit leaves it");
                cuts.push((cut, frontier));
            }
        }
        writer.close().expect("close");
        verify(&path, span, &states)?;
        for (cut, frontier) in cuts {
            let mut resumed = Writer::resume(&cut, &key("crash"), Keyed).expect("resume");
            prop_assert_eq!(resumed.frontier(), frontier);
            while let Some(day) = resumed.next_day() {
                append_day(&mut resumed, &states, day, deltas);
            }
            while let Some(hour) = resumed.next_hour() {
                append_hour(&mut resumed, &states, hour, deltas);
            }
            resumed.close().expect("close");
            verify(&cut, span, &states)?;
            let mut cursor = Cursor::open(&cut, &key("crash"), span, Keyed).expect("open");
            prop_assert!(cursor.verify_chain().is_ok());
        }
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
fn resume_truncates_the_torn_tail_while_a_following_reader_is_open() {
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
    let mut cursor = Cursor::open(&path, &key("crash"), span, Keyed::default()).expect("open");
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

#[test]
fn a_key_too_long_to_read_back_is_refused_at_creation() {
    let scratch = Scratch::new("long-key");
    let path = scratch.file("t.bptl");
    let long = timeline::CacheKey::new(b"recording".to_vec(), 1, timeline::ViewKey::new("p").param("x", "a".repeat(1 << 20)), 1);
    let span = Span::new(EPOCH, EPOCH + 23).expect("span");
    let initial = table_states(1, Profile { rows: 2, columns: 1, change_per_mille: 0, rows_per_change: 1, churn_per_mille: 0 }, 1);
    assert!(matches!(Writer::create(&path, &long, span, Keyed::default(), &initial[0]), Err(Error::Mismatch(_))));
    assert_eq!(fs::read_dir(&scratch.0).expect("list").count(), 0, "nothing is left behind");
}

#[test]
fn a_damaged_initial_state_is_refused_on_resume() {
    let scratch = Scratch::new("initial");
    let path = scratch.file("t.bptl");
    let span = Span::new(EPOCH, EPOCH + 24 * 40 - 1).expect("span");
    let profile = Profile { rows: 30, columns: 3, change_per_mille: 900, rows_per_change: 4, churn_per_mille: 50 };
    let states = table_states(41, profile, 24 * 40);
    let mut writer = Writer::create(&path, &key("initial"), span, Keyed::default(), &states[0]).expect("create");
    let mut rng = Rng(6);
    bake_coarse(&mut writer, &states, span.day_count(), &mut rng, 100);
    bake_fine(&mut writer, &states, span.last(), &mut rng, 100);
    writer.close().expect("close");
    let mut bytes = fs::read(&path).expect("read");
    let offset = u64::from_le_bytes(bytes[48..56].try_into().expect("offset")) as usize;
    bytes[offset] ^= 0x40;
    fs::write(&path, &bytes).expect("damage the initial state");
    assert!(matches!(Writer::resume(&path, &key("initial"), Keyed::default()), Err(Error::Corrupt(_))));
}

#[test]
fn a_valid_newest_commit_that_does_not_fit_or_load_is_corrupt_not_a_fall_back() {
    let scratch = Scratch::new("no-fall-back");
    let span = Span::new(EPOCH, EPOCH + 24 * 4 - 1).expect("span");
    let profile = Profile { rows: 30, columns: 3, change_per_mille: 900, rows_per_change: 4, churn_per_mille: 50 };
    let states = table_states(37, profile, 24 * 4);
    let bake_two_commits = |path: &std::path::Path| {
        let mut writer = Writer::create(path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
        let mut rng = Rng(8);
        bake_fine(&mut writer, &states, span.day_end(1), &mut rng, 0);
        writer.commit().expect("older commit");
        bake_fine(&mut writer, &states, span.day_end(2), &mut rng, 0);
        writer.close().expect("newer commit");
        fs::metadata(path).expect("metadata").len()
    };
    let cut = scratch.file("cut.bptl");
    let len = bake_two_commits(&cut);
    fs::OpenOptions::new().write(true).open(&cut).expect("open").set_len(len - 1).expect("cut one byte");
    assert!(matches!(Writer::resume(&cut, &key("crash"), Keyed::default()), Err(Error::Corrupt(_))));
    let damaged = scratch.file("damaged.bptl");
    let len = bake_two_commits(&damaged);
    let mut bytes = fs::read(&damaged).expect("read");
    bytes[len as usize - 40] ^= 0x10;
    fs::write(&damaged, &bytes).expect("damage the last record");
    assert!(matches!(Writer::resume(&damaged, &key("crash"), Keyed::default()), Err(Error::Corrupt(_))));
}

#[test]
fn an_all_zero_slot_that_held_sequence_one_is_corrupt() {
    let scratch = Scratch::new("zero-slot");
    let path = scratch.file("t.bptl");
    let span = Span::new(EPOCH, EPOCH + 47).expect("span");
    let states = table_states(3, Profile { rows: 4, columns: 2, change_per_mille: 900, rows_per_change: 1, churn_per_mille: 0 }, 48);
    let mut writer = Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
    bake_fine(&mut writer, &states, span.first() + 10, &mut Rng(1), 0);
    writer.close().expect("sequence 2");
    let mut bytes = fs::read(&path).expect("read");
    assert_eq!(u64::from_le_bytes(bytes[64..72].try_into().expect("seq")), 2, "sequence 2 sits in slot 0");
    bytes[128..192].fill(0);
    fs::write(&path, &bytes).expect("zero the slot that held sequence 1");
    assert!(matches!(Writer::resume(&path, &key("crash"), Keyed::default()), Err(Error::Corrupt(_))));
    let fresh = scratch.file("fresh.bptl");
    drop(Writer::create(&fresh, &key("crash"), span, Keyed::default(), &states[0]).expect("create"));
    Writer::resume(&fresh, &key("crash"), Keyed::default()).expect("a fresh file resumes");
}

#[test]
fn a_zeroed_sequence_two_slot_is_corrupt_not_a_fresh_file() {
    let scratch = Scratch::new("zeroed-two");
    let path = scratch.file("t.bptl");
    let span = Span::new(EPOCH, EPOCH + 47).expect("span");
    let states = table_states(5, Profile { rows: 4, columns: 2, change_per_mille: 900, rows_per_change: 1, churn_per_mille: 0 }, 48);
    let mut writer = Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
    bake_fine(&mut writer, &states, span.first() + 10, &mut Rng(1), 0);
    writer.close().expect("sequence 2");
    let mut bytes = fs::read(&path).expect("read");
    let (slot, other) = if u64::from_le_bytes(bytes[64..72].try_into().expect("seq")) == 2 { (64, 128) } else { (128, 64) };
    assert_eq!(u64::from_le_bytes(bytes[other..other + 8].try_into().expect("seq")), 1, "sequence 1 in the other slot");
    bytes[slot..slot + 64].fill(0);
    fs::write(&path, &bytes).expect("zero the sequence-2 slot");
    let result = Writer::resume(&path, &key("crash"), Keyed::default()).map(|resumed| resumed.frontier());
    assert!(matches!(result, Err(Error::Corrupt(_))), "{result:?}");
}

#[test]
fn a_slot_copied_over_the_other_is_corrupt() {
    let scratch = Scratch::new("copied-slot");
    let span = Span::new(EPOCH, EPOCH + 47).expect("span");
    let states = table_states(5, Profile { rows: 4, columns: 2, change_per_mille: 900, rows_per_change: 1, churn_per_mille: 0 }, 48);
    for (from, to) in [(128, 64), (64, 128)] {
        let path = scratch.file(&format!("t{from}.bptl"));
        let mut writer = Writer::create(&path, &key("crash"), span, Keyed::default(), &states[0]).expect("create");
        bake_fine(&mut writer, &states, span.first() + 10, &mut Rng(1), 0);
        writer.close().expect("sequence 2");
        let mut bytes = fs::read(&path).expect("read");
        let slot = bytes[from..from + 64].to_vec();
        bytes[to..to + 64].copy_from_slice(&slot);
        fs::write(&path, &bytes).expect("copy one slot over the other");
        let result = Writer::resume(&path, &key("crash"), Keyed::default()).map(|resumed| resumed.frontier());
        assert!(matches!(result, Err(Error::Corrupt(_))), "slot {from} over {to}: {result:?}");
    }
}

mod support;

use proptest::prelude::*;
use std::{fs, sync::OnceLock};
use support::{Keyed, Rng, Scratch, key};
use timeline::{Cache, Cursor, Error, Position, Quality, Span, StreamCursor, StreamWriter, Writer};

const EPOCH: i32 = 43_800_000;

fn records(seed: u64, hours: usize, quiet_per_mille: u64) -> Vec<Vec<u8>> {
    let mut rng = Rng(seed);
    (0..hours).map(|_| if rng.chance(quiet_per_mille) { Vec::new() } else { (0..1 + rng.below(40)).map(|_| rng.next() as u8).collect() }).collect()
}

fn through(records: &[Vec<u8>], from: usize, to: usize) -> Vec<u8> {
    records[from..=to].concat()
}

fn check(cursor: &mut StreamCursor, records: &[Vec<u8>], rng: &mut Rng) -> Result<(), TestCaseError> {
    let span = cursor.span();
    let frontier = cursor.refresh().expect("refresh").fine_through;
    let at = |hour: i32| (hour - span.first()) as usize;
    for hour in span.first()..=span.last() {
        let (position, bytes) = cursor.prefix(hour).expect("prefix");
        let shows = hour.min(frontier);
        let quality = if shows == hour { Quality::Exact } else { Quality::Beyond };
        prop_assert_eq!(position, Position { hour, shows, quality });
        prop_assert_eq!(bytes.to_vec(), through(records, 0, at(shows)), "prefix {}", hour);
    }
    for _ in 0..40 {
        let from = span.first() + rng.below((span.last() - span.first()) as u64 + 1) as i32;
        let to = from + rng.below((span.last() - from) as u64 + 1) as i32;
        let (position, bytes) = cursor.hours(from, to).expect("hours");
        prop_assert_eq!(position.shows, to.min(frontier));
        let expected = if from > frontier { Vec::new() } else { through(records, at(from), at(to.min(frontier))) };
        prop_assert_eq!(bytes.to_vec(), expected, "hours {} to {}", from, to);
        let mut each: Vec<(i32, Vec<u8>)> = Vec::new();
        let position = cursor.each_hour(from, to, |hour, bytes| each.push((hour, bytes.to_vec()))).expect("each hour");
        prop_assert_eq!(position.shows, to.min(frontier));
        let wanted: Vec<(i32, Vec<u8>)> = if from > frontier { Vec::new() } else { (from..=to.min(frontier)).map(|h| (h, records[at(h)].clone())).collect() };
        prop_assert_eq!(each, wanted, "each hour from {} to {}", from, to);
    }
    Ok(())
}

fn bake(path: &std::path::Path, span: Span, records: &[Vec<u8>], rng: &mut Rng, commit_per_mille: u64) -> StreamWriter {
    let mut writer = StreamWriter::create(path, &key("stream"), span, &records[0]).expect("create");
    while let Some(hour) = writer.next_hour() {
        writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
        if rng.chance(commit_per_mille) {
            writer.commit().expect("commit");
        }
    }
    writer
}

#[derive(Clone, Debug)]
enum Op {
    Hours(u32),
    Commit,
    Read,
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![(1u32..60).prop_map(Op::Hours), Just(Op::Commit), Just(Op::Read)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn a_following_reader_sees_every_committed_prefix_and_window_and_nothing_past_it(
        seed in any::<u64>(),
        hours in 1usize..400,
        quiet in 0u64..1000,
        ops in proptest::collection::vec(op(), 1..60),
    ) {
        let scratch = Scratch::new("stream-follow");
        let path = scratch.file("s.bptl");
        let span = Span::new(EPOCH + 7, EPOCH + 6 + hours as i32).expect("span");
        let records = records(seed, hours, quiet);
        let mut writer = StreamWriter::create(&path, &key("stream"), span, &records[0]).expect("create");
        let mut cursor = StreamCursor::open(&path, &key("stream"), span).expect("open");
        let mut rng = Rng(seed);
        for op in ops {
            match op {
                Op::Hours(count) => {
                    for _ in 0..count {
                        let Some(hour) = writer.next_hour() else { break };
                        writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
                    }
                }
                Op::Commit => {
                    writer.commit().expect("commit");
                }
                Op::Read => {
                    check(&mut cursor, &records, &mut rng)?;
                    prop_assert_eq!(cursor.frontier(), writer.frontier());
                }
            }
        }
        while let Some(hour) = writer.next_hour() {
            writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
        }
        writer.close().expect("close");
        check(&mut cursor, &records, &mut rng)?;
        let mut settled = StreamCursor::open(&path, &key("stream"), span).expect("open");
        check(&mut settled, &records, &mut rng)?;
    }

    #[test]
    fn a_stream_cut_at_any_offset_is_never_read_wrong_and_resumes_only_when_whole(
        seed in any::<u64>(),
        hours in 1usize..400,
        quiet in 0u64..1000,
        cuts in proptest::collection::vec(any::<u64>(), 12),
    ) {
        let scratch = Scratch::new("stream-cut");
        let path = scratch.file("full.bptl");
        let span = Span::new(EPOCH + 3, EPOCH + 2 + hours as i32).expect("span");
        let records = records(seed, hours, quiet);
        bake(&path, span, &records, &mut Rng(seed), 80).close().expect("close");
        let bytes = fs::read(&path).expect("read");
        let mut offsets: Vec<usize> = cuts.iter().map(|cut| (*cut % (bytes.len() as u64 + 1)) as usize).collect();
        offsets.extend([0, 1, 255, 256, bytes.len() - 1, bytes.len()]);
        for cut in offsets {
            let cut_path = scratch.file(&format!("cut-{cut}.bptl"));
            fs::write(&cut_path, &bytes[..cut]).expect("write prefix");
            if let Ok(mut cursor) = StreamCursor::open(&cut_path, &key("stream"), span) {
                for hour in span.first()..=span.last() {
                    if let Ok((position, read)) = cursor.prefix(hour) {
                        prop_assert_eq!(read.to_vec(), through(&records, 0, (position.shows - span.first()) as usize), "cut {} hour {}", cut, hour);
                    }
                }
            }
            match StreamWriter::resume(&cut_path, &key("stream")) {
                Ok(_) => prop_assert_eq!(cut, bytes.len()),
                Err(Error::Corrupt(_) | Error::Mismatch(_)) => prop_assert!(cut < bytes.len(), "cut {cut} of {}", bytes.len()),
                Err(error) => prop_assert!(false, "cut {cut}: {error}"),
            }
        }
    }

    #[test]
    fn a_stream_resumed_from_any_commit_cuts_its_tail_and_finishes_whole(
        seed in any::<u64>(),
        hours in 2usize..400,
        quiet in 0u64..1000,
    ) {
        let scratch = Scratch::new("stream-resume");
        let path = scratch.file("full.bptl");
        let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
        let records = records(seed, hours, quiet);
        let mut rng = Rng(seed);
        let mut writer = StreamWriter::create(&path, &key("stream"), span, &records[0]).expect("create");
        let mut cuts = Vec::new();
        while let Some(hour) = writer.next_hour() {
            writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
            if rng.chance(50) {
                let frontier = writer.commit().expect("commit");
                for _ in 0..rng.below(4) {
                    let Some(hour) = writer.next_hour() else { break };
                    writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
                }
                let cut = scratch.file(&format!("cut-{}.bptl", cuts.len()));
                fs::copy(&path, &cut).expect("the file as a crash after this commit leaves it");
                let mut tail = fs::OpenOptions::new().append(true).open(&cut).expect("open");
                std::io::Write::write_all(&mut tail, &[0x5a; 300]).expect("an uncommitted tail");
                cuts.push((cut, frontier));
            }
        }
        writer.close().expect("close");
        for (cut, frontier) in cuts {
            let copied = fs::metadata(&cut).expect("metadata").len();
            let mut resumed = StreamWriter::resume(&cut, &key("stream")).expect("resume");
            prop_assert_eq!(resumed.frontier(), frontier);
            prop_assert_eq!(fs::metadata(&cut).expect("metadata").len() + 300, copied, "resume cuts the tail past the commit");
            while let Some(hour) = resumed.next_hour() {
                resumed.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
            }
            resumed.close().expect("close");
            let mut cursor = StreamCursor::open(&cut, &key("stream"), span).expect("open");
            check(&mut cursor, &records, &mut rng)?;
        }
    }
}

#[test]
fn one_stream_writer_per_file() {
    let scratch = Scratch::new("stream-one-writer");
    let path = scratch.file("s.bptl");
    let span = Span::new(EPOCH, EPOCH + 99).expect("span");
    let writer = StreamWriter::create(&path, &key("stream"), span, b"first").expect("create");
    assert!(matches!(StreamWriter::resume(&path, &key("stream")), Err(Error::WriterBusy)));
    assert!(matches!(StreamWriter::create(&path, &key("stream"), span, b"first"), Err(Error::Exists)));
    drop(writer);
    let resumed = StreamWriter::resume(&path, &key("stream")).expect("resume after the writer is gone");
    assert!(matches!(StreamWriter::resume(&path, &key("stream")), Err(Error::WriterBusy)));
    drop(resumed);
    assert_eq!(fs::read_dir(&scratch.0).expect("list").count(), 1, "no temporary file is left");
}

#[test]
fn an_evicted_stream_file_stays_while_a_reader_holds_it() {
    let scratch = Scratch::new("stream-evict");
    let cache = Cache::new(&scratch.0, 0).expect("cache");
    let span = Span::new(EPOCH, EPOCH + 24 * 5 - 1).expect("span");
    let records = records(3, 24 * 5, 300);
    let mut writer = cache.stream_writer(&key("stream"), span, &records[0]).expect("writer");
    while let Some(hour) = writer.next_hour() {
        writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
    }
    writer.close().expect("close");
    let mut held = cache.open_stream(&key("stream"), span).expect("open").expect("the stream is there");
    let report = cache.evict().expect("evict");
    assert_eq!((report.removed_files, report.busy_files), (0, 1));
    assert!(!cache.discard_stream(&key("stream")).expect("discard"), "a stream a reader holds is not discarded");
    assert_eq!(held.prefix(span.last()).expect("prefix").1.to_vec(), through(&records, 0, records.len() - 1));
    drop(held);
    assert_eq!(cache.evict().expect("evict").removed_files, 1);
    assert!(cache.open_stream(&key("stream"), span).expect("open").is_none());
    assert!(cache.discard_stream(&key("stream")).expect("discard"), "a stream that is not there is discarded already");
    let path = cache.stream_path(&key("stream"));
    let writer = cache.stream_writer(&key("stream"), span, &records[0]).expect("writer");
    assert!(!cache.discard_stream(&key("stream")).expect("discard"), "a stream its writer holds is not discarded");
    writer.close().expect("close");
    let mut bytes = fs::read(&path).expect("read");
    bytes.iter_mut().for_each(|byte| *byte ^= 0x5a);
    fs::write(&path, &bytes).expect("damage");
    assert!(cache.discard_stream(&key("stream")).expect("discard"), "a damaged stream nobody holds is discarded");
    assert!(!path.exists(), "and nothing is left in its place");
}

#[test]
fn a_chain_and_a_stream_never_open_as_each_other() {
    let scratch = Scratch::new("stream-kinds");
    let span = Span::new(EPOCH, EPOCH + 47).expect("span");
    let (chain, stream) = (scratch.file("chain.bptl"), scratch.file("stream.bptl"));
    let initial = support::table_states(1, support::Profile { rows: 2, columns: 1, change_per_mille: 0, rows_per_change: 1, churn_per_mille: 0 }, 1);
    drop(Writer::create(&chain, &key("stream"), span, Keyed, &initial[0]).expect("create a chain"));
    drop(StreamWriter::create(&stream, &key("stream"), span, b"first").expect("create a stream"));
    assert!(matches!(StreamCursor::open(&chain, &key("stream"), span), Err(Error::Mismatch(_))));
    assert!(matches!(StreamWriter::resume(&chain, &key("stream")), Err(Error::Mismatch(_))));
    assert!(matches!(Cursor::open(&stream, &key("stream"), span, Keyed), Err(Error::Mismatch(_))));
    assert!(matches!(Writer::resume(&stream, &key("stream"), Keyed), Err(Error::Mismatch(_))));
    let cache = Cache::new(&scratch.0, u64::MAX).expect("cache");
    assert_ne!(cache.path(&key("stream")), cache.stream_path(&key("stream")));
}

#[test]
fn readers_on_other_threads_see_only_committed_prefixes() {
    let scratch = Scratch::new("stream-threads");
    let path = scratch.file("s.bptl");
    let hours = 24 * 40;
    let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
    let records = records(11, hours, 400);
    let mut writer = StreamWriter::create(&path, &key("stream"), span, &records[0]).expect("create");
    std::thread::scope(|scope| {
        for reader in 0..3u64 {
            let (path, records) = (&path, &records);
            scope.spawn(move || {
                let mut cursor = StreamCursor::open(path, &key("stream"), span).expect("open");
                let mut rng = Rng(reader);
                loop {
                    let hour = span.first() + rng.below(hours as u64) as i32;
                    let (position, bytes) = cursor.prefix(hour).map(|(position, bytes)| (position, bytes.into_owned())).expect("prefix");
                    assert!(position.shows <= cursor.frontier().fine_through);
                    assert_eq!(bytes, through(records, 0, (position.shows - span.first()) as usize));
                    if cursor.frontier().fine_through == span.last() {
                        break;
                    }
                }
            });
        }
        let mut rng = Rng(99);
        while let Some(hour) = writer.next_hour() {
            writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
            if rng.chance(20) {
                writer.commit().expect("commit");
            }
        }
        writer.commit().expect("commit");
    });
}

struct Valid {
    bytes: Vec<u8>,
    records: Vec<Vec<u8>>,
    span: Span,
}

fn valid() -> &'static Valid {
    static VALID: OnceLock<Valid> = OnceLock::new();
    VALID.get_or_init(|| {
        let scratch = Scratch::new("stream-fuzz-source");
        let path = scratch.file("s.bptl");
        let hours = 24 * 20 + 5;
        let span = Span::new(EPOCH + 2, EPOCH + 1 + hours as i32).expect("span");
        let records = records(17, hours, 300);
        let mut writer = StreamWriter::create(&path, &key("stream"), span, &records[0]).expect("create");
        let mut rng = Rng(4);
        while let Some(hour) = writer.next_hour().filter(|&hour| hour <= span.last() - 30) {
            writer.append_hour(hour, &records[(hour - span.first()) as usize]).expect("append");
            if rng.chance(100) {
                writer.commit().expect("commit");
            }
        }
        writer.close().expect("close");
        Valid { bytes: fs::read(&path).expect("read"), records, span }
    })
}

fn read_everything(path: &std::path::Path, valid: &Valid) -> Result<(), TestCaseError> {
    let Ok(mut cursor) = StreamCursor::open(path, &key("stream"), valid.span) else { return Ok(()) };
    let span = valid.span;
    for hour in span.first()..=span.last() {
        if let Ok((position, bytes)) = cursor.prefix(hour) {
            prop_assert_eq!(bytes.to_vec(), through(&valid.records, 0, (position.shows - span.first()) as usize), "hour {}", hour);
        }
        if let Ok((position, bytes)) = cursor.hours(hour, hour) {
            let expected = if position.shows < hour { Vec::new() } else { valid.records[(hour - span.first()) as usize].clone() };
            prop_assert_eq!(bytes.to_vec(), expected, "hour {} alone", hour);
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(160))]

    #[test]
    fn damaged_stream_files_never_read_wrong_bytes(
        damages in proptest::collection::vec((any::<u64>(), 1u8..=255, 1u16..64, any::<bool>()), 1..6),
    ) {
        let valid = valid();
        let scratch = Scratch::new("stream-fuzz");
        let mut bytes = valid.bytes.clone();
        for &(at, mask, len, fill) in &damages {
            let start = (at % bytes.len() as u64) as usize;
            let end = if fill { (start + usize::from(len)).min(bytes.len()) } else { start + 1 };
            for byte in &mut bytes[start..end] {
                *byte = if fill { mask } else { *byte ^ mask };
            }
        }
        let path = scratch.file("s.bptl");
        fs::write(&path, &bytes).expect("write");
        read_everything(&path, valid)?;
        if let Ok(mut writer) = StreamWriter::resume(&path, &key("stream")) {
            if let Some(hour) = writer.next_hour() {
                writer.append_hour(hour, &valid.records[(hour - valid.span.first()) as usize]).expect("append");
            }
            writer.close().expect("close");
            read_everything(&path, valid)?;
        }
    }

    #[test]
    fn random_bytes_are_refused_as_a_stream(bytes in proptest::collection::vec(any::<u8>(), 0..6000), magic in any::<bool>()) {
        let scratch = Scratch::new("stream-noise");
        let path = scratch.file("s.bptl");
        let mut bytes = bytes;
        if magic && bytes.len() >= 8 {
            bytes[..8].copy_from_slice(b"BPTLINE\x01");
        }
        fs::write(&path, &bytes).expect("write");
        prop_assert!(StreamCursor::open(&path, &key("stream"), Span::new(EPOCH, EPOCH + 10).expect("span")).is_err());
        prop_assert!(StreamWriter::resume(&path, &key("stream")).is_err());
    }
}

#[test]
fn damage_in_committed_history_is_refused_by_readers_and_named_by_verify_not_by_resume() {
    let scratch = Scratch::new("stream-verify");
    let path = scratch.file("s.bptl");
    let span = Span::new(EPOCH, EPOCH + 4999).expect("span");
    let mut writer = StreamWriter::create(&path, &key("stream"), span, b"the records of hour zero").expect("create");
    for hour in span.first() + 1..=span.first() + 2 {
        writer.append_hour(hour, format!("records of hour {}", hour - span.first()).as_bytes()).expect("append");
    }
    writer.close().expect("close");
    let mut clean = StreamCursor::open(&path, &key("stream"), span).expect("open");
    assert_eq!(clean.verify().expect("verify"), None, "an undamaged stream verifies");
    drop(clean);
    let mut bytes = fs::read(&path).expect("read");
    let at = bytes.windows(9).position(|window| window == b"hour zero").expect("hour zero's records");
    bytes[at] ^= 0x20;
    fs::write(&path, &bytes).expect("damage hour zero's bytes");
    let mut resumed = StreamWriter::resume(&path, &key("stream")).expect("resume checks the frontier hour, not history");
    resumed.append_hour(span.first() + 3, b"records of hour 3").expect("append after the damage");
    resumed.close().expect("close");
    let mut reader = StreamCursor::open(&path, &key("stream"), span).expect("open");
    assert!(matches!(reader.hours(span.first(), span.first()), Err(Error::Corrupt("stream hour checksum"))));
    assert!(matches!(reader.prefix(span.first() + 3), Err(Error::Corrupt(_))), "no prefix through the damage reads");
    assert_eq!(reader.hours(span.first() + 1, span.first() + 3).expect("later hours").1.to_vec(), b"records of hour 1records of hour 2records of hour 3".to_vec());
    assert_eq!(reader.verify().expect("verify"), Some(span.first()), "verify names hour zero");
}

#[test]
fn verify_names_the_first_damaged_hour_past_its_first_chunk() {
    let scratch = Scratch::new("stream-verify-chunks");
    let path = scratch.file("s.bptl");
    let span = Span::new(EPOCH, EPOCH + 2999).expect("span");
    let records = |hour: i32| if hour % 7 == 0 { Vec::new() } else { format!("r{:05}", hour - EPOCH).into_bytes() };
    let mut writer = StreamWriter::create(&path, &key("stream"), span, &records(span.first())).expect("create");
    while let Some(hour) = writer.next_hour().filter(|&hour| hour < span.first() + 2500) {
        writer.append_hour(hour, &records(hour)).expect("append");
    }
    writer.close().expect("close");
    let mut bytes = fs::read(&path).expect("read");
    for target in [b"r02001", b"r02400"] {
        let at = bytes.windows(6).position(|window| window == target).expect("the hour's records");
        bytes[at + 3] ^= 0x01;
    }
    fs::write(&path, &bytes).expect("damage two hours");
    let mut reader = StreamCursor::open(&path, &key("stream"), span).expect("open");
    assert_eq!(reader.verify().expect("verify"), Some(EPOCH + 2001));
}

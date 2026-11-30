mod support;

use proptest::prelude::*;
use support::{Keyed, Opaque, Profile, Rng, Scratch, key, table_states};
use timeline::{Cursor, Quality, Span, Writer};

const EPOCH: i32 = 43_800_000;

#[derive(Clone, Debug)]
enum Op {
    Hours(u32),
    Days(u32),
    Commit,
    Seek(u32),
    Step(u32),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        (1u32..60).prop_map(Op::Hours),
        (1u32..4).prop_map(Op::Days),
        Just(Op::Commit),
        any::<u32>().prop_map(Op::Seek),
        (0u32..30).prop_map(Op::Step),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    #[test]
    fn a_reader_follows_the_writer_and_never_sees_uncommitted_readings(
        seed in any::<u64>(),
        hours in 24usize..900,
        ops in proptest::collection::vec(op(), 1..120),
    ) {
        let scratch = Scratch::new("follow");
        let path = scratch.file("t.bptl");
        let span = Span::new(EPOCH + 11, EPOCH + 10 + hours as i32).expect("span");
        let profile = Profile { rows: 25, columns: 3, change_per_mille: 600, rows_per_change: 4, churn_per_mille: 80 };
        let states = table_states(seed, profile, hours);
        let state_at = |hour: i32| &states[(hour - span.first()) as usize];
        let mut writer = Writer::create(&path, &key("follow"), span, Keyed::default(), &states[0]).expect("create");
        let mut cursor = Cursor::open(&path, &key("follow"), span, Keyed::default()).expect("open");
        let mut rng = Rng(seed);
        let mut at = span.first();
        for op in ops {
            match op {
                Op::Hours(count) => {
                    for _ in 0..count {
                        let Some(hour) = writer.next_hour() else { break };
                        writer.append_hour(hour, Some(state_at(hour))).expect("append");
                    }
                }
                Op::Days(count) => {
                    for _ in 0..count {
                        let Some(day) = writer.next_day() else { break };
                        writer.append_day(day, Some(state_at(span.day_end(day)))).expect("append day");
                    }
                }
                Op::Commit => {
                    writer.commit().expect("commit");
                }
                Op::Seek(raw) => {
                    at = span.first() + (raw % hours as u32) as i32;
                    let position = cursor.seek(at).expect("seek");
                    let committed = writer.frontier();
                    prop_assert_eq!(cursor.frontier(), committed);
                    prop_assert!(position.shows <= committed.fine_through.max(committed.coarse_through.unwrap_or(i32::MIN)));
                    prop_assert_eq!(cursor.state(), Some(state_at(position.shows)));
                    prop_assert_eq!(position.quality == Quality::Exact, position.shows == at);
                }
                Op::Step(by) => {
                    at = (at + by as i32 + rng.below(2) as i32 * 23).min(span.last());
                    let position = cursor.step_to(at).expect("step");
                    prop_assert_eq!(cursor.frontier(), writer.frontier());
                    prop_assert_eq!(cursor.state(), Some(state_at(position.shows)));
                }
            }
        }
    }
}

#[test]
fn flushed_but_uncommitted_readings_stay_invisible() {
    let scratch = Scratch::new("flushed");
    let path = scratch.file("t.bptl");
    let hours = 60;
    let span = Span::new(EPOCH, EPOCH + hours - 1).expect("span");
    let mut rng = Rng(5);
    let states: Vec<Vec<u8>> = (0..hours).map(|_| (0..700_000).map(|_| rng.next() as u8).collect()).collect();
    let mut writer = Writer::create(&path, &key("flushed"), span, Opaque::default(), &states[0]).expect("create");
    for hour in span.first() + 1..span.first() + 10 {
        writer.append_hour(hour, Some(&states[(hour - span.first()) as usize])).expect("append");
    }
    let committed = writer.commit().expect("commit");
    let mut cursor = Cursor::open(&path, &key("flushed"), span, Opaque::default()).expect("open");
    let on_disk = std::fs::metadata(&path).expect("metadata").len();
    for hour in span.first() + 10..span.first() + 40 {
        writer.append_hour(hour, Some(&states[(hour - span.first()) as usize])).expect("append");
    }
    assert!(std::fs::metadata(&path).expect("metadata").len() > on_disk + (8 << 20), "the writer flushed without committing");
    let position = cursor.seek(span.first() + 30).expect("seek");
    assert_eq!(cursor.frontier(), committed);
    assert_eq!(position.quality, Quality::Beyond);
    assert_eq!(position.shows, committed.fine_through);
    assert_eq!(cursor.state(), Some(&states[(committed.fine_through - span.first()) as usize]));
    writer.commit().expect("commit");
    let position = cursor.seek(span.first() + 30).expect("seek");
    assert_eq!(position.quality, Quality::Exact);
    assert_eq!(cursor.state(), Some(&states[30]));
}

#[test]
fn readers_on_other_threads_see_only_committed_states() {
    let scratch = Scratch::new("threads");
    let path = scratch.file("t.bptl");
    let hours = 24 * 60;
    let span = Span::new(EPOCH + 3, EPOCH + 2 + hours as i32).expect("span");
    let profile = Profile { rows: 60, columns: 4, change_per_mille: 800, rows_per_change: 6, churn_per_mille: 60 };
    let states = table_states(11, profile, hours);
    let mut writer = Writer::create(&path, &key("threads"), span, Keyed::default(), &states[0]).expect("create");
    std::thread::scope(|scope| {
        for reader in 0..3u64 {
            let (path, states) = (&path, &states);
            scope.spawn(move || {
                let mut cursor = Cursor::open(path, &key("threads"), span, Keyed::default()).expect("open");
                let mut rng = Rng(reader);
                loop {
                    let hour = span.first() + rng.below(hours as u64) as i32;
                    let position = cursor.seek(hour).expect("seek");
                    assert!(position.shows <= cursor.frontier().fine_through);
                    assert_eq!(cursor.state(), Some(&states[(position.shows - span.first()) as usize]));
                    if cursor.frontier().fine_through == span.last() {
                        break;
                    }
                }
            });
        }
        let mut rng = Rng(99);
        while let Some(hour) = writer.next_hour() {
            writer.append_hour(hour, Some(&states[(hour - span.first()) as usize])).expect("append");
            if rng.chance(20) {
                writer.commit().expect("commit");
            }
        }
        writer.commit().expect("commit");
    });
}

#[test]
fn a_reader_following_when_the_final_commit_lands_reads_the_last_day_after_settling() {
    let scratch = Scratch::new("settle");
    let path = scratch.file("t.bptl");
    let hours = 24 * 6;
    let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
    let profile = Profile { rows: 40, columns: 3, change_per_mille: 900, rows_per_change: 5, churn_per_mille: 60 };
    let states = table_states(17, profile, hours);
    let mut writer = Writer::create(&path, &key("settle"), span, Keyed::default(), &states[0]).expect("create");
    while let Some(hour) = writer.next_hour().filter(|&hour| hour <= span.day_end(3)) {
        writer.append_hour(hour, Some(&states[(hour - span.first()) as usize])).expect("append");
    }
    writer.commit().expect("commit");
    let mut cursor = Cursor::open(&path, &key("settle"), span, Keyed::default()).expect("open");
    cursor.seek(span.day_end(3)).expect("seek");
    while let Some(hour) = writer.next_hour() {
        writer.append_hour(hour, Some(&states[(hour - span.first()) as usize])).expect("append");
    }
    writer.close().expect("close");
    assert_eq!(cursor.refresh().expect("refresh").fine_through, span.last());
    for hour in span.day_start(5)..=span.last() {
        let position = cursor.step_to(hour).expect("step");
        assert_eq!(position.quality, Quality::Exact);
        assert_eq!(cursor.state(), Some(&states[(hour - span.first()) as usize]), "hour {hour}");
    }
}

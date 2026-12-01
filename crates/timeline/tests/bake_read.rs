mod support;

use proptest::prelude::*;
use support::{
    Interned, Keyed, Named, Opaque, Profile, Rng, Scratch, Table, bake_coarse, bake_coarse_deltas, bake_fine, bake_fine_deltas, key, known_hour, opaque_states,
    table_states,
};
use timeline::{Codec, Cursor, Quality, Span, Writer, check_routes};

const EPOCH: i32 = 43_800_000;

fn profile() -> impl Strategy<Value = Profile> {
    (1usize..60, 1usize..6, 0u64..1000, 1usize..12, 0u64..300).prop_map(
        |(rows, columns, change_per_mille, rows_per_change, churn_per_mille)| Profile {
            rows,
            columns,
            change_per_mille,
            rows_per_change,
            churn_per_mille,
        },
    )
}

fn check_every_hour<C: Codec>(cursor: &mut Cursor<C>, states: &[C::State]) -> Result<(), TestCaseError>
where
    C::State: std::fmt::Debug,
{
    let span = cursor.span();
    for hour in span.first()..=span.last() {
        let position = cursor.seek(hour).expect("seek");
        prop_assert_eq!(position.quality, Quality::Exact);
        prop_assert_eq!(position.shows, hour);
        prop_assert_eq!(cursor.state(), Some(&states[(hour - span.first()) as usize]), "hour {}", hour);
    }
    Ok(())
}

fn check_steps<C: Codec>(cursor: &mut Cursor<C>, states: &[C::State], seed: u64) -> Result<(), TestCaseError>
where
    C::State: std::fmt::Debug,
{
    let span = cursor.span();
    let mut rng = Rng(seed);
    let mut hour = span.first() + rng.below(24) as i32;
    cursor.seek(hour.min(span.last())).expect("seek");
    while hour <= span.last() {
        let position = cursor.step_to(hour).expect("step");
        prop_assert_eq!(position.quality, Quality::Exact);
        prop_assert_eq!(cursor.state(), Some(&states[(hour - span.first()) as usize]), "step to {}", hour);
        hour += match rng.below(4) {
            0 => 1,
            1 => 24,
            2 => 6,
            _ => 1 + rng.below(80) as i32,
        };
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn keyed_seek_and_step_read_back_every_hour(
        seed in any::<u64>(),
        offset in 0i32..48,
        hours in 1usize..1300,
        profile in profile(),
        commits in 0u64..200,
    ) {
        let scratch = Scratch::new("keyed-every-hour");
        let path = scratch.file("t.bptl");
        let first = EPOCH + 24 * 1000 + offset;
        let span = Span::new(first, first + hours as i32 - 1).expect("span");
        let states = table_states(seed, profile, hours);
        let mut writer = Writer::create(&path, &key("keyed"), span, Keyed::default(), &states[0]).expect("create");
        bake_fine(&mut writer, &states, span.last(), &mut Rng(seed ^ 1), commits);
        writer.close().expect("close");
        let mut cursor = Cursor::open(&path, &key("keyed"), span, Keyed::default()).expect("open");
        check_every_hour(&mut cursor, &states)?;
        check_steps(&mut cursor, &states, seed ^ 2)?;
    }

    #[test]
    fn opaque_seek_and_step_read_back_every_hour(
        seed in any::<u64>(),
        offset in 0i32..24,
        hours in 1usize..500,
        size in 0usize..3000,
        change in 0u64..1000,
    ) {
        let scratch = Scratch::new("opaque-every-hour");
        let path = scratch.file("t.bptl");
        let first = EPOCH + offset;
        let span = Span::new(first, first + hours as i32 - 1).expect("span");
        let states = opaque_states(seed, hours, size, change);
        let mut writer = Writer::create(&path, &key("opaque"), span, Opaque::default(), &states[0]).expect("create");
        bake_fine(&mut writer, &states, span.last(), &mut Rng(seed), 50);
        writer.close().expect("close");
        let mut cursor = Cursor::open(&path, &key("opaque"), span, Opaque::default()).expect("open");
        check_every_hour(&mut cursor, &states)?;
        check_steps(&mut cursor, &states, seed ^ 3)?;
    }

    #[test]
    fn coarse_pass_then_refinement_reports_and_reads_correctly(
        seed in any::<u64>(),
        offset in 0i32..24,
        hours in 1usize..1100,
        profile in profile(),
        coarse_share in 0u32..=100,
        fine_share in 0u32..=100,
    ) {
        let scratch = Scratch::new("coarse-refine");
        let path = scratch.file("t.bptl");
        let first = EPOCH + 24 * 7 + offset;
        let span = Span::new(first, first + hours as i32 - 1).expect("span");
        let states = table_states(seed, profile, hours);
        let mut rng = Rng(seed);
        let mut writer = Writer::create(&path, &key("coarse"), span, Keyed::default(), &states[0]).expect("create");
        let coarse_days = span.day_count() * coarse_share / 100;
        bake_coarse(&mut writer, &states, coarse_days, &mut rng, 100);
        let fine_until = span.first() + ((hours as i32 - 1) * fine_share as i32) / 100;
        bake_fine(&mut writer, &states, fine_until, &mut rng, 100);
        writer.commit().expect("commit");
        let mut cursor = Cursor::open(&path, &key("coarse"), span, Keyed::default()).expect("open");
        let frontier = cursor.frontier();
        prop_assert_eq!(frontier.fine_through, fine_until);
        let known_max = frontier.coarse_through.map_or(frontier.fine_through, |coarse| coarse.max(frontier.fine_through));
        for hour in span.first()..=span.last() {
            let position = cursor.seek(hour).expect("seek");
            let shows = known_hour(span, frontier, hour);
            let quality = if shows == hour { Quality::Exact } else if hour <= known_max { Quality::Coarse } else { Quality::Beyond };
            prop_assert_eq!(position.shows, shows, "hour {}", hour);
            prop_assert_eq!(position.quality, quality, "hour {}", hour);
            prop_assert_eq!(cursor.state(), Some(&states[(shows - span.first()) as usize]), "hour {}", hour);
        }
        bake_coarse(&mut writer, &states, span.day_count(), &mut rng, 100);
        bake_fine(&mut writer, &states, span.last(), &mut rng, 100);
        writer.close().expect("close");
        check_every_hour(&mut cursor, &states)?;
        check_steps(&mut cursor, &states, seed ^ 5)?;
    }
}

fn read_alike(fed_states: &mut Cursor<Keyed>, fed_deltas: &mut Cursor<Keyed>, states: &[Table], seed: u64) -> Result<(), TestCaseError> {
    let span = fed_states.span();
    fed_states.refresh().expect("refresh");
    fed_deltas.refresh().expect("refresh");
    prop_assert_eq!(fed_states.frontier(), fed_deltas.frontier());
    for hour in span.first()..=span.last() {
        let (a, b) = (fed_states.seek(hour).expect("seek"), fed_deltas.seek(hour).expect("seek"));
        prop_assert_eq!(a, b, "hour {}", hour);
        prop_assert_eq!(fed_states.state(), Some(&states[(a.shows - span.first()) as usize]), "hour {}", hour);
        prop_assert_eq!(fed_deltas.state(), Some(&states[(b.shows - span.first()) as usize]), "hour {}", hour);
    }
    let mut rng = Rng(seed);
    let mut hour = span.first() + rng.below(24) as i32;
    for cursor in [&mut *fed_states, &mut *fed_deltas] {
        cursor.seek(hour.min(span.last())).expect("seek");
    }
    while hour <= span.last() {
        let (a, b) = (fed_states.step_to(hour).expect("step"), fed_deltas.step_to(hour).expect("step"));
        prop_assert_eq!(a, b, "step to {}", hour);
        prop_assert_eq!(fed_states.state(), Some(&states[(a.shows - span.first()) as usize]), "step to {}", hour);
        prop_assert_eq!(fed_deltas.state(), Some(&states[(b.shows - span.first()) as usize]), "step to {}", hour);
        hour += [1, 1, 24, 6, 1 + rng.below(80) as i32][rng.below(5) as usize];
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(24))]

    #[test]
    fn a_file_fed_deltas_reads_as_a_file_fed_states(
        seed in any::<u64>(),
        offset in 0i32..24,
        hours in 1usize..1100,
        profile in profile(),
        coarse_share in 0u32..=100,
        fine_share in 0u32..=100,
        commits in 0u64..200,
        resumed in 0u8..3,
    ) {
        let scratch = Scratch::new("delta-alike");
        let (by_states, by_deltas) = (scratch.file("states.bptl"), scratch.file("deltas.bptl"));
        let first = EPOCH + 24 * 7 + offset;
        let span = Span::new(first, first + hours as i32 - 1).expect("span");
        let states = table_states(seed, profile, hours);
        let mut fed_states = Writer::create(&by_states, &key("alike"), span, Keyed, &states[0]).expect("create");
        let mut fed_deltas = Writer::create(&by_deltas, &key("alike"), span, Keyed, &states[0]).expect("create");
        let coarse_days = span.day_count() * coarse_share / 100;
        let fine_until = span.first() + ((hours as i32 - 1) * fine_share as i32) / 100;
        let (mut a, mut b) = (Rng(seed), Rng(seed ^ 9));
        bake_coarse(&mut fed_states, &states, coarse_days, &mut a, commits);
        bake_coarse_deltas(&mut fed_deltas, &mut Keyed, &states, coarse_days, &mut b, commits);
        bake_fine(&mut fed_states, &states, fine_until, &mut a, commits);
        bake_fine_deltas(&mut fed_deltas, &mut Keyed, &states, fine_until, &mut b, commits);
        fed_states.commit().expect("commit");
        fed_deltas.commit().expect("commit");
        let mut following_states = Cursor::open(&by_states, &key("alike"), span, Keyed).expect("open");
        let mut following_deltas = Cursor::open(&by_deltas, &key("alike"), span, Keyed).expect("open");
        read_alike(&mut following_states, &mut following_deltas, &states, seed ^ 3)?;
        if resumed == 1 {
            drop(fed_states);
            fed_states = Writer::resume(&by_states, &key("alike"), Keyed).expect("resume the state-fed writer");
        } else if resumed == 2 {
            drop(fed_deltas);
            fed_deltas = Writer::resume(&by_deltas, &key("alike"), Keyed).expect("resume the delta-fed writer");
        }
        bake_coarse(&mut fed_states, &states, span.day_count(), &mut a, commits);
        bake_coarse_deltas(&mut fed_deltas, &mut Keyed, &states, span.day_count(), &mut b, commits);
        bake_fine(&mut fed_states, &states, span.last(), &mut a, commits);
        bake_fine_deltas(&mut fed_deltas, &mut Keyed, &states, span.last(), &mut b, commits);
        fed_states.close().expect("close");
        fed_deltas.close().expect("close");
        read_alike(&mut following_states, &mut following_deltas, &states, seed ^ 4)?;
        let mut settled_states = Cursor::open(&by_states, &key("alike"), span, Keyed).expect("open");
        let mut settled_deltas = Cursor::open(&by_deltas, &key("alike"), span, Keyed).expect("open");
        read_alike(&mut settled_states, &mut settled_deltas, &states, seed ^ 5)?;
        prop_assert!(settled_deltas.verify_chain().is_ok());
    }
}

#[test]
fn fast_large_source_uses_keyframes_and_reads_back_every_hour() {
    let scratch = Scratch::new("rules");
    let path = scratch.file("t.bptl");
    let hours = 24 * 40;
    let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
    let profile = Profile { rows: 400, columns: 6, change_per_mille: 990, rows_per_change: 20, churn_per_mille: 50 };
    let states = table_states(7, profile, hours);
    let mut writer = Writer::create(&path, &key("rules"), span, Keyed::default(), &states[0]).expect("create");
    bake_coarse(&mut writer, &states, span.day_count(), &mut Rng(1), 50);
    bake_fine(&mut writer, &states, span.last(), &mut Rng(2), 50);
    let stats = writer.stats();
    writer.close().expect("close");
    assert!(stats.keyframes >= 2, "{stats:?}");
    let mut cursor = Cursor::open(&path, &key("rules"), span, Keyed::default()).expect("open");
    for hour in span.first()..=span.last() {
        cursor.seek(hour).expect("seek");
        assert_eq!(cursor.state(), Some(&states[(hour - span.first()) as usize]), "hour {hour}");
    }
}

#[test]
fn a_quiet_source_stores_almost_nothing() {
    let scratch = Scratch::new("quiet");
    let path = scratch.file("t.bptl");
    let hours = 24 * 365;
    let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
    let profile = Profile { rows: 50, columns: 4, change_per_mille: 0, rows_per_change: 1, churn_per_mille: 0 };
    let states = table_states(3, profile, hours);
    let mut writer = Writer::create(&path, &key("quiet"), span, Keyed::default(), &states[0]).expect("create");
    for hour in span.first() + 1..=span.last() {
        writer.append_hour(hour, None).expect("append");
    }
    let stats = writer.stats();
    writer.close().expect("close");
    assert_eq!(stats.readings, 0);
    let bytes = std::fs::metadata(&path).expect("metadata").len();
    assert!(bytes < 24 * 1024, "{bytes}");
}

#[test]
fn outside_hours_and_backward_steps_are_refused() {
    let scratch = Scratch::new("outside");
    let path = scratch.file("t.bptl");
    let span = Span::new(EPOCH + 5, EPOCH + 100).expect("span");
    let states = table_states(1, Profile { rows: 3, columns: 2, change_per_mille: 500, rows_per_change: 1, churn_per_mille: 0 }, 96);
    let mut writer = Writer::create(&path, &key("outside"), span, Keyed::default(), &states[0]).expect("create");
    bake_fine(&mut writer, &states, span.last(), &mut Rng(1), 0);
    assert!(matches!(writer.append_hour(span.last() + 1, None), Err(timeline::Error::Complete)));
    writer.close().expect("close");
    let mut cursor = Cursor::open(&path, &key("outside"), span, Keyed::default()).expect("open");
    assert!(matches!(cursor.seek(EPOCH + 4), Err(timeline::Error::Outside { .. })));
    assert!(matches!(cursor.seek(EPOCH + 101), Err(timeline::Error::Outside { .. })));
    cursor.seek(EPOCH + 50).expect("seek");
    assert!(matches!(cursor.step_to(EPOCH + 49), Err(timeline::Error::Order { .. })));
}

fn wrong_delta_at(hour_of_error: i32, delta_for: impl Fn(&[Table], usize) -> Vec<u8>) -> (Result<(), timeline::Error>, i32) {
    let scratch = Scratch::new("wrong-delta");
    let path = scratch.file("t.bptl");
    let hours = 24 * 40;
    let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
    let states = table_states(5, Profile { rows: 8, columns: 2, change_per_mille: 1000, rows_per_change: 1, churn_per_mille: 0 }, hours);
    let mut writer = Writer::create(&path, &key("wrong"), span, Keyed, &states[0]).expect("create");
    while let Some(hour) = writer.next_hour() {
        let at = (hour - span.first()) as usize;
        let delta = if hour == span.first() + hour_of_error {
            delta_for(&states, at)
        } else {
            let mut out = Vec::new();
            Keyed.encode_delta(&states[at - 1], &states[at], &mut out);
            out
        };
        if let Err(error) = writer.append_hour_delta(hour, Some(&delta), || states[at].clone()) {
            let refused_again = writer.append_hour_delta(hour, None, || states[at].clone());
            assert!(matches!(refused_again, Err(timeline::Error::Corrupt(_))), "a refused writer stays refused: {refused_again:?}");
            return (Err(error), hour - span.first());
        }
    }
    (Ok(()), hours as i32)
}

#[test]
fn a_delta_that_describes_another_step_is_refused_at_its_hour() {
    let (result, at) = wrong_delta_at(5, |states, at| {
        let mut out = Vec::new();
        Keyed.encode_delta(&states[at - 3], &states[at - 1], &mut out);
        out
    });
    assert!(matches!(result, Err(timeline::Error::WrongDelta { hour }) if hour == EPOCH + 5), "{result:?}");
    assert_eq!(at, 5);
}

#[test]
fn a_delta_that_does_not_apply_is_refused_at_its_hour() {
    let (result, at) = wrong_delta_at(30, |_, _| vec![0, 1, 99, 1, 1, 0, 2]);
    assert!(matches!(result, Err(timeline::Error::WrongDelta { hour }) if hour == EPOCH + 30), "{result:?}");
    assert_eq!(at, 30);
}

#[test]
fn a_codec_keeps_its_key_context_in_its_states_through_resume_and_readers_opened_anywhere() {
    let scratch = Scratch::new("interned");
    let path = scratch.file("t.bptl");
    let hours = 24 * 30;
    let span = Span::new(EPOCH, EPOCH + hours as i32 - 1).expect("span");
    let mut rng = Rng(21);
    let mut values = std::collections::BTreeMap::from([("c0".to_string(), 0i64)]);
    let states: Vec<_> = (0..hours)
        .map(|hour| {
            if hour > 0 {
                for _ in 0..rng.below(4) {
                    values.insert(format!("c{}", rng.below(hour as u64 / 8 + 2)), rng.below(1000) as i64);
                }
            }
            values.clone()
        })
        .collect();
    let named = |at: usize| Named { values: states[at].clone() };
    let mut writer = Writer::create(&path, &key("interned"), span, Interned, &named(0)).expect("create");
    let cut = span.first() + 24 * 11 + 7;
    while let Some(hour) = writer.next_hour() {
        let at = (hour - span.first()) as usize;
        let delta = (states[at] != states[at - 1]).then(|| {
            let mut out = Vec::new();
            Interned.encode_delta(&named(at - 1), &named(at), &mut out);
            out
        });
        writer.append_hour_delta(hour, delta.as_deref(), || named(at)).expect("append");
        if hour == cut {
            writer.commit().expect("commit");
            drop(writer);
            writer = Writer::resume(&path, &key("interned"), Interned).expect("resume");
        }
    }
    writer.close().expect("close");
    assert!(states.last().expect("states").len() > 20, "the key set grew along the chain");
    for start in [span.first(), cut - 5, span.day_end(12), span.last() - 30] {
        let mut cursor = Cursor::open(&path, &key("interned"), span, Interned).expect("open");
        for hour in start..=span.last() {
            cursor.step_to(hour).expect("step");
            assert_eq!(cursor.state().map(|state| &state.values), Some(&states[(hour - span.first()) as usize]), "from {start}, hour {hour}");
        }
    }
    let mut cursor = Cursor::open(&path, &key("interned"), span, Interned).expect("open");
    assert!(cursor.verify_chain().expect("the chain holds") > 0);
}

#[test]
fn a_codecs_context_is_a_function_of_the_states_value_never_of_the_route() {
    let reviewer = [Named::of(&[]), Named::of(&[("b", 1), ("a", 2)]), Named::of(&[("b", 3), ("a", 2)])];
    assert_eq!(check_routes(&mut Interned, &reviewer), Ok(()));
    let mut rng = Rng(5);
    let mut values = Vec::new();
    let grown: Vec<Named> = (0..200)
        .map(|_| {
            for _ in 0..rng.below(4) {
                values.push((format!("c{}", rng.below(30)), rng.below(1000) as i64));
            }
            let pairs: Vec<(&str, i64)> = values.iter().map(|(key, value)| (key.as_str(), *value)).collect();
            Named::of(&pairs)
        })
        .collect();
    assert_eq!(check_routes(&mut Interned, &grown), Ok(()));
    let profile = Profile { rows: 20, columns: 3, change_per_mille: 700, rows_per_change: 4, churn_per_mille: 100 };
    assert_eq!(check_routes(&mut Keyed, &table_states(3, profile, 300)), Ok(()));
    assert_eq!(check_routes(&mut Opaque::default(), &opaque_states(3, 120, 400, 600)), Ok(()));
}

#[test]
fn a_one_hour_chunk_ends_with_its_hour_and_its_day() {
    for (name, hour) in [("a day's last hour", EPOCH + 23), ("a day's first hour", EPOCH + 24), ("inside a day", EPOCH + 30)] {
        let scratch = Scratch::new("one-hour");
        let path = scratch.file("t.bptl");
        let span = Span::new(hour, hour).expect("span");
        let states = table_states(3, Profile { rows: 3, columns: 2, change_per_mille: 500, rows_per_change: 1, churn_per_mille: 0 }, 1);
        let writer = Writer::create(&path, &key("one-hour"), span, Keyed::default(), &states[0]).expect("create");
        assert_eq!((writer.next_hour(), writer.next_day()), (None, None), "{name}: a one-hour chunk has nothing left to append");
        let frontier = writer.close().expect("close");
        assert_eq!((frontier.fine_through, frontier.coarse_through), (hour, Some(hour)), "{name}: the writer ends with its hour and its day");
        let mut cursor = Cursor::open(&path, &key("one-hour"), span, Keyed::default()).expect("open");
        assert_eq!((cursor.frontier().fine_through, cursor.frontier().coarse_through), (hour, Some(hour)), "{name}: a reader sees both");
        cursor.verify_chain().expect("the hour chain and the day chain agree");
        let position = cursor.seek(span.day_end(span.day_of(hour))).expect("seek the day's end");
        assert_eq!((position.shows, position.quality), (hour, Quality::Exact), "{name}");
        assert_eq!(cursor.state(), Some(&states[0]), "{name}: the day's end reads the hour's state");
        let resumed = Writer::resume(&path, &key("one-hour"), Keyed::default()).expect("resume");
        assert_eq!((resumed.next_hour(), resumed.next_day(), resumed.frontier().coarse_through), (None, None, Some(hour)), "{name}: a resumed writer finds the day already written");
    }
}

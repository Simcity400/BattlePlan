mod support;

use proptest::prelude::*;
use support::{Keyed, Opaque, Profile, Rng, Scratch, bake_coarse, bake_fine, key, known_hour, opaque_states, table_states};
use timeline::{Codec, Cursor, Quality, Span, Writer};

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

#[test]
fn fast_large_source_uses_sub_bases_keyframes_and_shares_coarse_bytes() {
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
    assert!(stats.sub_bases > 0, "{stats:?}");
    assert!(stats.keyframes >= 2, "{stats:?}");
    assert!(stats.shared_payloads > 0, "{stats:?}");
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

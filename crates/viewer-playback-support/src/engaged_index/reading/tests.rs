use super::*;
use std::time::Duration;
use viewer_layer_core::test_support::dual::{Campaign, Ticking, campaign};

const HOURS: u32 = 120;
const ANOTHER: &[u8] = b"another campaign";

fn written(seed: u64) -> Campaign {
    let tables: Vec<TableId> = pass_tables().into_iter().filter(|table| !table.schema().is_empty()).collect();
    campaign(seed, &tables, HOURS)
}

fn frame_of(read: Read) -> (Box<DecodedFrame>, Option<Arc<History>>) {
    match read {
        Read::Frame(frame, history) => (frame, history),
        Read::Gap(why) | Read::Refused(why) => panic!("the hour is a frame, not {why}"),
        Read::NotReady => panic!("the hour is a frame, not late"),
    }
}

#[test]
fn a_battle_result_opened_at_an_hour_never_visited_asks_the_reader_once_and_replays_nothing() {
    let written = written(401);
    let frames = Arc::new(Frames::new(&written.reader, Default::default()));
    let mut reading = Reading::new(Arc::clone(&frames), &[], ANOTHER.to_vec());
    let (frame, history) = frame_of(reading.read(0, 90, &Country::Recorded, None, None));
    assert_eq!(frame.hour, 90);
    assert!(history.is_none(), "a result folds no engagement history");
    assert_eq!(frames.asks(), 1, "the first picture is one lookup");
    assert_eq!(reading.folded(), 0, "no hour is replayed");
}

#[test]
fn a_live_battle_folds_its_hours_once_and_a_jump_inside_them_is_one_lookup() {
    let written = written(403);
    let frames = Arc::new(Frames::new(&written.reader, Default::default()));
    let mut reading = Reading::new(Arc::clone(&frames), &[], ANOTHER.to_vec());
    let country = Country::Recorded;
    let first = 60;
    let (frame, opened) = frame_of(reading.read(0, 90, &country, Some(first), None));
    assert_eq!(frame.hour, 90);
    let folded = (90 - (first - 1) + 1) as u64;
    assert_eq!(reading.folded(), folded, "the history is folded from the hour before the battle to the hour shown");
    assert_eq!(frames.asks(), folded + 1, "each folded hour and the shown hour is one lookup; no cursor steps");
    let opened = opened.expect("a live battle hands its history");
    for (at, hour) in [70, first - 1, 90, 61].into_iter().enumerate() {
        let (frame, history) = frame_of(reading.read(0, hour, &country, Some(first), None));
        assert_eq!(frame.hour, hour);
        assert!(Arc::ptr_eq(&opened, &history.expect("a live battle hands its history")), "a jump keeps the battle's history");
        assert_eq!(reading.folded(), folded, "a jump to hour {hour} inside the folded hours replays nothing");
        assert_eq!(frames.asks(), folded + 2 + at as u64, "a jump to hour {hour} is one lookup");
    }
    let asked = frames.asks();
    frame_of(reading.read(0, 100, &country, Some(first), None));
    assert_eq!(reading.folded(), folded + 10, "playing on folds only the hours not yet folded");
    assert_eq!(frames.asks(), asked + 11);
    frame_of(reading.read(0, 80, &Country::Slot { slot: 3, tag: "another viewer".into() }, Some(first), None));
    assert_eq!(reading.folded(), folded + 10 + (80 - (first - 1) + 1) as u64, "another viewing country folds its own history");
}

#[test]
fn a_late_answer_never_reaches_the_battle_as_a_reading_and_folds_nothing() {
    let written = written(405);
    let clock = Arc::new(Ticking::new(Duration::from_millis(1)));
    let (reader, _) = written.clocked(Arc::clone(&clock) as Arc<dyn recording::Clock>);
    let frames = Arc::new(Frames::new(&reader, Default::default()));
    let mut reading = Reading::new(Arc::clone(&frames), &[], ANOTHER.to_vec());
    let country = Country::Recorded;
    assert!(matches!(reading.read(0, 100, &country, Some(70), Some(clock.after(0))), Read::NotReady), "a late live hour is not ready");
    assert_eq!(reading.folded(), 0, "a late fold advances no history");
    assert!(matches!(reading.read(0, 40, &country, None, Some(clock.after(0))), Read::NotReady), "a late result hour is not ready");
    let (frame, _) = frame_of(reading.read(0, 100, &country, Some(70), None));
    assert_eq!(frame.hour, 100, "read in time, the hour is the asked one");
    assert_eq!(reading.folded(), (100 - 69 + 1) as u64);
}

#[test]
fn a_battle_s_frame_through_the_reader_holds_today_s_standing_and_keys() {
    use replay_columnar::manifest::Status;
    use replay_frame::frame::TableView;
    use viewer_layer_core::playhead_host::views::view;
    use viewer_layer_core::test_support::dual::{plain, plain_campaign};
    let keyed = |table: &TableId| table.check_key(1).is_ok();
    let every: Vec<TableId> = pass_tables().into_iter().filter(|table| !table.schema().is_empty() && !replay_data::rows::LOGS.contains(table) && keyed(table)).collect();
    let numbers: Vec<TableId> = every.iter().copied().filter(|&table| plain(table)).collect();
    let (mut compared, mut complete) = (0, 0);
    for (written, tables) in [(written(407), every), (plain_campaign(408, &numbers, HOURS), numbers.clone())] {
        let frames = Arc::new(Frames::new(&written.reader, Default::default()));
        let mut reading = Reading::new(Arc::clone(&frames), &[], ANOTHER.to_vec());
        for hour in [3, 117, 40, 41, 0, 88] {
            let (frame, _) = frame_of(reading.read(0, hour, &Country::Recorded, None, None));
            for &table in &tables {
                let kinds = &written.kinds[table.index()];
                let columns: Vec<usize> = (0..kinds.len()).collect();
                let old = written.old_mirror(table, &columns, true, hour);
                let view = &*frame.tables[table.index()];
                match old.status() {
                    Some(Status::Complete) => match (view::make(table, &old, (kinds.as_slice(), u64::MAX), false, &mut Vec::new()).0, view) {
                        (TableView::Complete(_), TableView::Complete(rows)) => {
                            assert_eq!(rows.len(), old.rows().count(), "{table:?} at hour {hour}");
                            assert!(old.rows().all(|slot| old.key(slot).is_some_and(|key| rows.contains_key(key))), "{table:?} at hour {hour}: the same keys");
                            complete += 1;
                        }
                        (TableView::Unavailable { .. }, TableView::Unavailable { .. }) => {}
                        (today, _) => panic!("{table:?} at hour {hour}: today's frame holds {today:?}, the reader's {view:?}"),
                    },
                    Some(Status::NotRecorded) => assert!(matches!(view, TableView::NotRecorded { .. }), "{table:?} at hour {hour} reads {view:?}"),
                    Some(Status::Unavailable { .. }) => assert_eq!(view, &TableView::Unavailable { reason: old.reason().unwrap_or_default().to_owned() }, "{table:?} at hour {hour}"),
                    other => panic!("{table:?} at hour {hour}: the campaign wrote no {other:?}"),
                }
                compared += 1;
            }
        }
        assert!(matches!(reading.read(0, HOURS as Hour + 3, &Country::Recorded, None, None), Read::Gap(_)), "an hour off the line is a gap, as today's seek says");
    }
    assert!(compared > 100 && complete > 30, "real tables compared: {compared}, with rows: {complete}");
}

#[test]
fn a_load_whose_loaded_hour_was_never_written_starts_unknown_and_a_load_at_its_first_hour_continues_as_today() {
    use crate::engaged_index::{continuity, native_load};
    use replay_frame::branches::{BranchReason, BranchStart, Parentage};
    use viewer_engagements::engaged::Continuity;
    use viewer_layer_core::test_support::dual::loaded_runs;
    let second: Hour = 50;
    for loaded in [Some(second), Some(second - 6), None] {
        let runs = loaded_runs(409, &[], 80, second, loaded);
        let held = runs.reader.branches().runs.clone();
        let start = BranchStart { id: 1, session: 1, loaded_hour: loaded, first_hour: second, parent: Parentage::Unknown, reason: BranchReason::LoadSignal };
        let today = native_load(&start);
        let mut compared = 0;
        for (at, stretch) in runs.line.stretches.iter().enumerate() {
            let piece_load = if at > 0 { today.filter(|hour| (stretch.first..=stretch.last).contains(hour)) } else { None };
            for hour in stretch.first..=stretch.last {
                let today_restart = at > 0 && stretch.first == hour && piece_load != Some(hour);
                let (load, restart) = starts(&runs.line, &held, hour);
                assert_eq!((load == Some(hour), restart), (piece_load == Some(hour), today_restart), "loaded {loaded:?}, hour {hour}: the fold continues as today's");
                if hour == second {
                    let flow = continuity(Some((hour - 1, true)), hour, load, restart);
                    if loaded == Some(second) {
                        assert!(matches!(flow, Continuity::Load), "a run loaded at its first hour continues as a load");
                    } else {
                        assert!(matches!(flow, Continuity::Gap), "loaded {loaded:?}: a load never written starts unknown, as a gap");
                    }
                }
                compared += 1;
            }
        }
        assert_eq!(compared, 130, "both stretches of the line are compared");
    }
}
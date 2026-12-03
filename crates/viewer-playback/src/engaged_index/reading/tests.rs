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
    let written = written(407);
    let tables: Vec<TableId> = pass_tables().into_iter().filter(|table| !table.schema().is_empty() && !replay_data::rows::LOGS.contains(table)).collect();
    let frames = Arc::new(Frames::new(&written.reader, Default::default()));
    let mut reading = Reading::new(Arc::clone(&frames), &[], ANOTHER.to_vec());
    let mut compared = 0;
    for hour in [3, 117, 40, 41, 0, 88] {
        let (frame, _) = frame_of(reading.read(0, hour, &Country::Recorded, None, None));
        for &table in &tables {
            let old = written.old_mirror(table, &[], true, hour);
            let view = &*frame.tables[table.index()];
            match old.status() {
                Some(Status::Complete) => {
                    let TableView::Complete(rows) = view else { panic!("{table:?} at hour {hour} reads {view:?}") };
                    assert_eq!(rows.len(), old.rows().count(), "{table:?} at hour {hour}");
                    assert!(old.rows().all(|slot| old.key(slot).is_some_and(|key| rows.contains_key(key))), "{table:?} at hour {hour}: the same keys");
                }
                Some(Status::NotRecorded) => assert!(matches!(view, TableView::NotRecorded { .. }), "{table:?} at hour {hour} reads {view:?}"),
                Some(Status::Unavailable { .. }) => assert_eq!(view, &TableView::Unavailable { reason: old.reason().unwrap_or_default().to_owned() }, "{table:?} at hour {hour}"),
                other => panic!("{table:?} at hour {hour}: the campaign wrote no {other:?}"),
            }
            compared += 1;
        }
    }
    assert!(compared > 100, "real tables compared: {compared}");
    assert!(matches!(reading.read(0, HOURS as Hour + 3, &Country::Recorded, None, None), Read::Gap(_)), "an hour off the line is a gap, as today's seek says");
}

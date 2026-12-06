use super::*;
use replay_frame::frame::TableView;

#[test]
fn the_document_s_frame_read_through_the_reader_holds_today_s_standing_and_live_keys_at_any_hour() {
    use replay_columnar::manifest::Status;
    use viewer_layer_core::test_support::dual::{Rng, plain, plain_campaign};
    let tables: Vec<TableId> = dashboard_base::map_tables::selected_tables().iter().copied().filter(|&table| plain(table)).take(12).collect();
    assert!(!tables.is_empty(), "the map reads tables of plain numbers");
    let hours: Hour = 120;
    let campaign = plain_campaign(91, &tables, hours as u32);
    let mut source = MapSource::reading(campaign.reader.clone(), recording::Choices::default());
    let mut rng = Rng::new(92);
    let mut hour: Hour = 0;
    for _ in 0..40 {
        hour = match rng.below(3) {
            0 => (hour + 1).min(hours - 1),
            1 => (hour - 1 - rng.below(8) as Hour).max(0),
            _ => rng.below(hours as u64) as Hour,
        };
        let Current::Frame(frame) = source.read(0, hour).expect("an hour is read") else {
            panic!("hour {hour} on the line is a frame");
        };
        assert_eq!(frame.hour, hour);
        for &table in &tables {
            let old = campaign.old_mirror(table, &[], true, hour);
            let view = &*frame.tables[table.index()];
            match old.status() {
                Some(Status::Complete) => {
                    let TableView::Complete(rows) = view else { panic!("{table:?} at hour {hour} reads {view:?}") };
                    assert_eq!(rows.len(), old.rows().count(), "{table:?} at hour {hour}: one row per live key");
                    assert!(old.rows().all(|slot| old.key(slot).is_some_and(|key| rows.contains_key(key))), "{table:?} at hour {hour}: the same keys");
                }
                Some(Status::NotRecorded) => assert!(matches!(view, TableView::NotRecorded { .. }), "{table:?} at hour {hour} reads {view:?}"),
                Some(Status::Unavailable { .. }) => assert_eq!(view, &TableView::Unavailable { reason: old.reason().unwrap_or_default().to_owned() }, "{table:?} at hour {hour}"),
                other => panic!("{table:?} at hour {hour}: the campaign wrote no {other:?}"),
            }
        }
    }
    assert_eq!(source.read(0, hours + 3).expect("an hour off the line is answered"), Current::Gap { branch: 0, hour: hours + 3, reason: "hour was not recorded".into() });
}

#[test]
fn air_rosters_are_sampled_through_the_reader_at_the_hour_and_a_branch_it_does_not_name_is_refused() {
    use viewer_layer_core::test_support::dual::{Rng, campaign};
    let tables = [TableId::AirDailyRoster, TableId::CountryLinks];
    let hours: Hour = 120;
    let campaign = campaign(95, &tables, hours as u32);
    let mut source = MapSource::reading(campaign.reader.clone(), recording::Choices::default());
    let rosters = ReaderRosters::new(campaign.reader.clone(), recording::Choices::default());
    let mut rng = Rng::new(96);
    for _ in 0..40 {
        let hour = rng.below(hours as u64) as Hour;
        let span = rosters.span(0, hour, &|| false).expect("a sample at a recorded hour");
        assert_eq!((span.first, span.last), (hour, hour));
        let [(at, sample)] = &span.samples[..] else { panic!("one sample at hour {hour}, got {}", span.samples.len()) };
        assert_eq!(*at, hour);
        let Current::Frame(frame) = source.read(0, hour).expect("an hour is read") else { panic!("hour {hour} is a frame") };
        assert_eq!(sample, &roster(&frame), "the roster of hour {hour}");
        assert_eq!(rosters.first_hour(0, hour), Some(Some(0)), "the line's one stretch opens at hour 0");
    }
    assert_eq!(rosters.first_hour(0, -5), Some(None), "an hour before the line has no first hour");
    let unknown = 77;
    assert!(!campaign.reader.branches().branches.iter().any(|branch| branch.id == unknown));
    assert_eq!(rosters.first_hour(unknown, 10), Some(None), "a branch the reader does not name has no first hour, and never the recording's");
    let span = rosters.span(unknown, 10, &|| false).expect("a named refusal is a sample");
    assert!(matches!(&span.samples[..], [(10, Err(why))] if why.contains("no such branch")), "{:?}", span.samples.iter().map(|(hour, sample)| (*hour, sample.as_ref().err().cloned())).collect::<Vec<_>>());
    let refused = source.read(unknown, 10).expect("an unknown branch is answered");
    assert!(matches!(&refused, Current::Refused { reason, .. } if reason.contains("no such branch")), "{refused:?}");
}
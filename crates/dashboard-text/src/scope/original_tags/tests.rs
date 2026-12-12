use crate::scope::{OriginalTagLists, tests::dynamic_frame};
use replay_data::rows::{Recorded, TableId, TableRows};
use replay_frame::frame::TableView;

#[test]
fn native_list_snapshots_keep_order_duplicates_and_independent_failures() {
    let mut frame = dynamic_frame(10, ["GER", "GER", ""], [1, 1, 1, 0]);
    if let TableView::Complete(TableRows::ReservedCountryNaming(rows)) =
        &mut *frame.tables[TableId::ReservedCountryNaming.index()]
    {
        rows[0].original_tag_buckets = Recorded::Value(Some(vec![
            vec![],
            vec![0, 202, 201, 202, 100],
            vec![],
            vec![],
            vec![],
        ]));
        rows[0].country_array = Recorded::Value(Some(vec![0, 202, 100, 201, 202]));
    }
    let snapshot = OriginalTagLists::read(&frame);
    assert_eq!(snapshot.bucket(1), Ok(&[0, 202, 201, 202, 100][..]));
    assert_eq!(snapshot.country_array(), Ok(&[0, 202, 100, 201, 202][..]));
    for value in [Recorded::NotRecorded, Recorded::Value(None)] {
        if let TableView::Complete(TableRows::ReservedCountryNaming(rows)) =
            &mut *frame.tables[TableId::ReservedCountryNaming.index()]
        {
            rows[0].original_tag_buckets = value;
        }
        let snapshot = OriginalTagLists::read(&frame);
        assert!(snapshot.bucket(1).is_err());
        assert!(snapshot.country_array().is_ok());
    }
    *frame.tables[TableId::ReservedCountryNaming.index()] =
        TableView::Complete(TableRows::ReservedCountryNaming(Vec::new()));
    assert!(
        OriginalTagLists::read(&frame)
            .bucket(1)
            .unwrap_err()
            .contains("singleton")
    );
    *frame.tables[TableId::ReservedCountryNaming.index()] = TableView::Unavailable {
        reason: "not sampled".into(),
    };
    assert!(OriginalTagLists::read(&frame).country_array().is_err());
}

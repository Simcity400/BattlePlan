use crate::test_support::written;
use replay_capture_spool::spool::Record;
use replay_data::rows::TableId;
use replay_frame::frame::TableUpdate;
use std::{fs, path::Path};

#[test]
fn exact_metrics_cli_routes_both_forms_and_refuses_recorded_failure() {
    let directory = crate::test_support::allocation_test_directory("exact-metrics");
    let path = directory.join("synthetic.battleplan");
    fs::write(
        &path,
        written(crate::test_support::allocation_records()).bytes(),
    )
    .unwrap();
    let args = vec![path.into_os_string(), "9".into(), "2".into(), "4".into()];
    crate::recording::command(args.clone()).unwrap();
    let mut explicit = vec!["metrics".into()];
    explicit.extend(args.clone());
    crate::recording::command(explicit).unwrap();
    let mut failed = crate::test_support::allocation_records();
    for record in &mut failed {
        if let Record::Frame(frame) = record {
            frame.tables[TableId::Countries.index()] = TableUpdate::Unavailable {
                reason: "synthetic acquisition failure".into(),
            };
        }
    }
    fs::write(Path::new(&args[0]), written(failed).bytes()).unwrap();
    assert!(
        crate::recording::command(args)
            .unwrap_err()
            .contains("recorded failures")
    );
}


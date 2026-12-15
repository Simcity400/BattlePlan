use super::*;
use content_reader_save::DivisionTemplate;
use replay_data::rows::{SubunitDesign, TableRows};
use replay_frame::frame::TableView;

const INFANTRY: u32 = 41;
const ENGINEER: u32 = 42;
const SLOT: i32 = 24 * 1_000 + 22;

fn tokens() -> TokenNames<'static> {
    [(INFANTRY, b"infantry".as_slice()), (ENGINEER, b"engineer".as_slice())].into_iter().collect()
}

fn design(scope: u32, token: u32) -> SubunitDesignRow {
    SubunitDesignRow { scope, token, design: SubunitDesign { stats: vec![0; 78], ..SubunitDesign::default() }, listing: Default::default() }
}

fn run(rows: Vec<SubunitDesignRow>, hour: i32) -> Report {
    let (mut frame, mut save, _, _) = crate::fixtures::fixture();
    save.division_templates.insert(
        500,
        DivisionTemplate {
            template: 500,
            country: b"GER".to_vec(),
            composition: [((0, 0, 0), b"infantry".to_vec()), ((0, 0, 1), b"infantry".to_vec()), ((1, 0, 0), b"engineer".to_vec())].into_iter().collect(),
            ..DivisionTemplate::default()
        },
    );
    frame.hour = hour;
    *frame.tables[TableId::SubunitDesigns.index()] = TableView::Complete(TableRows::SubunitDesigns(rows));
    let countries = crate::country_context(&frame).unwrap();
    let mut report = Report::default();
    compare(&frame, &save, &countries, &tokens(), &mut report).unwrap();
    report
}

#[test]
fn every_saved_template_sub_unit_has_its_countrys_or_the_global_stat_block() {
    let report = run(vec![design(102, INFANTRY), design(SubunitDesignRow::GLOBAL, ENGINEER)], SLOT);
    assert!(report.differences.is_empty(), "{:?}", report.differences);
    assert_eq!(report.compared_tables[TABLE], 3);
}

#[test]
fn a_sub_unit_without_a_recorded_stat_block_is_a_named_difference() {
    let report = run(vec![design(102, INFANTRY)], SLOT);
    assert_eq!(report.differences.len(), 1, "{:?}", report.differences);
    assert!(report.differences[0].contains("sub-unit engineer"), "{:?}", report.differences);
    let report = run(Vec::new(), SLOT);
    assert_eq!(report.differences.len(), 3, "an empty table leaves every saved sub-unit uncovered: {:?}", report.differences);
}

#[test]
fn rows_read_at_another_hour_are_not_compared() {
    let report = run(Vec::new(), SLOT + 1);
    assert!(report.differences.is_empty());
    assert!(!report.compared_tables.contains_key(TABLE));
}

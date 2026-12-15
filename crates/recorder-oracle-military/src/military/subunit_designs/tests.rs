use super::*;
use content_reader_save::DivisionTemplate;
use replay_data::rows::{DesignCountryModifierRow, Recorded, SubunitAdjuster, SubunitAdjusters, SubunitDesign, TableRows};
use replay_frame::frame::TableView;

const INFANTRY: u32 = 41;
const ENGINEER: u32 = 42;
const SLOT: i32 = 24 * 1_000 + 22;

fn tokens() -> TokenNames<'static> {
    [(INFANTRY, b"infantry".as_slice()), (ENGINEER, b"engineer".as_slice())].into_iter().collect()
}

fn design(scope: u32, token: u32) -> SubunitDesignRow {
    SubunitDesignRow { scope, token, design: SubunitDesign { stats: vec![0; 78], ..SubunitDesign::default() }, listing: Default::default(), cost_modifier: Default::default(), adjusters: adjusters(2) }
}

fn adjusters(terrain: usize) -> Recorded<SubunitAdjusters> {
    Recorded::Value(SubunitAdjusters { fixed: vec![SubunitAdjuster::default(); SubunitAdjusters::FIXED], terrain: vec![SubunitAdjuster::default(); terrain] })
}

fn run(rows: Vec<SubunitDesignRow>, hour: i32) -> Report {
    run_with(rows, Some(vec![modifier(102, DesignCountryModifierRow::BRIGADE_HEIGHT, Some(0))]), hour)
}

fn run_with(rows: Vec<SubunitDesignRow>, modifiers: Option<Vec<DesignCountryModifierRow>>, hour: i32) -> Report {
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
    if let Some(modifiers) = modifiers {
        *frame.tables[TableId::DesignCountryModifiers.index()] = TableView::Complete(TableRows::DesignCountryModifiers(modifiers));
    }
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

fn modifier(country: u32, modifier: u32, value: Option<i64>) -> DesignCountryModifierRow {
    DesignCountryModifierRow { country, modifier, value, failure: if value.is_some() { 0 } else { 2 } }
}

#[test]
fn every_saved_template_sub_unit_has_an_edit_cost_key_and_its_country_readable_designer_modifiers() {
    let keyed = |scope, token, key: Recorded<u32>| SubunitDesignRow { cost_modifier: key, ..design(scope, token) };
    let rows = vec![keyed(SubunitDesignRow::GLOBAL, ENGINEER, Recorded::Value(0x301)), keyed(102, INFANTRY, Recorded::Value(0x300))];
    let height = modifier(102, DesignCountryModifierRow::BRIGADE_HEIGHT, Some(0));
    let report = run_with(rows.clone(), Some(vec![height.clone()]), SLOT);
    assert!(report.differences.is_empty(), "a zero factor is implied beside the brigade height: {:?}", report.differences);
    let report = run_with(rows.clone(), Some(Vec::new()), SLOT);
    assert_eq!(report.differences.len(), 1, "a country without its brigade height is named once: {:?}", report.differences);
    assert!(report.differences[0].contains("brigade_height"), "{:?}", report.differences);
    let report = run_with(rows, Some(vec![height, modifier(102, 0x300, None)]), SLOT);
    assert_eq!(report.differences.len(), 2, "each saved battalion whose country factor failed to read: {:?}", report.differences);
    let older = vec![keyed(SubunitDesignRow::GLOBAL, ENGINEER, Recorded::Value(0x301)), keyed(102, INFANTRY, Recorded::NotRecorded)];
    let report = run_with(older, None, SLOT);
    assert_eq!(report.differences.len(), 2, "a sub-unit without its edit cost key: {:?}", report.differences);
    assert!(report.differences.iter().all(|difference| difference.contains("edit_cost_modifier")), "{:?}", report.differences);
}

#[test]
fn every_saved_template_sub_unit_has_its_own_adjusters_for_every_terrain() {
    let adjusted = |scope, token, adjusters| SubunitDesignRow { adjusters, ..design(scope, token) };
    let rows = vec![adjusted(SubunitDesignRow::GLOBAL, INFANTRY, adjusters(3)), adjusted(SubunitDesignRow::GLOBAL, ENGINEER, adjusters(3)), adjusted(102, INFANTRY, adjusters(3))];
    let report = run(rows.clone(), SLOT);
    assert!(report.differences.is_empty(), "{:?}", report.differences);
    let mut unread = rows.clone();
    unread[2].adjusters = Recorded::NotRecorded;
    let report = run(unread, SLOT);
    assert_eq!(report.differences.len(), 2, "each saved battalion whose country's adjusters were not read: {:?}", report.differences);
    assert!(report.differences.iter().all(|difference| difference.contains("adjusters")), "{:?}", report.differences);
    let mut short = rows;
    short[2].adjusters = adjusters(2);
    let report = run(short, SLOT);
    assert_eq!(report.differences.len(), 2, "a country's sub-unit missing a terrain the global definition has: {:?}", report.differences);
}

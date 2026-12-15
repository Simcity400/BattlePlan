use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use dataset_fixtures::{hands_over, keyed_states, states};
use native_production::conversions;
use replay_data::rows::{
    CampaignRow, ConversionSource, CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, OutputPurpose, ProductionLineConversionRow, ProductionLineOutputRow, ProductionLineRow, Recorded, TableId, TagNameRow,
    VariantDefinitionRow,
};
use timeline::Span;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

const KRR: u32 = 100;
const OLD: u64 = 1001;
const OLDER: u64 = 1002;
const NEW: u64 = 1003;
const TANKS: u32 = 7;

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    identities.push("KRR", 0, Identity { name: TextValue::Known(Text::new("Korrland").unwrap()), paint: Paint::Series(0), art: None });
    let mut names = Names::default();
    names.insert("zq_tank", "Zeqq Tank");
    Facts { identities: Arc::new(identities), names: Arc::new(names), ..Facts::default() }
}

fn output(line: u64, ordinal: u32, units: i64, spent: i64, ended: bool) -> ProductionLineOutputRow {
    ProductionLineOutputRow {
        line,
        ordinal,
        country: KRR,
        variant: NEW,
        units,
        exact: true,
        observed_since_creation: true,
        ended,
        spent_raw: Recorded::Value(Some(spent)),
        purpose: Recorded::Value(OutputPurpose::Converted.raw()),
        ..Default::default()
    }
}

fn source(line: u64, ordinal: u32, design: Option<u64>, latest_hour: i32) -> ProductionLineConversionRow {
    let state = if design.is_some() { ConversionSource::Design } else { ConversionSource::NoStock };
    ProductionLineConversionRow { line, ordinal, source: design.unwrap_or(0), state: state.raw(), latest_hour }
}

fn campaign(sources: bool) -> Campaign {
    campaign_read(sources, None)
}

fn campaign_read(sources: bool, start_gone_from: Option<i32>) -> Campaign {
    let recorded = recording(6, |s, h| {
        let h = h as i32;
        if let Some(gone) = start_gone_from {
            if h < gone {
                snapshot(s, TableId::Campaign, &[CampaignRow { id: b"campaign".to_vec(), start: Some(0).into() }]);
            } else {
                snapshot::<CampaignRow>(s, TableId::Campaign, &[]);
            }
        }
        let watched = |row: ProductionLineOutputRow| ProductionLineOutputRow { observed_since_creation: start_gone_from.is_none(), ..row };
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: TANKS, literal: b"zq_tank".to_vec() }]);
        let design = |id, name: &str| VariantDefinitionRow { id, equipment_token: TANKS, archetype_token: TANKS, creator_link: KRR, display_name: name.as_bytes().to_vec(), ..Default::default() };
        snapshot(s, TableId::VariantDefinitions, &[design(OLD, "Zeqq Tank Mk1"), design(OLDER, "Zeqq Tank Mk0"), design(NEW, "Zeqq Tank Mk2")]);
        if h < 4 {
            snapshot(s, TableId::ProductionLines, &[ProductionLineRow { handle: 501, country: KRR, variant: NEW, active_factories: 5, ..Default::default() }]);
        } else {
            snapshot::<ProductionLineRow>(s, TableId::ProductionLines, &[]);
        }
        let hour = i64::from(h);
        let mut outputs = vec![watched(output(502, 0, 0, 0, h >= 4))];
        let mut converted = vec![source(502, 0, None, 0)];
        if h < 5 {
            outputs.push(watched(output(501, 0, hour.min(2), 100_000 * (hour.min(2) + 1), h >= 4)));
            converted.push(source(501, 0, Some(OLD), h.min(2)));
        }
        if (2..5).contains(&h) {
            outputs.push(watched(output(501, 1, hour - 2, 50_000 * (hour - 1), h >= 4)));
            converted.push(source(501, 1, Some(OLDER), h));
        }
        if start_gone_from.is_some_and(|gone| h > gone) {
            outputs.push(watched(output(503, 0, 1, 100_000, false)));
            converted.push(source(503, 0, None, h));
        }
        snapshot(s, TableId::ProductionLineOutput, &outputs);
        if sources {
            snapshot(s, TableId::ProductionLineConversions, &converted);
        }
    });
    Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 5)], span: Span::new(0, 5).unwrap(), witnessed: BTreeMap::new() }
}

fn cell<'s>(state: &'s State, key: &str, column: &str) -> &'s Cell {
    let row = state.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key} missing"));
    state.table.cell(row, state.table.column(column).unwrap())
}

fn shown(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(TextValue::Known(text) | TextValue::Partial { text, .. }) => Some(text.as_str()),
        _ => None,
    }
}

fn ic(raw: i128) -> Cell {
    Cell::Value(Value::known(Fixed::new(raw, 5).unwrap()))
}

fn why(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Value(Value::NotRecorded(why) | Value::NotApplicable(why)) | Cell::Text(TextValue::NotRecorded(why) | TextValue::NotApplicable(why)) => Some(why.as_str()),
        _ => None,
    }
}

const FROM_OLD: &str = "KRR#0/t7/v1003/l501/v1001";
const FROM_OLDER: &str = "KRR#0/t7/v1003/l501/v1002";
const NO_STOCK: &str = "KRR#0/t7/v1003/l502/none";

#[test]
fn each_design_converted_from_keeps_its_ic_after_the_line_ends() {
    let by_hour = states(&campaign(true), Registration::Chain(&conversions::DATASET), &conversions::CONVERSIONS.instance(conversions::CONVERSIONS.defaults()));
    let h1 = &by_hour[&1];
    assert_eq!(h1.missing, None);
    assert!(shown(cell(h1, FROM_OLD, "from")).is_some_and(|name| name.contains("Mk1")));
    assert!(shown(cell(h1, FROM_OLD, "to")).is_some_and(|name| name.contains("Mk2")));
    assert_eq!(shown(cell(h1, FROM_OLD, "type")), Some("Zeqq Tank"));
    assert_eq!(cell(h1, FROM_OLD, "ic"), &ic(200_000));
    assert_eq!(cell(h1, FROM_OLD, "factories"), &Cell::Value(Value::known(Fixed::integer(5))));
    assert_eq!(why(cell(h1, NO_STOCK, "from")), Some(ConversionSource::NO_STOCK));

    let h3 = &by_hour[&3];
    assert_eq!(cell(h3, FROM_OLD, "ic"), &ic(300_000));
    assert_eq!(cell(h3, FROM_OLDER, "ic"), &ic(100_000));
    assert_eq!(why(cell(h3, FROM_OLD, "factories")), Some(conversions::EARLIER), "the factories are the line's, shown on the source it draws from now");
    assert_eq!(cell(h3, FROM_OLDER, "factories"), &Cell::Value(Value::known(Fixed::integer(5))));

    let h5 = &by_hour[&5];
    assert_eq!(cell(h5, FROM_OLD, "ic"), &ic(300_000), "a source keeps its IC after its rows leave the table");
    assert_eq!(cell(h5, FROM_OLDER, "ic"), &ic(150_000));
    assert_eq!(cell(h5, FROM_OLDER, "units"), &Cell::Value(Value::known(Fixed::integer(2))));
    assert_eq!(why(cell(h5, FROM_OLDER, "factories")), Some(conversions::ENDED));
}

#[test]
fn a_recording_without_conversion_sources_shows_one_unread_row_per_line() {
    let by_hour = states(&campaign(false), Registration::Chain(&conversions::DATASET), &conversions::CONVERSIONS.instance(conversions::CONVERSIONS.defaults()));
    let h3 = &by_hour[&3];
    assert_eq!(h3.missing, None);
    let unread = "KRR#0/t7/v1003/l501/unread";
    assert_eq!(why(cell(h3, unread, "from")), Some(conversions::SOURCES_PREDATE), "a recording made before the sources were recorded says so in the player's words");
    assert_eq!(cell(h3, unread, "ic"), &ic(400_000), "the line's whole Converted IC, not split by source");
    assert!(h3.table.position(&RowKey::from(FROM_OLD)).is_none());
}

fn instance() -> dataset::Instance {
    conversions::CONVERSIONS.instance(conversions::CONVERSIONS.defaults())
}

#[test]
fn conversions_hand_over_at_any_hour_and_read_back_from_their_stored_form() {
    for sources in [true, false] {
        let campaign = campaign(sources);
        hands_over(&campaign, Registration::Chain(&conversions::DATASET), &instance()).unwrap();
        dataset_fixtures::shapes::property(&campaign, Registration::Chain(&conversions::DATASET), &instance(), 16).unwrap();
    }
    let started = campaign_read(true, Some(2));
    let at = &states(&started, Registration::Chain(&conversions::DATASET), &instance())[&5];
    assert_eq!(cell(at, "KRR#0/t7/v1003/l503/none", "ic"), &ic(100_000), "a line first seen after the Campaign row was gone, counted from the campaign's start read before then, is counted its whole life");
    hands_over(&started, Registration::Chain(&conversions::DATASET), &instance()).unwrap();
}

#[test]
fn the_reader_names_each_conversion_as_the_fold_does_from_name_keys_that_hold_no_name() {
    for sources in [true, false] {
        let named = campaign(sources);
        let plain = Campaign { facts: Facts { names: Arc::new(Names::default()), ..named.facts.clone() }, ..campaign(sources) };
        let localised = keyed_states(&named, Registration::Chain(&conversions::DATASET), &instance());
        let unnamed = keyed_states(&plain, Registration::Chain(&conversions::DATASET), &instance());
        for ((hour, state, keys), (_, _, plain_keys)) in localised.iter().zip(&unnamed) {
            assert_eq!(keys, plain_keys, "hour {hour}: a row's name key does not depend on the recording's localisation");
            assert_eq!(keys.len(), state.table.rows().len(), "hour {hour}: every row has a name key");
            for row in state.table.rows() {
                let Some(dataset::keyed::Named::Cells(cells)) = conversions::named(&named.facts, "", keys.get(row.key.as_str()), *hour) else { panic!("hour {hour}: row {} is not named", row.key.as_str()) };
                let held: Vec<&Cell> = conversions::NAMED_COLUMNS.iter().map(|column| &row.cells[state.table.column(column).unwrap()]).collect();
                assert_eq!(cells.iter().collect::<Vec<_>>(), held, "hour {hour}: row {} is named on read as the fold names it", row.key.as_str());
            }
        }
    }
}

fn loaded(missed: bool) -> Campaign {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (5, 3)], |s, run, ordinal| {
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: TANKS, literal: b"zq_tank".to_vec() }]);
        let design = |id, name: &str| VariantDefinitionRow { id, equipment_token: TANKS, archetype_token: TANKS, creator_link: KRR, display_name: name.as_bytes().to_vec(), ..Default::default() };
        snapshot(s, TableId::VariantDefinitions, &[design(OLD, "Zeqq Tank Mk1"), design(NEW, "Zeqq Tank Mk2")]);
        snapshot(s, TableId::ProductionLines, &[ProductionLineRow { handle: 501, country: KRR, variant: NEW, active_factories: 5, ..Default::default() }]);
        let (since, hour) = (if run == 0 { 1 } else { 5 }, i64::from(ordinal));
        snapshot(s, TableId::ProductionLineOutput, &[ProductionLineOutputRow { since_hour: since, ..output(501, 0, hour + 1, 100_000 * (hour + 1), false) }]);
        snapshot(s, TableId::ProductionLineConversions, &[source(501, 0, Some(OLD), since + ordinal as i32)]);
    });
    let last = if missed { 3 } else { 4 };
    Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, last), (1, 5, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn a_line_converting_across_a_load_counts_on_and_is_at_least_what_was_recorded_when_the_load_missed_hours() {
    let key = "KRR#0/t7/v1003/l501/v1001";
    let whole = states(&loaded(false), Registration::Chain(&conversions::DATASET), &instance());
    let mut first_lost = dataset::uncounted::Uncounted::new();
    first_lost.joined(dataset::fold::Seam { last: 4, first: 5, handed: 4 });
    first_lost.missed(5);
    let first_why = first_lost.since(1).expect("the run's first hour");
    let first_at_least = |raw: i128, scale: u8| Cell::Value(Value::partial(Fixed::new(raw, scale).unwrap(), dataset::rows::reason(&first_why), Bound::AtLeast));
    assert_eq!(cell(&whole[&7], key, "units"), &first_at_least(8, 0), "the units before the load are kept and the new run's are added, and the run's first hour, the hour after its parent's last, makes them a lower bound that names it");
    assert_eq!(cell(&whole[&7], key, "ic"), &first_at_least(800_000, 5));
    let missed = states(&loaded(true), Registration::Chain(&conversions::DATASET), &instance());
    let mut unread = dataset::uncounted::Uncounted::new();
    unread.joined(dataset::fold::Seam { last: 3, first: 5, handed: 3 });
    unread.gap(4);
    unread.missed(5);
    let why = unread.since(1).expect("the hour no session read");
    let at_least = |raw: i128, scale: u8| Cell::Value(Value::partial(Fixed::new(raw, scale).unwrap(), dataset::rows::reason(&why), Bound::AtLeast));
    assert_eq!(cell(&missed[&3], key, "units"), &Cell::Value(Value::known(Fixed::integer(4))), "before the load nothing was missed");
    assert_eq!(cell(&missed[&7], key, "units"), &at_least(7, 0), "the hour the recording missed at the load makes the units a lower bound that names it");
    assert_eq!(cell(&missed[&7], key, "ic"), &at_least(700_000, 5));
    hands_over(&loaded(true), Registration::Chain(&conversions::DATASET), &instance()).unwrap();
}

fn line_output(line: u64, ordinal: u32, since: i32, purpose: OutputPurpose, observed: bool, units: i64) -> ProductionLineOutputRow {
    ProductionLineOutputRow {
        line,
        ordinal,
        country: KRR,
        variant: NEW,
        units,
        since_hour: since,
        observed_since_creation: observed,
        exact: true,
        spent_raw: Recorded::Value(Some(100_000 * units)),
        purpose: Recorded::Value(purpose.raw()),
        ..Default::default()
    }
}

fn base_tables(s: &mut replay_journal::synthetic::Synthetic) {
    snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
    snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
    snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
    snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }]);
    snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: TANKS, literal: b"zq_tank".to_vec() }]);
    let design = |id, name: &str| VariantDefinitionRow { id, equipment_token: TANKS, archetype_token: TANKS, creator_link: KRR, display_name: name.as_bytes().to_vec(), ..Default::default() };
    snapshot(s, TableId::VariantDefinitions, &[design(OLD, "Zeqq Tank Mk1"), design(NEW, "Zeqq Tank Mk2")]);
    snapshot(s, TableId::ProductionLines, &[ProductionLineRow { handle: 501, country: KRR, variant: NEW, active_factories: 5, ..Default::default() }]);
}

#[test]
fn a_line_that_began_converting_after_a_load_is_counted_from_its_creation_by_its_other_output() {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (5, 3)], |s, run, ordinal| {
        base_tables(s);
        let rows = if run == 0 {
            vec![line_output(501, 0, 1, OutputPurpose::New, true, i64::from(ordinal))]
        } else {
            vec![line_output(501, 0, 5, OutputPurpose::New, false, 3), line_output(501, 1, 5, OutputPurpose::Converted, false, i64::from(ordinal) + 1)]
        };
        snapshot(s, TableId::ProductionLineOutput, &rows);
        let sources = if run == 0 { Vec::new() } else { vec![source(501, 1, Some(OLD), 5 + ordinal as i32)] };
        snapshot(s, TableId::ProductionLineConversions, &sources);
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, 5, 7)], span: Span::new(0, 7).unwrap(), witnessed: BTreeMap::new() };
    let by_hour = states(&campaign, Registration::Chain(&conversions::DATASET), &instance());
    let key = "KRR#0/t7/v1003/l501/v1001";
    let mut first_lost = dataset::uncounted::Uncounted::new();
    first_lost.joined(dataset::fold::Seam { last: 4, first: 5, handed: 4 });
    first_lost.missed(5);
    let why = first_lost.since(5).expect("the run's first hour");
    assert_eq!(cell(&by_hour[&7], key, "units"), &Cell::Value(Value::partial(Fixed::integer(3), dataset::rows::reason(&why), Bound::AtLeast)), "the line is counted from its creation, which is the run's first hour, the hour after its parent's last, so the bound names that hour alone");
    hands_over(&campaign, Registration::Chain(&conversions::DATASET), &instance()).unwrap();
}

fn load_at_the_parents_last_hour(handed: i32) -> State {
    resumed_after_the_parents_last_hour(4, handed)
}

fn resumed_after_the_parents_last_hour(first: i32, handed: i32) -> State {
    let recorded = dataset::testing::recording_runs(&[(0, 5), (first, (7 - first).unsigned_abs())], |s, run, ordinal| {
        base_tables(s);
        let row = if run == 0 { line_output(501, 0, 0, OutputPurpose::Converted, true, i64::from(ordinal) + 1) } else { line_output(501, 0, first, OutputPurpose::Converted, false, i64::from(ordinal)) };
        snapshot(s, TableId::ProductionLineOutput, &[row]);
        snapshot(s, TableId::ProductionLineConversions, &[source(501, 0, Some(OLD), 4)]);
    });
    let campaign = Campaign { facts: facts(), recording: recorded, stretches: vec![(0, 0, 4), (1, first, 6)], span: Span::new(0, 6).unwrap(), witnessed: BTreeMap::new() };
    let instance = instance();
    let reg = &conversions::DATASET;
    let mut fold = (reg.open)(&instance, &campaign.facts);
    let mut cursor = campaign.recording.cursor(0, reg.inputs);
    for hour in 0..=handed {
        fold.hour(&cursor.at(hour, hour == 0));
        fold.take(&mut Vec::new());
    }
    let mut records = Vec::new();
    assert!(fold.export(&mut |k, b| records.push((k, b.to_vec()))));
    let mut next = (reg.open)(&instance, &campaign.facts);
    next.import(&records).expect("the new run's fold takes the hand-over");
    next.joined(dataset::fold::Seam { last: 4, first, handed });
    let mut cursor = campaign.recording.cursor(1, reg.inputs);
    for hour in first..=6 {
        next.hour(&cursor.at(hour, hour == first));
        next.take(&mut Vec::new());
    }
    next.shown().clone()
}

#[test]
fn a_load_at_the_parents_last_hour_counts_that_hour_only_when_the_run_is_handed_the_parents_reading_of_it() {
    let key = "KRR#0/t7/v1003/l501/v1001";
    let taken_up = load_at_the_parents_last_hour(4);
    assert_eq!(cell(&taken_up, key, "units"), &Cell::Value(Value::known(Fixed::integer(7))), "handed the parent's reading of the hour of the load, the run counts it, and nothing is made while the game sits paused");
    let before = load_at_the_parents_last_hour(3);
    let mut lost = dataset::uncounted::Uncounted::new();
    lost.joined(dataset::fold::Seam { last: 4, first: 4, handed: 3 });
    lost.missed(4);
    let why = lost.since(0).expect("the hour of the load");
    assert_eq!(cell(&before, key, "units"), &Cell::Value(Value::partial(Fixed::integer(6), dataset::rows::reason(&why), Bound::AtLeast)), "handed the hour before, the run loses the hour of the load, and the bound names it");
    let late = resumed_after_the_parents_last_hour(5, 4);
    let mut first_lost = dataset::uncounted::Uncounted::new();
    first_lost.joined(dataset::fold::Seam { last: 4, first: 5, handed: 4 });
    first_lost.missed(5);
    let why = first_lost.since(0).expect("the run's first hour");
    assert_eq!(cell(&late, key, "units"), &Cell::Value(Value::partial(Fixed::integer(6), dataset::rows::reason(&why), Bound::AtLeast)), "a run that starts the hour after its parent's last loses its own first hour, and the bound names it");
}

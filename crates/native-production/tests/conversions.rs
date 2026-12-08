use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use dataset_fixtures::states;
use native_production::conversions;
use replay_data::rows::{
    ConversionSource, CountryAppearanceRow, CountryLinkRow, LexicalTokenRow, OutputPurpose, ProductionLineConversionRow, ProductionLineOutputRow, ProductionLineRow, Recorded, TableId, TagNameRow,
    VariantDefinitionRow,
};
use timeline::Span;
use widget_data::model::{Cell, Paint, RowKey};
use widget_data::{Fixed, Text, TextValue, Value};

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
    let recorded = recording(6, |s, h| {
        let h = h as i32;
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
        let mut outputs = vec![output(502, 0, 0, 0, h >= 4)];
        let mut converted = vec![source(502, 0, None, 0)];
        if h < 5 {
            outputs.push(output(501, 0, hour.min(2), 100_000 * (hour.min(2) + 1), h >= 4));
            converted.push(source(501, 0, Some(OLD), h.min(2)));
        }
        if (2..5).contains(&h) {
            outputs.push(output(501, 1, hour - 2, 50_000 * (hour - 1), h >= 4));
            converted.push(source(501, 1, Some(OLDER), h));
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
    assert!(why(cell(h3, unread, "from")).is_some_and(|why| why.starts_with("Production line conversions not")), "{:?}", cell(h3, unread, "from"));
    assert_eq!(cell(h3, unread, "ic"), &ic(400_000), "the line's whole Converted IC, not split by source");
    assert!(h3.table.position(&RowKey::from(FROM_OLD)).is_none());
}

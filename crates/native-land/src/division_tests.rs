use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Instance, Names, Registration, State};
use replay_data::rows::{
    DivisionEquipmentCountRow, DivisionEquipmentTemplateRow, DivisionTemplateIconRow, DivisionTemplateRow, LexicalTokenRow, Recorded, TableId, TemplateGrids, TemplateSettings, TemplateSubunit,
};
use timeline::Span;
use views::{OptionValue, Program, View};
use widget_core::model::{Cell, RowKey};
use widget_core::{Fixed, TextValue, Value};
use widget_table::TableModel;

pub(crate) const KRR: u32 = 100;
pub(crate) const MNN: u32 = 101;
pub(crate) const SECOND_LINK: u32 = 150;

pub(crate) fn instance(descriptor: &'static dataset::Descriptor) -> Instance {
    descriptor.instance(descriptor.defaults())
}

pub(crate) fn states(campaign: &Campaign, dataset: &'static dataset::Dataset) -> BTreeMap<i32, State> {
    bake::testing::states(campaign, Registration::Chain(dataset), &instance(dataset.descriptor))
}

pub(crate) fn row(state: &State, key: &str) -> Option<usize> {
    state.table.position(&RowKey::from(key))
}

pub(crate) fn cell<'a>(state: &'a State, key: &str, column: &str) -> &'a Cell {
    let at = state.table.column(column).unwrap_or_else(|| panic!("no column {column}"));
    state.table.cell(row(state, key).unwrap_or_else(|| panic!("no row {key}; have {:?}", state.table.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>())), at)
}

pub(crate) fn text(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Text(TextValue::Known(text)) => Some(text.as_str().to_owned()),
        _ => None,
    }
}

pub(crate) fn why(cell: &Cell) -> String {
    match cell {
        Cell::Text(TextValue::NotRecorded(why) | TextValue::Partial { reason: why, .. }) => why.as_str().to_owned(),
        Cell::Value(value) => value.reason().map(|r| r.as_str().to_owned()).unwrap_or_else(|| panic!("{value:?} gives no reason")),
        other => panic!("{other:?} gives no reason"),
    }
}

pub(crate) fn value(cell: &Cell) -> &Value {
    cell.value().unwrap_or_else(|| panic!("{cell:?} holds no value"))
}

pub(crate) fn whole(n: i128) -> Value {
    Value::known(Fixed::integer(n))
}

pub(crate) fn program(view: &View) -> views::PerHour<TableModel> {
    match view.program {
        Program::Table(program) => program,
        _ => panic!("{} is a table", view.kind),
    }
}

pub(crate) fn chosen(view: &'static View, tag: &str) -> views::Options {
    view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from(tag))))]).unwrap()
}

macro_rules! holders {
    ($s:expr) => {{
        dataset::testing::snapshot($s, replay_data::rows::TableId::TagHolders, &[dataset::testing::holder("KRR", 0, 0, $crate::division_tests::KRR), dataset::testing::holder("MNN", 1, 1, $crate::division_tests::MNN)]);
        dataset::testing::snapshot($s, replay_data::rows::TableId::TagNames, &[replay_data::rows::TagNameRow { number: 0, tag: b"KRR".to_vec() }, replay_data::rows::TagNameRow { number: 1, tag: b"MNN".to_vec() }]);
        dataset::testing::snapshot(
            $s,
            replay_data::rows::TableId::CountryLinks,
            &[
                replay_data::rows::CountryLinkRow { id: $crate::division_tests::KRR, canonical_slot: 0 },
                replay_data::rows::CountryLinkRow { id: $crate::division_tests::MNN, canonical_slot: 1 },
                replay_data::rows::CountryLinkRow { id: $crate::division_tests::SECOND_LINK, canonical_slot: 0 },
            ],
        );
    }};
}

pub(crate) fn literal(token: u32, text: &str) -> LexicalTokenRow {
    LexicalTokenRow { token, literal: text.as_bytes().to_vec() }
}

fn unit(token: u32, count: i32) -> TemplateSubunit {
    TemplateSubunit { token, local: 0, count }
}

fn icon(template: u64, grids: TemplateGrids, settings: Option<TemplateSettings>) -> DivisionTemplateIconRow {
    DivisionTemplateIconRow {
        template,
        priority_unit: 3,
        priority_unit_name: b"zinfantry".to_vec(),
        custom_icon: -1,
        base_width: Recorded::Value(Some(1_850_000)),
        grids: Recorded::Value(grids),
        settings: settings.map_or(Recorded::NotRecorded, |s| Recorded::Value(Some(Arc::new(s)))),
        ..Default::default()
    }
}

fn settings(roster_ordinal: u32, priority: i32, obsolete: u8) -> TemplateSettings {
    TemplateSettings { roster_ordinal, priority, obsolete, ..Default::default() }
}

pub(crate) fn names() -> Names {
    let mut names = Names::default();
    for (key, text) in [("ZZ_TPL_LINE", "Plain Line"), ("KRR_ZZ_TPL_LINE", "Korr Line"), ("zq_inf", "Zinf"), ("zq_eng", "Zeng"), ("zq_rec", "Zrec"), ("TEMPLATE_PRIO_1", "Zmedium")] {
        names.insert(key, text);
    }
    names
}

const REFUSED: u32 = 5;
const UNREAD: u32 = 10;

fn templates_campaign() -> Campaign {
    let recording = recording(1, |s, h| {
        holders!(s);
        snapshot(s, TableId::LexicalTokens, &[literal(7, "zq_inf"), literal(8, "zq_eng"), literal(9, "zq_rec"), literal(11, "zq_odd")]);
        if h != REFUSED {
            let named = |template: u64, owner: u32, name: &str, key: Option<&str>| DivisionTemplateRow { template, owner, name: name.as_bytes().to_vec(), name_key: key.map_or(Recorded::NotRecorded, |k| Recorded::Value(k.as_bytes().to_vec())), ..Default::default() };
            let roster = [
                named(500, KRR, "Zed Rifles", None),
                named(501, SECOND_LINK, "", Some("ZZ_TPL_LINE")),
                named(502, MNN, "", Some("ZZ_TPL_LINE")),
                named(503, 999, "Lost Line", None),
                named(504, 0, "Nobody", None),
                named(505, KRR, "Old Guard", None),
            ];
            snapshot(s, TableId::DivisionTemplates, &roster);
        }
        if h != UNREAD {
            let full = TemplateGrids { regiments: vec![unit(7, 9)], regimental_support: vec![], support: vec![unit(8, 1), unit(9, 2), unit(0, 1)] };
            let odd = TemplateGrids { regiments: vec![unit(11, 1), unit(7, 3)], ..Default::default() };
            let unreadable = DivisionTemplateIconRow { model_unreadable: 1, ..icon(502, TemplateGrids::default(), None) };
            snapshot(s, TableId::DivisionTemplateIcons, &[icon(500, full, Some(settings(1, 1, 0))), icon(501, odd, Some(settings(0, 5, 0))), unreadable, icon(505, TemplateGrids::default(), Some(settings(2, 0, 1)))]);
        }
        let count = |slot: u32, unresolved: i64| DivisionEquipmentCountRow { slot, side: DivisionEquipmentCountRow::OWNER, unresolved, ..Default::default() };
        snapshot(s, TableId::DivisionEquipmentCounts, &[count(0, 0), count(1, i64::from(h >= 3))]);
        let by = |side: u8, template: u64, divisions: i64| DivisionEquipmentTemplateRow { slot: 0, side, template, divisions: Recorded::Value(divisions), ..Default::default() };
        snapshot(s, TableId::DivisionEquipmentByTemplate, &[by(DivisionEquipmentCountRow::OWNER, 500, if h >= 2 { 6 } else { 4 }), by(DivisionEquipmentCountRow::HOST, 501, 9)]);
    });
    Campaign { facts: Facts { names: Arc::new(names()), ..Facts::default() }, recording, stretches: vec![(0, 0, 6), (0, 9, 12)], span: Span::new(0, 12).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn templates_list_each_countrys_templates_with_their_fielded_divisions_composition_and_settings() {
    let by_hour = states(&templates_campaign(), &crate::templates::DATASET);
    let h1 = &by_hour[&1];
    assert_eq!(text(cell(h1, "500", "name")).as_deref(), Some("Zed Rifles"));
    assert_eq!(text(cell(h1, "501", "name")).as_deref(), Some("Korr Line"), "a key is named by its owner's own localisation first");
    assert_eq!(text(cell(h1, "502", "name")).as_deref(), Some("Plain Line"), "and by the plain key when the owner has none");
    assert_eq!(text(cell(h1, "501", "country")).as_deref(), Some("KRR"), "a template's owner is found through its country link");
    assert!(matches!(cell(h1, "500", "counter"), Cell::Art(art) if &*art.handle == "unit/1/zinfantry"));
    assert_eq!(value(cell(h1, "500", "fielded")), &whole(4));
    assert_eq!(value(cell(&by_hour[&2], "500", "fielded")), &whole(6), "fielded divisions follow the recorded count");
    assert_eq!(value(cell(h1, "501", "fielded")), &Value::Zero, "divisions counted for a host are not the owner's");
    assert_eq!(value(cell(h1, "502", "fielded")), &Value::Zero);
    assert_eq!(why(cell(&by_hour[&3], "502", "fielded")), crate::templates::UNLINKED_DIVISION, "a division without a country link makes the count unknown, never a lower number");
    assert_eq!(text(cell(h1, "500", "battalions")).as_deref(), Some("Zinf \u{d7}9 \u{b7} Zeng, Zrec \u{d7}2"));
    assert!(matches!(cell(h1, "501", "battalions"), Cell::Text(TextValue::Partial { text, reason, .. }) if text.as_str() == "Zinf \u{d7}3" && reason.as_str().contains("zq_odd")), "an unnamed sub-unit makes the composition partial: {:?}", cell(h1, "501", "battalions"));
    assert_eq!(why(cell(h1, "502", "battalions")), crate::templates::MODEL_UNREADABLE);
    assert_eq!(value(cell(h1, "500", "width")), &Value::known(Fixed::from_i64(1_850_000, 5).unwrap()));
    assert_eq!(text(cell(h1, "500", "priority")).as_deref(), Some("Zmedium"));
    assert!(why(cell(h1, "501", "priority")).contains("priority 5 has no proved name"));
    assert!(why(cell(h1, "502", "priority")).contains("settings were not recorded"));
    assert!(why(cell(h1, "502", "ordinal")).contains("settings were not recorded"), "an unrecorded roster place is missing, never zero");
    assert_eq!(value(cell(h1, "505", "obsolete")), &whole(1));
    assert_eq!(value(cell(h1, "500", "obsolete")), &Value::Zero);
    for absent in ["503", "504"] {
        assert!(row(h1, absent).is_none(), "template {absent} is not listed");
    }
    assert_eq!(h1.population.unplaced, 1, "a template whose owner has no country link is counted as not placed");
    assert!(by_hour[&(REFUSED as i32)].missing.as_deref().is_some_and(|why| why.contains("Division templates")), "an hour without the roster is refused, naming it");
    assert!(by_hour[&7].missing.is_some(), "an hour without a session is refused");
    assert_eq!(text(cell(&by_hour[&9], "500", "name")).as_deref(), Some("Zed Rifles"), "a new stretch lists the templates again");
    assert!(why(cell(&by_hour[&(UNREAD as i32)], "500", "battalions")).contains("not read"), "composition not read is missing, with the reason");
}

#[test]
fn the_template_table_lists_the_chosen_countrys_templates_in_roster_order_with_obsolete_ones_apart() {
    let by_hour = states(&templates_campaign(), &crate::templates::DATASET);
    let h1 = &by_hour[&1];
    let view = &crate::template_view::TABLE;
    assert!(program(view)(&view.options(Vec::new()).unwrap(), h1, &h1.population, &views::Beside::NONE, 1).is_err(), "the table asks for a country");
    let model = program(view)(&chosen(view, "KRR"), h1, &h1.population, &views::Beside::NONE, 1).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["template", "fielded", "battalions", "width", "priority"]);
    let rows: Vec<&str> = (0..model.len()).map(|row| model.rows().key(row).as_str()).collect();
    assert_eq!(rows, ["501", "500", "obsolete", "505"], "current templates in roster order, then the obsolete ones under their own row");
    assert_eq!(model.rows().info(3).parent.as_ref().map(RowKey::as_str), Some("obsolete"));
    assert!(model.spec().warnings.iter().any(|w| w.contains("1 template")), "{:?}", model.spec().warnings);
    let other = program(view)(&chosen(view, "MNN"), h1, &h1.population, &views::Beside::NONE, 1).unwrap();
    let rows: Vec<&str> = (0..other.len()).map(|row| other.rows().key(row).as_str()).collect();
    assert_eq!(rows, ["status-unknown", "502"], "a template whose settings were not read sits under a row that says so");
}

#[test]
fn templates_are_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::templates::DATASET);
    let instance = instance(&crate::templates::TEMPLATES);
    let campaign = templates_campaign();
    bake::testing::check_dataset(&campaign, registration, &instance, &[3, 10]).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[3, 10], 1, "8556 bytes 686cb7dfe241bfe0ec6a04668f047160ead7b5b38df38920d194de615df79ed6");
}

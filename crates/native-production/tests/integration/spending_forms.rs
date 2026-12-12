use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_production::{repairs, spending};
use replay_data::rows::{
    CountryAppearanceRow, CountryLinkRow, DockyardRepairRateRow, EquipmentDomain, LexicalTokenRow, OutputPurpose, ProductionCountryTotalRow, ProductionCoverageRow, ProductionTotalRow, Recorded,
    RocketProductionOutputRow, TableId, TagNameRow, VariantDefinitionRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, Read, Side, View};
use widget_models::breakdown::{BreakdownModel, Form, child_key};
use widget_data::model::{Paint, RowKey, Valid};
use widget_data::{Bound, Fixed, Text, TextValue, Value};

const KRR: u32 = 100;
const FIGHTER: u64 = 1002;
const SKIFF: u64 = 1003;

fn campaign() -> Campaign {
    let mut ids = Identities::default();
    ids.known(0, 100);
    ids.push("KRR", 0, Identity { name: TextValue::Known(Text::new("Korr Republic").unwrap()), paint: Paint::Series(0), art: Some(dataset::art::flag(["KRR"], "KRR")) });
    let mut names = Names::default();
    names.insert("zq_fighter_frame", "Zeqq fighter frame");
    names.insert("zq_hull_light", "Zeqq light hull");

    let variant = |id: u64, domain: EquipmentDomain, token: u32, name: &str| VariantDefinitionRow {
        id,
        equipment_token: token,
        archetype_token: token,
        creator_link: KRR,
        classifier_flags: domain.flags(),
        display_name: name.as_bytes().to_vec(),
        ..Default::default()
    };
    let line = |variant: u64, purpose: OutputPurpose, spent: i64| ProductionTotalRow { country: KRR, variant, purpose: purpose.raw(), spent: Recorded::Value(spent), ..Default::default() };
    let rate = |part: u8, design: u64, value: i64| DockyardRepairRateRow { country: KRR, part, design, rate: Recorded::Value(value), split_known: Recorded::Value(true), ..Default::default() };

    let recording = recording(1, |s, _| {
        snapshot(s, TableId::TagHolders, &[holder("KRR", 0, 0, KRR)]);
        snapshot(s, TableId::TagNames, &[TagNameRow { number: 0, tag: b"KRR".to_vec() }]);
        snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: KRR, canonical_slot: 0 }]);
        snapshot(s, TableId::CountryAppearance, &[CountryAppearanceRow { country: KRR, ..Default::default() }]);
        snapshot(s, TableId::LexicalTokens, &[LexicalTokenRow { token: 8, literal: b"zq_fighter_frame".to_vec() }, LexicalTokenRow { token: 9, literal: b"zq_hull_light".to_vec() }]);
        snapshot(s, TableId::VariantDefinitions, &[variant(FIGHTER, EquipmentDomain::Air, 8, "Quillet"), variant(SKIFF, EquipmentDomain::Naval, 9, "Brannok")]);
        snapshot(
            s,
            TableId::ProductionTotals,
            &[
                line(FIGHTER, OutputPurpose::New, 300_000),
                line(FIGHTER, OutputPurpose::Converted, 100_000),
                line(SKIFF, OutputPurpose::New, 700_000),
                line(SKIFF, OutputPurpose::Refit, 200_000),
            ],
        );
        snapshot(s, TableId::ProductionCountryTotals, &[ProductionCountryTotalRow { country: KRR, spent: Recorded::Value(1), spent_without_refits: Recorded::Value(1), ..Default::default() }]);
        snapshot(
            s,
            TableId::ProductionCoverage,
            &[
                ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::LINES, observation_since: Some(0), ..Default::default() },
                ProductionCoverageRow { country: ProductionCoverageRow::RUN, source: ProductionCoverageRow::ROCKET, observation_since: Some(0), ..Default::default() },
            ],
        );
        snapshot(s, TableId::RocketProductionOutput, &[RocketProductionOutputRow::default()]);
        snapshot(
            s,
            TableId::DockyardRepairRates,
            &[
                rate(DockyardRepairRateRow::TOTAL, 0, 240_000),
                rate(DockyardRepairRateRow::DESIGN, SKIFF, 180_000),
                rate(DockyardRepairRateRow::UNATTRIBUTED, 0, 60_000),
            ],
        );
    });
    Campaign {
        recording,
        stretches: vec![(0, 0, 3)],
        span: Span::new(0, 3).unwrap(),
        facts: Facts { identities: Arc::new(ids), names: Arc::new(names), ..Facts::default() },
        witnessed: BTreeMap::new(),
    }
}

fn states(campaign: &Campaign, dataset: &'static dataset::Dataset, params: &[(&str, &str)]) -> BTreeMap<i32, State> {
    let descriptor = dataset.descriptor;
    let instance = descriptor.instance(descriptor.params(params.iter().copied()).unwrap());
    dataset_fixtures::states(campaign, Registration::Chain(dataset), &instance)
}

fn project(view: &'static View, pairs: &[(&str, OptionValue)], state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, views::Blocked> {
    let options = view.options(pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone()))).unwrap();
    let (Program::Breakdown(program) | Program::Stamped(views::Stamped::Breakdown(program))) = view.program else { panic!("{} is a breakdown", view.id()) };
    program(&options, state, &Population::default(), beside, hour)
}

fn row_value<'m>(model: &'m BreakdownModel, key: &str) -> &'m Value {
    let rows = &model.rows;
    let at = rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key:?} missing"));
    rows.cell(at, rows.column(widget_models::breakdown::col::VALUE).unwrap()).value().unwrap()
}

fn ic(units: i64) -> Value {
    Value::known(Fixed::from_i64(units, 5).unwrap())
}

#[test]
fn military_factory_spending_puts_conversions_inside_each_equipment_type_and_counts_them_by_choice() {
    use native_production::spending_views::{CONVERSIONS, CONVERTED_FROM, FACTORY_MOSAIC, FACTORY_PARTS, FACTORY_RING};
    for view in [&FACTORY_PARTS, &FACTORY_RING, &FACTORY_MOSAIC] {
        assert_eq!((view.kind, view.group), ("military-factory-spending", "Economy"));
        assert_eq!(view.hosted(), Ok(()));
    }
    let campaign = campaign();
    let air = states(&campaign, &spending::DATASET, &[("scope", "air")]);
    let krr = [("country", OptionValue::Country(Some(Arc::from("KRR")))), ("scope", OptionValue::Choice(Arc::from("air")))];
    let model = project(&FACTORY_PARTS, &krr, &air[&2], &Beside::NONE, 2).unwrap();
    assert!(project(&FACTORY_PARTS, &[("country", OptionValue::Country(Some(Arc::from("ZZZ"))))], &air[&2], &Beside::NONE, 2).unwrap_err().to_string().contains("ZZZ"));
    let category = model.rows.rows()[0].key.as_str().to_owned();
    let ty = child_key(&category, "t8");
    assert_eq!(row_value(&model, &child_key(&child_key(&ty, "new"), "v1002")), &ic(300_000));
    assert_eq!(row_value(&model, &child_key(&child_key(&ty, "conversions"), "v1002")), &ic(100_000), "the recording's Converted purpose is a Conversion inside its type");
    let named = |key: &str| model.rows.position(&RowKey::from(key)).and_then(|i| model.rows.cell(i, model.rows.column(widget_models::breakdown::col::NAME).unwrap()).text()).and_then(|t| t.text()).map(|t| t.as_str().to_owned());
    assert_eq!(named(&child_key(&ty, "conversions")).as_deref(), Some(CONVERSIONS));
    assert!(model.spec.0.details.iter().any(|(k, d)| k.as_str() == child_key(&ty, "conversions") && matches!(d, widget_models::breakdown::Detail::Table(t) if &*t.title == CONVERTED_FROM)), "without the conversion lines read, Conversions say Converted From is not recorded");
    assert_eq!(model.spec.0.whole, ic(400_000));
    let without = [krr[0].clone(), krr[1].clone(), ("refits", OptionValue::Toggle(false))];
    let counted = project(&FACTORY_PARTS, &without, &air[&2], &Beside::NONE, 2).unwrap();
    assert_eq!(counted.spec.0.whole, ic(300_000), "Count Conversions off leaves the converted IC out of the whole");
    assert!(counted.rows.position(&RowKey::from(child_key(&ty, "conversions").as_str())).is_none());
    let _ = (Form::Parts, Read { dataset: &spending::SPENDING, params: &[] }, Bound::Partial, repairs::REPAIRS.name);

    use native_production::conversions::{COLUMNS, CONVERSIONS as LINES};
    let mut table = widget_data::model::Table::new(COLUMNS.iter().map(|c| widget_data::model::Column::new(c.key, c.label)).collect());
    let text = |t: &str| widget_data::model::Cell::Text(TextValue::Known(Text::new(t).unwrap()));
    let mut cells = vec![widget_data::model::Cell::Empty; COLUMNS.len()];
    let at = |key: &str| COLUMNS.iter().position(|c| c.key == key).unwrap();
    cells[at("from")] = text("Old Fighter");
    cells[at("to")] = text("New Fighter");
    cells[at("ic")] = widget_data::model::Cell::Value(ic(60_000));
    table.push(RowKey::from("KRR#0/t8/v1002/l5/v900"), cells).unwrap();
    let conversions = State { table, missing: None, population: dataset::rows::Population::default() };
    let sides = [Side::Without(Arc::from("not read")), Side::Without(Arc::from("not read")), Side::Read(Arc::new(conversions))];
    assert_eq!(FACTORY_PARTS.beside()[2].dataset.name, LINES.name);
    let options = FACTORY_PARTS.options(krr.iter().map(|(k, v)| ((*k).to_owned(), v.clone()))).unwrap();
    let Program::Stamped(views::Stamped::Breakdown(program)) = FACTORY_PARTS.program else { panic!("a breakdown") };
    let lined = program(&options, &air[&2], &Population::default(), &Beside::new(FACTORY_PARTS.beside(), &sides), 2).unwrap();
    let line = child_key(&child_key(&ty, "conversions"), "v1002/l5/v900");
    assert_eq!(row_value(&lined, &line), &ic(60_000), "with the conversion lines read, Conversions drill into each line from and to");
    let name = lined.rows.cell(lined.rows.position(&RowKey::from(line.as_str())).unwrap(), lined.rows.column(widget_models::breakdown::col::NAME).unwrap()).text().and_then(|t| t.text()).map(|t| t.as_str().to_owned());
    assert_eq!(name.as_deref(), Some("Old Fighter \u{2192} New Fighter"));
}

use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Facts, Identities, Identity, Names, Registration, State};
use native_production::{repairs, rings, spending, spending_forms};
use replay_data::rows::{
    CountryAppearanceRow, CountryLinkRow, DockyardRepairRateRow, EquipmentDomain, LexicalTokenRow, OutputPurpose, ProductionCountryTotalRow, ProductionCoverageRow, ProductionTotalRow, Recorded,
    RocketProductionOutputRow, TableId, TagNameRow, VariantDefinitionRow,
};
use timeline::Span;
use views::{Beside, OptionValue, Population, Program, Read, Side, View};
use widget_breakdown::{BreakdownModel, Form, child_key};
use widget_core::model::{Paint, RowKey, Valid};
use widget_core::{Bound, Fixed, Text, TextValue, Value};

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

fn project(view: &'static View, pairs: &[(&str, OptionValue)], state: &State, beside: &Beside<'_>, hour: i32) -> Result<Valid<BreakdownModel>, String> {
    let options = view.options(pairs.iter().map(|(k, v)| ((*k).to_owned(), v.clone()))).unwrap();
    let (Program::Breakdown(program) | Program::Stamped(views::Stamped::Breakdown(program))) = view.program else { panic!("{} is a breakdown", view.id()) };
    program(&options, state, &Population::default(), beside, hour)
}

fn row_value<'m>(model: &'m BreakdownModel, key: &str) -> &'m Value {
    let rows = &model.rows;
    let at = rows.position(&RowKey::from(key)).unwrap_or_else(|| panic!("row {key:?} missing"));
    rows.cell(at, rows.column(widget_breakdown::col::VALUE).unwrap()).value().unwrap()
}

fn ic(units: i64) -> Value {
    Value::known(Fixed::from_i64(units, 5).unwrap())
}

#[test]
fn spending_mosaic_and_parts_views_match_their_rings_in_id_shape_and_values() {
    let cases: &[(&'static View, &str, &str, &str, &str, Form)] = &[
        (&spending_forms::DOCKYARDS_MOSAIC, "dockyard-spending", "mosaic", "Dockyard Spending", "Mosaic", Form::Mosaic),
        (&spending_forms::DOCKYARDS_PARTS, "dockyard-spending", "parts", "Dockyard Spending", "Parts", Form::Parts),
        (&spending_forms::MILITARY_FACTORY_MOSAIC, "military-factory-spending", "mosaic", "Military Factory Spending", "Mosaic", Form::Mosaic),
        (&spending_forms::MILITARY_FACTORY_PARTS, "military-factory-spending", "parts", "Military Factory Spending", "Parts", Form::Parts),
    ];
    for &(view, kind, view_id, title, label, _) in cases {
        assert_eq!((view.kind, view.view, view.title, view.group, view.label), (kind, view_id, title, "Economy", label));
        assert!(native_production::VIEWS.iter().any(|registered| registered.id() == view.id()), "{} is registered", view.id());
        assert_eq!(view.hosted(), Ok(()));
    }

    let campaign = campaign();
    let air = states(&campaign, &spending::DATASET, &[("scope", "air")]);
    let dock = states(&campaign, &spending::DATASET, &[("scope", "dockyard-purposes")]);
    let repaired = states(&campaign, &repairs::DATASET, &[]);
    let krr = [("country", OptionValue::Country(Some(Arc::from("KRR"))))];

    let factory_ring = project(&rings::MILITARY_FACTORY, &krr, &air[&2], &Beside::NONE, 2).unwrap();
    for (view, form) in [(&spending_forms::MILITARY_FACTORY_MOSAIC, Form::Mosaic), (&spending_forms::MILITARY_FACTORY_PARTS, Form::Parts)] {
        assert_eq!(view.sources(&view.options([("equipment".to_owned(), OptionValue::Choice(Arc::from("land")))]).unwrap()).unwrap()[0].to_string(), "production.spending?refits=without&scope=land");
        assert!(project(view, &[], &air[&2], &Beside::NONE, 2).unwrap_err().contains("Choose a country"));
        assert!(project(view, &[("country", OptionValue::Country(Some(Arc::from("ZZZ"))))], &air[&2], &Beside::NONE, 2).unwrap_err().contains("ZZZ"));
        let model = project(view, &krr, &air[&2], &Beside::NONE, 2).unwrap();
        assert_eq!(model.spec.0.form, form);
        assert_eq!(model.spec.0.unit.as_deref(), Some("IC"));
        assert_eq!((&model.spec.0.whole, &model.rows), (&factory_ring.spec.0.whole, &factory_ring.rows));
        assert_eq!(row_value(&model, &child_key(&child_key("new", "t8"), "v1002")), &ic(300_000));
        assert_eq!(row_value(&model, &child_key(&child_key("converted", "t8"), "v1002")), &ic(100_000));
    }

    let reads: &[Read] = rings::DOCKYARDS.reads;
    let sides = [Side::Read(Arc::new(dock[&2].clone())), Side::Read(Arc::new(repaired[&2].clone()))];
    let dock_ring = project(&rings::DOCKYARDS, &krr, &dock[&2], &Beside::new(reads, &sides), 2).unwrap();
    let without = [Side::Read(Arc::new(dock[&2].clone())), Side::Without(Arc::from("The recording has no repairs form"))];
    for (view, form) in [(&spending_forms::DOCKYARDS_MOSAIC, Form::Mosaic), (&spending_forms::DOCKYARDS_PARTS, Form::Parts)] {
        let model = project(view, &krr, &dock[&2], &Beside::new(view.reads, &sides), 2).unwrap();
        assert_eq!(model.spec.0.form, form);
        assert_eq!(model.spec.0.unit.as_deref(), Some("IC"));
        assert_eq!((&model.spec.0.whole, &model.rows), (&dock_ring.spec.0.whole, &dock_ring.rows));
        assert_eq!(model.spec.0.whole, ic(930_000));
        assert_eq!(row_value(&model, &child_key(&child_key("repair", "t9"), "v1003")), &ic(22_500));

        let unbaked = project(view, &krr, &dock[&2], &Beside::new(view.reads, &without), 2).unwrap();
        assert!(row_value(&unbaked, "repair").reason().is_some_and(|why| why.as_str().contains("The recording has no repairs form")));
        assert!(matches!(unbaked.spec.0.whole, Value::Partial { bound: Bound::AtLeast, .. }));
    }
}

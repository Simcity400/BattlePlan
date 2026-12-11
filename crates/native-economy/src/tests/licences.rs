use std::sync::Arc;

use dataset::definitions::Definitions;
use dataset::testing::{Campaign, recording, snapshot};
use replay_data::rows::{ProductionLicenseRecordRow, ProductionLineModifiersRow, ProductionLineRow, TableId};
use timeline::Span;
use widget_data::model::Cell;
use widget_data::{Bound, Fixed, Value};

use super::trade::{FactoryDefines, production_modifiers};
use super::*;
use crate::licences::{COL_ART, COL_DESIGN, COL_LICENCES, COL_PAID, COL_PAID_IC, COL_PRODUCTION, COL_REQUIRED, COL_UNLINKED, DATASET, NO_LICENCE, SEVERAL_LICENCES};

const LINES_GONE: u32 = 8;
const LICENCES_GONE: u32 = 9;
const EQUIPPED: u64 = 2001;

fn licence(owner: u32, ordinal: u32, giver: u32, parent: u64, equipment: &[u64], (required_cic, lended_cic): (i32, i32)) -> ProductionLicenseRecordRow {
    ProductionLicenseRecordRow { owner, ordinal, giver, parent, equipment: equipment.to_vec(), required_cic, lended_cic, ..Default::default() }
}

fn line(handle: u64, country: u32, variant: u64, speed_raw: i64) -> ProductionLineRow {
    ProductionLineRow { handle, country, variant, speed_raw, ..Default::default() }
}

fn licensed(line: u64, country: u32, variant: u64, licensed: bool) -> ProductionLineModifiersRow {
    ProductionLineModifiersRow { line, country, variant, licensed, ..Default::default() }
}

fn campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(0));
        snapshot(synthetic, TableId::CountryProductionModifiers, &[production_modifiers(KRR, 100_000, -20_000), production_modifiers(MNN, 50_000, 0)]);
        if hour != LICENCES_GONE {
            snapshot(synthetic, TableId::ProductionLicenseRecords, &[
                licence(MNN, 0, KRR, SUFFIXED, &[SUFFIXED, EQUIPPED], (3, 2)),
                licence(MNN, 1, KRR, OWN_NAME, &[], (2, 0)),
                licence(PQQ, 0, KRR, SUFFIXED, &[], (1, 1)),
                licence(PQQ, 1, MNN, SUFFIXED, &[], (1, 0)),
                licence(KRR, 0, KRR, ORIGIN, &[], (1, 1)),
                licence(PQQ, 2, UNLINKED, ORIGIN, &[], (1, 1)),
            ]);
        }
        if hour != LINES_GONE {
            snapshot(synthetic, TableId::ProductionLines, &[
                line(1, MNN, SUFFIXED, 1_500_000),
                line(2, MNN, EQUIPPED, 500_000),
                line(3, MNN, OWN_NAME, 700_000),
                line(4, PQQ, SUFFIXED, 300_000),
                line(5, MNN, NO_TOKEN, 200_000),
                line(6, PQQ, ORIGIN, 900_000),
            ]);
        }
        snapshot(synthetic, TableId::ProductionLineModifiers, &[
            licensed(1, MNN, SUFFIXED, true),
            licensed(2, MNN, EQUIPPED, true),
            licensed(3, MNN, OWN_NAME, false),
            licensed(4, PQQ, SUFFIXED, true),
            licensed(5, MNN, NO_TOKEN, true),
        ]);
    });
    let mut facts = facts();
    facts.definitions = Arc::new(Definitions::with_source(Arc::new(FactoryDefines)));
    Campaign { facts, recording, stretches: vec![(0, 0, 12)], span: Span::new(0, 12).unwrap(), witnessed: Default::default() }
}

fn ic(raw: i64) -> Cell {
    value(raw, 5)
}

fn whole(n: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(n)))
}

#[test]
fn licences_name_each_licensed_design_with_its_payments_and_the_production_its_lines_run_on_it() {
    let states = states(&campaign(), &DATASET);
    let totals = Registration::Chain(&crate::licences::TOTALS_DATASET);
    dataset_fixtures::read_again_at_a_load(&campaign(), totals, &totals.descriptor().instance(totals.descriptor().defaults()), (0, 0), 10, 12);
    let h0 = at(&states, 0);
    let keys: Vec<&str> = h0.table.rows().iter().map(|r| r.key.as_str()).collect();
    for key in ["0>1>1001", "0>1>1002", "0>2>1001", "1>2>1001", "?>2>1001", "?>1>1004"] {
        assert!(keys.contains(&key), "{key} in {keys:?}");
    }
    assert_eq!(keys.len(), 6, "a country licensing itself is left out: {keys:?}");
    assert_eq!(h0.population.unplaced, 1, "the licence from an unlinked country");

    assert_eq!(cell(h0, "0>1>1001", COL_DESIGN), &known("Korr pattern rifle Mk 2"), "the design is named as the catalogue names it");
    assert!(matches!(cell(h0, "0>1>1001", COL_ART), Cell::Art(_)));
    assert_eq!(cell(h0, "0>1>1001", COL_LICENCES), &whole(1));
    assert_eq!(cell(h0, "0>1>1001", COL_REQUIRED), &whole(3));
    assert_eq!(cell(h0, "0>1>1001", COL_PAID), &whole(2), "the factories paid are LENDED_CIC");
    assert_eq!(cell(h0, "0>1>1001", COL_PAID_IC), &ic(1_000_000), "two factories at the licensee's civilian output of 5 IC per day");
    assert_eq!(cell(h0, "0>1>1001", COL_PRODUCTION), &ic(2_000_000), "the line on the licensed design and the line on a variant in its EQUIPMENT both run on the licence");
    assert_eq!(cell(h0, "0>1>1002", COL_PRODUCTION), &Cell::Value(Value::Zero), "an unlicensed line on a licensed design is not licensed production");
    assert_eq!(cell(h0, "0>1>1002", COL_PAID_IC), &Cell::Value(Value::Zero));
    assert!(says(cell(h0, "0>2>1001", COL_PAID_IC), "licensee's civilian factory output was not recorded"), "a licensee without a factory output names why its payments in IC are unknown");

    let several = cell(h0, "0>2>1001", COL_PRODUCTION);
    assert!(matches!(several, Cell::Value(Value::Partial { bound: Bound::AtLeast, .. })), "a line whose licensing was not recorded leaves the licensee's production at least what was read: {several:?}");
    assert_eq!(cell(h0, "?>2>1001", COL_UNLINKED), &known(SEVERAL_LICENCES), "two licences name the line's design, so it is tied to neither");
    assert!(matches!(cell(h0, "?>2>1001", COL_PRODUCTION), Cell::Value(Value::Partial { value, .. }) if *value == Fixed::from_i64(300_000, 5).unwrap()));
    assert_eq!(cell(h0, "?>1>1004", COL_UNLINKED), &known(NO_LICENCE), "no licence the licensee holds names the design");
    assert_eq!(cell(h0, "?>1>1004", COL_PRODUCTION), &ic(200_000));
    assert_eq!(cell(h0, "?>1>1004", "from"), &Cell::Empty);

    let lines_gone = at(&states, LINES_GONE);
    assert_eq!(lines_gone.missing, None, "licences still read without the lines");
    assert!(says(cell(lines_gone, "0>1>1001", COL_PRODUCTION), "at this hour"), "production names the table it could not read");
    assert_eq!(cell(lines_gone, "0>1>1001", COL_PAID), &whole(2));
    assert!(at(&states, LICENCES_GONE).missing.as_ref().is_some_and(|why| why.contains("Licences are")));
}

#[test]
fn licensed_production_flows_from_licensor_to_licensee_striped_by_design_with_untied_lines_named_on_the_licensee() {
    use crate::licences_view::LICENCES_VIEW;
    use views::{Beside, OptionValue, Program, Side};
    use widget_models::flow::col as flow_col;
    let campaign = campaign();
    let states = states(&campaign, &DATASET);
    let countries = crate::trade_aid_tests::baked_countries(&campaign);
    let Program::Stamped(views::Stamped::Flow(program)) = LICENCES_VIEW.program else { panic!("production-licences is a flow view") };
    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(LICENCES_VIEW.beside(), &sides);
    let project = |measure: &str| program(&LICENCES_VIEW.options([("measure".to_owned(), OptionValue::Choice(Arc::from(measure)))]).unwrap(), h0, &h0.population, &beside, 0).unwrap();
    let edge = |model: &widget_models::flow::FlowModel, from: &str, to: &str, col: &str| {
        let r = model.edges.position(&widget_models::flow::edge_key(from, to)).unwrap_or_else(|| panic!("no edge {from}->{to}"));
        model.edges.cell(r, model.edges.column(col).unwrap()).value().cloned().unwrap()
    };
    let production = project("production");
    assert_eq!(production.spec.0.unit.as_deref(), Some("IC Per Day"), "Licensed Production is the default measure, a rate");
    assert_eq!(production.spec.0.tint, widget_models::flow::Tint::Sender, "a band takes its licensor's colour");
    assert_eq!(edge(&production, "l:0", "r:1", flow_col::AMOUNT), Value::known(Fixed::from(20_i64)));
    assert_eq!(edge(&production, "l:0", "r:1", &flow_col::part("1001")), Value::known(Fixed::from(20_i64)), "each design is a stripe of its band");
    let design = production.parts.position(&widget_data::model::RowKey::from("1001")).unwrap();
    assert!(production.parts.cell(design, production.parts.column(flow_col::PART_ART).unwrap()).art().is_some(), "each design carries its art");
    let licensee = production.nodes.position(&widget_data::model::RowKey::from("r:1")).unwrap();
    assert_eq!(production.nodes.cell(licensee, production.nodes.column(flow_col::WHY).unwrap()), &known(NO_LICENCE), "production tied to no licence is named on its licensee, never given a licensor");
    assert_eq!(production.nodes.cell(licensee, production.nodes.column(flow_col::TOTAL).unwrap()), &ic(2_200_000), "the licensee's total holds it beside what flows to it");

    let payments = project("payments");
    assert_eq!(payments.spec.0.unit.as_deref(), Some("Civilian Factories"));
    assert_eq!(edge(&payments, "l:0", "r:1", flow_col::AMOUNT), Value::known(Fixed::from(2_i64)));
    let counted = project("licences");
    assert_eq!(edge(&counted, "l:0", "r:1", flow_col::AMOUNT), Value::known(Fixed::from(2_i64)), "two licences, one per design");
    assert_eq!(counted.spec.0.unit.as_deref(), Some("Licences"));
}

#[test]
fn licence_totals_updates_design_name_key_when_only_lexical_tokens_recover() {
    use crate::licences::TOTALS_DATASET;
    let rec = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(0));
        snapshot(synthetic, TableId::CountryLinks, &links());
        if hour > 0 {
            snapshot(synthetic, TableId::LexicalTokens, &lexical());
        }
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &[replay_data::rows::VariantDefinitionRow { id: OWN_NAME, equipment_token: 7, creator_link: KRR, display_name: b"Lancer".to_vec(), icon_active: 1, icon_kind: 0, icon: b"GFX_zq_rifle".to_vec(), ..Default::default() }]);
        snapshot(synthetic, TableId::CountryProductionModifiers, &[production_modifiers(MNN, 50_000, 0)]);
        snapshot(synthetic, TableId::ProductionLicenseRecords, &[licence(MNN, 0, KRR, OWN_NAME, &[], (2, 1))]);
        snapshot(synthetic, TableId::ProductionLines, &[line(1, MNN, OWN_NAME, 700_000)]);
        snapshot(synthetic, TableId::ProductionLineModifiers, &[licensed(1, MNN, OWN_NAME, true)]);
    });
    let facts = dataset::Facts::default();
    let instance = TOTALS_DATASET.descriptor.instance(TOTALS_DATASET.descriptor.defaults());
    let mut fold = (TOTALS_DATASET.open)(&instance, &facts);
    let mut cursor = rec.cursor(0, TOTALS_DATASET.inputs);
    let row = widget_data::model::RowKey::from("0>1>1002");
    fold.hour(&cursor.at(0, true));
    let _ = fold.settle();
    let key_h0 = fold.keys().and_then(|k| k.get(&row)).cloned().expect("key at hour 0");
    fold.hour(&cursor.at(1, false));
    let _ = fold.settle();
    let key_h1 = fold.keys().and_then(|k| k.get(&row)).cloned().expect("key at hour 1");
    assert_ne!(key_h0, key_h1, "licence totals refreshes its design NameKey when lexical tokens become available even when displayed cells stay unchanged");
}

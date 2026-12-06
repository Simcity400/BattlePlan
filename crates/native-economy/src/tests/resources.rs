use std::sync::Arc;

use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Names, Registration, art};
use replay_data::rows::{CountryResourceRow, LexicalTokenRow, ResourceDefinitionRow, TableId};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side};
use widget_bars::{Form, col as bars_col};
use widget_core::model::Cell;
use widget_core::{Fixed, Value};

use super::*;
use crate::resources::{COL_DEMAND, COL_NET, COL_SUPPLY, DATASET, RESOURCES};
use crate::resources_view::{BARS_VIEW, NO_COUNTRY, NO_ROW};

const RES_GONE: u32 = 10;
const DEFS_GONE: u32 = 12;
const TOKENS_GONE: u32 = 13;
const OUTPUT_MOVED: u32 = 4;

fn resource_facts() -> Facts {
    let mut base = facts();
    let mut names = Names::default();
    names.insert("PRODUCTION_MATERIALS_ZQ_AMBER", "Zeqq Amber");
    names.insert("PRODUCTION_MATERIALS_ZQ_COBALT", "Zeqq Cobalt");
    base.names = Arc::new(names);
    base
}

fn resource_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        if hour != DEFS_GONE {
            snapshot(synthetic, TableId::ResourceDefinitions, &[
                ResourceDefinitionRow { id: 1, token: 10, active: 1, factory_cost: 0 },
                ResourceDefinitionRow { id: 2, token: 11, active: 1, factory_cost: 0 },
                ResourceDefinitionRow { id: 3, token: 12, active: 1, factory_cost: 0 },
                ResourceDefinitionRow { id: 4, token: 13, active: 1, factory_cost: 0 },
                ResourceDefinitionRow { id: 5, token: 14, active: 1, factory_cost: 0 },
            ]);
        }
        if hour != TOKENS_GONE {
            snapshot(synthetic, TableId::LexicalTokens, &[
                LexicalTokenRow { token: 10, literal: b"zq_amber".to_vec() },
                LexicalTokenRow { token: 11, literal: b"zq_cobalt".to_vec() },
                LexicalTokenRow { token: 12, literal: b"zq_amber".to_vec() },
                LexicalTokenRow { token: 14, literal: b"zq_quartz".to_vec() },
            ]);
        }
        if hour != RES_GONE {
            let (amber_produced, amber_special) = if hour >= OUTPUT_MOVED { (1_200_000, 1_000_000) } else { (1_000_000, 800_000) };
            snapshot(synthetic, TableId::CountryResources, &[
                CountryResourceRow {
                    country: KRR,
                    resource: 1,
                    produced: amber_produced,
                    adjustment: 200_000,
                    imported: 300_000,
                    used: 900_000,
                    special_total: amber_special,
                    production_demand: -500_000,
                    to_export: 600_000,
                    ..Default::default()
                },
                CountryResourceRow {
                    country: KRR,
                    resource: 2,
                    produced: 400_000,
                    adjustment: -100_000,
                    imported: 0,
                    used: 300_000,
                    special_total: 200_000,
                    production_demand: -600_000,
                    to_export: 0,
                    ..Default::default()
                },
                CountryResourceRow { country: KRR, resource: 3, ..Default::default() },
                CountryResourceRow {
                    country: KRR,
                    resource: 4,
                    produced: 100_000,
                    used: 100_000,
                    special_total: 100_000,
                    production_demand: -700_000,
                    ..Default::default()
                },
                CountryResourceRow {
                    country: MNN,
                    resource: 1,
                    produced: 500_000,
                    used: 500_000,
                    special_total: 500_000,
                    production_demand: -100_000,
                    ..Default::default()
                },
                CountryResourceRow { country: KRR, resource: 99, produced: 100_000, ..Default::default() },
                CountryResourceRow { country: UNLINKED, resource: 1, produced: 100_000, ..Default::default() },
            ]);
        }
    });
    Campaign { facts: resource_facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

fn baked_countries(campaign: &Campaign) -> BTreeMap<i32, State> {
    let instance = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    bake::testing::states(campaign, Registration::Chain(&dataset::countries::DATASET), &instance)
}

#[test]
fn resource_balance_computes_net_supply_and_demand_for_each_country_and_resource() {
    let campaign = resource_campaign();
    let instance = RESOURCES.instance(RESOURCES.defaults());
    let states = bake::testing::states(&campaign, Registration::Chain(&DATASET), &instance);

    let h0 = at(&states, 0);
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 2, "one undefined resource row and one unheld country row are withheld");
    assert!(h0.population.refused.as_ref().is_some_and(|why| why.as_str().contains("undefined resource") || why.as_str().contains("recorded definitions")));

    assert_eq!(cell(h0, "r:1", "name"), &known("Zeqq Amber"));
    assert_eq!(cell(h0, "r:1", "art"), &Cell::Art(art::resource("zq_amber", 1, "zq_amber")));
    assert_eq!(cell(h0, "r:2", "name"), &known("Zeqq Cobalt"));
    assert_eq!(cell(h0, "r:3", "name"), &known("Zeqq Amber (2)"));
    assert_eq!(cell(h0, "r:3", "art"), &Cell::Art(art::resource("zq_amber", 2, "zq_amber")));
    assert!(says(cell(h0, "r:4", "name"), "no recorded spelling"));
    assert_eq!(cell(h0, "r:4", "art"), &Cell::Empty);
    assert!(matches!(cell(h0, "r:5", "name"), Cell::Text(t) if t.text().is_some_and(|t| t.as_str() == "PRODUCTION_MATERIALS_ZQ_QUARTZ")), "a resource the recording does not name shows its localisation key: {:?}", cell(h0, "r:5", "name"));
    assert_eq!(cell(h0, "r:5", "art"), &Cell::Art(art::resource("zq_quartz", 1, "zq_quartz")));

    assert_eq!(cell(h0, "0/1", COL_NET), &value(300_000, 5));
    assert_eq!(cell(h0, "0/1", COL_SUPPLY), &value(1_500_000, 5));
    assert_eq!(cell(h0, "0/1", COL_DEMAND), &value(1_200_000, 5));

    assert_eq!(cell(h0, "0/2", COL_NET), &value(-400_000, 5));
    assert_eq!(cell(h0, "0/2", COL_SUPPLY), &value(400_000, 5));
    assert_eq!(cell(h0, "0/2", COL_DEMAND), &value(800_000, 5));

    assert_eq!(cell(h0, "0/3", COL_NET), &Cell::Value(Value::Zero));
    assert_eq!(cell(h0, "0/3", COL_SUPPLY), &Cell::Value(Value::Zero));
    assert_eq!(cell(h0, "0/3", COL_DEMAND), &Cell::Value(Value::Zero));

    assert_eq!(cell(h0, "0/4", COL_NET), &value(-600_000, 5));
    assert_eq!(cell(h0, "1/1", COL_NET), &value(400_000, 5));
    assert!(h0.table.position(&RowKey::from("0/5")).is_none());
    assert!(h0.table.position(&RowKey::from("0/99")).is_none());

    let h4 = at(&states, OUTPUT_MOVED);
    assert_eq!(cell(h4, "0/1", COL_NET), &value(500_000, 5));
    assert_eq!(cell(h4, "0/1", COL_SUPPLY), &value(1_700_000, 5));
    assert_eq!(cell(h4, "0/1", COL_DEMAND), &value(1_000_000, 5));

    let no_res = at(&states, RES_GONE);
    assert!(no_res.missing.as_deref().is_some_and(|why| why.starts_with("Resources are not known at this hour")));
    assert!(no_res.table.is_empty());
    assert_eq!(cell(at(&states, RES_GONE + 1), "0/1", COL_NET), &value(500_000, 5));

    let no_defs = at(&states, DEFS_GONE);
    assert!(no_defs.missing.as_deref().is_some_and(|why| why.starts_with("Resource definitions are not known at this hour")));
    assert!(no_defs.table.is_empty());

    let no_tokens = at(&states, TOKENS_GONE);
    assert_eq!(no_tokens.missing, None);
    assert!(says(cell(no_tokens, "r:1", "name"), "spelling was not recorded"), "missing lexical tokens never reuse stale spellings");
    assert_eq!(cell(no_tokens, "r:1", "art"), &Cell::Empty);
    assert_eq!(cell(no_tokens, "0/1", COL_NET), &value(500_000, 5));
    assert_eq!(cell(at(&states, TOKENS_GONE + 1), "r:1", "name"), &known("Zeqq Amber"));

    assert_eq!(cell(at(&states, HANDOVER), "1/1", COL_NET), &value(400_000, 5));
    assert!(at(&states, 21).missing.is_some() && at(&states, 21).table.is_empty(), "a gap refuses the hour");
    assert_eq!(cell(at(&states, 23), "0/1", COL_NET), &value(500_000, 5));
}

#[test]
fn resource_balance_bars_view_shows_signed_net_in_out_sorted_shortages_first_and_hides_unused_by_default() {
    let campaign = resource_campaign();
    let instance = RESOURCES.instance(RESOURCES.defaults());
    let states = bake::testing::states(&campaign, Registration::Chain(&DATASET), &instance);
    let countries = baked_countries(&campaign);
    let Program::Stamped(views::Stamped::Bars(program)) = BARS_VIEW.program else { panic!("resource-balance/bars is a per-hour bars view") };

    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(BARS_VIEW.beside(), &sides);

    let unbound = BARS_VIEW.options(Vec::new()).unwrap();
    assert_eq!(program(&unbound, h0, &h0.population, &beside, 0).unwrap_err(), NO_COUNTRY);

    let missing_tag = BARS_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert!(program(&missing_tag, h0, &h0.population, &beside, 0).unwrap_err().contains("No country holds ZZZ"));

    let krr = BARS_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let model = program(&krr, h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(model.spec.0.form, Form::Net);
    assert_eq!((model.spec.0.caption.as_ref(), model.spec.0.balance), (None, true), "the country is named by its chip; surplus and shortage take their own colours");
    assert_eq!((model.spec.0.name_header.as_deref(), model.spec.0.unit.as_deref()), (Some("Resource"), Some("Units Per Day")));
    assert_eq!(model.spec.0.foot.as_deref(), Some("2 Short \u{b7} 1 Not Recorded"));
    let withheld = h0.population.refused.as_ref().expect("the undefined resource row is withheld");
    assert_eq!(&*model.spec.0.warnings, [Arc::<str>::from(withheld.as_str())], "the bars say what the dataset withholds");

    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["4", "2", "1", "5"], "Hide Unused Resources is on by default: it leaves out a resource with nothing coming in or going out, and keeps one not recorded");
    let every = BARS_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("hideEmpty".to_owned(), OptionValue::Toggle(false))]).unwrap();
    let all = program(&every, h0, &h0.population, &beside, 0).unwrap();
    let keys: Vec<&str> = all.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["4", "2", "1", "3", "5"], "shortages largest first, then surpluses largest first, then balanced, then unrecorded");

    let cell_of = |key: &str, col: &str| {
        let r = model.rows.position(&RowKey::from(key)).unwrap();
        model.rows.cell(r, model.rows.column(col).unwrap()).clone()
    };
    assert_eq!(cell_of("2", bars_col::VALUE), Cell::Value(Value::known(Fixed::from_i64(-400_000, 5).unwrap())));
    assert_eq!(cell_of("2", bars_col::IN), Cell::Value(Value::known(Fixed::from_i64(400_000, 5).unwrap())));
    assert_eq!(cell_of("2", bars_col::OUT), Cell::Value(Value::known(Fixed::from_i64(800_000, 5).unwrap())));
    assert_eq!(cell_of("1", bars_col::ART), Cell::Art(art::resource("zq_amber", 1, "zq_amber")));
    assert!(matches!(cell_of("5", bars_col::VALUE), Cell::Value(Value::NotRecorded(why)) if why.as_str() == NO_ROW));

    let qrr = BARS_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("QRR"))))]).unwrap();
    let h15 = at(&states, HANDOVER);
    let sides15 = [Side::Read(Arc::new(at(&countries, HANDOVER).clone()))];
    let beside15 = Beside::new(BARS_VIEW.beside(), &sides15);
    let handed = program(&qrr, h15, &h15.population, &beside15, i32::try_from(HANDOVER).unwrap()).unwrap();
    assert!(handed.spec.0.foot.as_deref().is_some_and(|f| f.ends_with("Not Recorded")), "{:?}", handed.spec.0.foot);
    let handed_warnings: Vec<&str> = handed.spec.0.warnings.iter().map(|w| &**w).collect();
    assert_eq!(handed_warnings, h15.population.refused.iter().map(|w| w.as_str()).collect::<Vec<_>>());

    let refused = at(&states, RES_GONE);
    assert!(program(&krr, refused, &refused.population, &beside, i32::try_from(RES_GONE).unwrap()).is_err());
    assert_eq!((BARS_VIEW.kind, BARS_VIEW.view, BARS_VIEW.group, BARS_VIEW.label), ("resource-balance", "bars", "Economy", "Bars"));
}

#[test]
fn economy_resources_stored_bytes_and_version_pin() {
    let campaign = resource_campaign();
    let registration = Registration::Chain(&DATASET);
    let instance = RESOURCES.instance(RESOURCES.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[8, 17], 1, "6407 bytes a9ca5bdee53a1d6a4824a0c985e6ee2363cbf092763680f3375af697140f49c1");
}

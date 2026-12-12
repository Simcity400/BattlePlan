use std::sync::Arc;

use dataset::definitions::{Decision, DefinitionSource, Definitions, Focus, Goal, Hasher, Idea, LeaderTrait, Operation, TokenOf};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Names, Registration};
use game_model::production_detail::modifier_keys as keys;
use replay_data::rows::{CountryProductionModifiersRow, LexicalTokenRow, ModifierBreakdownNode, ProductionModifierTree, Recorded, ResourceDefinitionRow, TableId, TagHolderRow, TradeFlowRow};
use timeline::Span;
use views::{Beside, OptionValue, Program, Side};
use widget_data::model::Cell;
use widget_data::{Direction, Fixed, TextValue, Value};
use widget_models::flow::col as flow_col;
use widget_models::heat::{Entry, MatrixModel};

use super::*;
use crate::trade::{COL_DELIVERED, COL_IC, DATASET, FACTORIES_UNRECORDED, NOT_RECORDED, TRADE};
use crate::trade_view::{FLOW_VIEW, MATRIX_VIEW, TABLE_VIEW};

const FLOWS_GONE: u32 = 10;
const DEFS_GONE: u32 = 12;
const TOKENS_GONE: u32 = 13;
const AMOUNT_MOVED: u32 = 4;

pub(super) const CIVILIAN_SPEED: i64 = 300_000;
pub(super) const POWERED_CIVILIAN_SPEED: i64 = 700_000;
const POWER_SHIFTED: u32 = 6;

pub(super) struct FactoryDefines;

impl DefinitionSource for FactoryDefines {
    fn idea(&self, _: &str) -> Result<Option<Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut TokenOf<'_>) -> Result<Option<Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<Operation>, String> {
        Ok(None)
    }

    fn define_fixed5(&self, section: &str, name: &str) -> Result<i64, String> {
        match (section, name) {
            ("NProduction", "BASE_FACTORY_SPEED") => Ok(CIVILIAN_SPEED),
            ("NProduction", "POWERED_FACTORY_SPEED") => Ok(POWERED_CIVILIAN_SPEED),
            _ => Err(format!("{section}.{name} is not defined")),
        }
    }

    fn digest(&self, hash: &mut Hasher) {
        hash.update(b"zq-trade-factory-defines");
    }
}

fn trade_facts() -> Facts {
    let mut base = facts();
    let mut names = Names::default();
    names.insert("PRODUCTION_MATERIALS_ZQ_AMBER", "Zeqq Amber");
    names.insert("PRODUCTION_MATERIALS_ZQ_COBALT", "Zeqq Cobalt");
    base.names = Arc::new(names);
    base.definitions = Arc::new(Definitions::with_source(Arc::new(FactoryDefines)));
    base
}

fn deal(seller_slot: u32, seller: u32, buyer_slot: u32, buyer: u32, resource: u32, delivered: Recorded<i64>, factories: Recorded<i64>) -> TradeFlowRow {
    TradeFlowRow { seller_slot, seller, buyer_slot, buyer, resource, delivered, factories, ..Default::default() }
}

pub(super) fn production_modifiers(country: u32, power_raw: i64, power_impact: i64) -> CountryProductionModifiersRow {
    let order = [
        keys::LINE_CHANGE_PRODUCTION_EFFICIENCY_FACTOR,
        keys::OUT_OF_POWER_IMPACT_FACTOR,
        keys::PRODUCTION_FACTORY_MAX_EFFICIENCY_FACTOR,
        keys::PRODUCTION_FACTORY_EFFICIENCY_GAIN_FACTOR,
        keys::PRODUCTION_FACTORY_START_EFFICIENCY_FACTOR,
        keys::INDUSTRIAL_CAPACITY_FACTORY,
        keys::INDUSTRIAL_CAPACITY_FACTORY_POWERED,
        keys::INDUSTRIAL_CAPACITY_DOCKYARD,
        keys::INDUSTRIAL_CAPACITY_DOCKYARD_POWERED,
        keys::EQUIPMENT_CONVERSION_SPEED,
        keys::REFIT_SPEED,
    ];
    let trees = order
        .iter()
        .map(|&key| {
            let value = if key == keys::OUT_OF_POWER_IMPACT_FACTOR { power_impact } else { 90_000 };
            ProductionModifierTree { key, nodes: vec![ModifierBreakdownNode { children: 0, value, name: b"zq_total".to_vec() }], failure: Vec::new() }
        })
        .collect();
    CountryProductionModifiersRow { country, power_raw, factory_speed: [990_000; 4], trees, ..Default::default() }
}

fn trade_campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        if hour != DEFS_GONE {
            snapshot(synthetic, TableId::ResourceDefinitions, &[
                ResourceDefinitionRow { id: 1, token: 10, active: 1, factory_cost: 0 },
                ResourceDefinitionRow { id: 2, token: 11, active: 1, factory_cost: 0 },
                ResourceDefinitionRow { id: 3, token: 12, active: 1, factory_cost: 0 },
                ResourceDefinitionRow { id: 4, token: 13, active: 1, factory_cost: 0 },
            ]);
        }
        if hour != TOKENS_GONE {
            snapshot(synthetic, TableId::LexicalTokens, &[
                LexicalTokenRow { token: 10, literal: b"zq_amber".to_vec() },
                LexicalTokenRow { token: 11, literal: b"zq_cobalt".to_vec() },
                LexicalTokenRow { token: 12, literal: b"zq_amber".to_vec() },
            ]);
        }
        if hour != FLOWS_GONE {
            let amber = if hour >= AMOUNT_MOVED { 750_000 } else { 500_000 };
            let none = TagHolderRow::NONE;
            snapshot(synthetic, TableId::TradeFlows, &[
                deal(0, KRR, 1, MNN, 1, Recorded::Value(amber), Recorded::Value(2)),
                deal(0, 1_000, 1, MNN, 1, Recorded::Value(100_000), Recorded::Value(1)),
                deal(0, KRR, 1, MNN, 2, Recorded::Value(250_000), Recorded::Value(1)),
                deal(1, MNN, 0, KRR, 1, Recorded::Value(200_000), Recorded::Value(1)),
                deal(1, MNN, 0, KRR, 3, Recorded::Value(100_000), Recorded::Value(2)),
                deal(2, PQQ, 0, KRR, 4, Recorded::NotRecorded, Recorded::Value(1)),
                deal(2, PQQ, 0, KRR, 5, Recorded::Value(400_000), Recorded::NotRecorded),
                deal(1, MNN, 2, PQQ, 2, Recorded::Value(0), Recorded::Value(1)),
                deal(1, MNN, 2, PQQ, 1, Recorded::Value(0), Recorded::Value(0)),
                deal(0, KRR, 0, KRR, 1, Recorded::Value(100_000), Recorded::Value(1)),
                deal(none, UNLINKED, 0, KRR, 1, Recorded::Value(50_000), Recorded::Value(1)),
            ]);
        }
        snapshot(synthetic, TableId::CountryLinks, &links());
        let mnn_power = if hour >= POWER_SHIFTED { 100_000 } else { 50_000 };
        snapshot(synthetic, TableId::CountryProductionModifiers, &[production_modifiers(KRR, 100_000, -20_000), production_modifiers(MNN, mnn_power, 0)]);
    });
    Campaign { facts: trade_facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

fn baked_countries(campaign: &Campaign) -> BTreeMap<i32, State> {
    let instance = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    dataset_fixtures::states(campaign, Registration::Chain(&dataset::countries::DATASET), &instance)
}

#[test]
fn trade_flows_aggregate_deals_by_slot_pair_with_resource_parts_refusals_and_gaps() {
    let campaign = trade_campaign();
    let instance = TRADE.instance(TRADE.defaults());
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&DATASET), &instance);

    let h0 = at(&states, 0);
    assert_eq!(h0.missing, None);
    assert_eq!(h0.population.unplaced, 1, "the unlinked trade deal is withheld and counted");
    assert!(h0.population.refused.as_ref().is_some_and(|why| why.as_str().contains("1 trade deal")));

    for slot in ["0", "1", "2"] {
        assert_eq!(cell(h0, slot, "to"), &Cell::Empty);
        assert_eq!(cell(h0, slot, COL_DELIVERED), &Cell::Value(Value::Zero));
    }
    assert!(h0.table.position(&RowKey::from("0>0")).is_none(), "self-trade is omitted");

    let labels: Vec<(&str, &str)> = h0.table.columns().iter().filter(|c| c.key.starts_with("part:")).map(|c| (&*c.key, &*c.label)).collect();
    assert_eq!(labels, [
        ("part:zq_amber", "Zeqq Amber"),
        ("part:zq_cobalt", "Zeqq Cobalt"),
        ("part:zq_amber#2", "Zeqq Amber (2)"),
        ("part:resource:4", dataset::resources::RESOURCE_NAME_NOT_RECORDED),
        ("part:resource:5", dataset::resources::RESOURCE_NAME_NOT_RECORDED),
    ]);

    assert_eq!(cell(h0, "0>1", COL_DELIVERED), &value(850_000, 5), "deals sharing a slot pair and resource sum before totalling");
    assert_eq!(cell(h0, "0>1", "part:zq_amber"), &value(600_000, 5));
    assert_eq!(cell(h0, "0>1", "part:zq_cobalt"), &value(250_000, 5));
    assert_eq!(cell(h0, "0>1", "part:zq_amber#2"), &Cell::Value(Value::Zero), "an absent resource on a complete hour is zero, not missing");

    assert_eq!(cell(h0, "1>0", COL_DELIVERED), &value(300_000, 5));
    assert_eq!(cell(h0, "1>0", "part:zq_amber"), &value(200_000, 5));
    assert_eq!(cell(h0, "1>0", "part:zq_amber#2"), &value(100_000, 5));

    assert!(says(cell(h0, "2>0", COL_DELIVERED), NOT_RECORDED), "an unrecorded deal withholds the pair total");
    assert!(says(cell(h0, "2>0", "part:resource:4"), NOT_RECORDED));
    assert_eq!(cell(h0, "2>0", "part:resource:5"), &value(400_000, 5));

    assert_eq!(cell(h0, "1>2", COL_DELIVERED), &Cell::Value(Value::Zero));
    assert_eq!(cell(h0, "1>2", "part:zq_cobalt"), &Cell::Value(Value::Zero));

    assert_eq!(cell(at(&states, AMOUNT_MOVED), "0>1", "part:zq_amber"), &value(850_000, 5));
    assert_eq!(cell(at(&states, AMOUNT_MOVED), "0>1", COL_DELIVERED), &value(1_100_000, 5));

    let refused = at(&states, FLOWS_GONE);
    assert!(refused.missing.as_deref().is_some_and(|why| why.starts_with("Trade flows are")));
    assert!(refused.table.is_empty());
    assert_eq!(cell(at(&states, FLOWS_GONE + 1), "0>1", COL_DELIVERED), &value(1_100_000, 5));

    let no_defs = at(&states, DEFS_GONE);
    assert_eq!(no_defs.missing, None);
    assert_eq!(cell(no_defs, "0>1", "part:resource:1"), &value(850_000, 5), "missing definitions never reuse stale names from earlier hours");

    let no_tokens = at(&states, TOKENS_GONE);
    assert_eq!(no_tokens.missing, None);
    assert_eq!(cell(no_tokens, "0>1", "part:resource:1"), &value(850_000, 5), "missing lexical tokens never reuse stale spellings from earlier hours");
    assert_eq!(cell(at(&states, TOKENS_GONE + 1), "0>1", "part:zq_amber"), &value(850_000, 5));

    assert!(at(&states, 21).missing.is_some() && at(&states, 21).table.is_empty(), "a gap refuses the hour");
    assert_eq!(cell(at(&states, 23), "0>1", COL_DELIVERED), &value(1_100_000, 5));
}

#[test]
fn trade_flows_price_each_deal_at_the_importers_civilian_factory_output() {
    let campaign = trade_campaign();
    let instance = TRADE.instance(TRADE.defaults());
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&DATASET), &instance);
    let h0 = at(&states, 0);

    let ic_labels: Vec<(&str, &str)> = h0.table.columns().iter().filter(|c| c.key.starts_with("ic:")).map(|c| (&*c.key, &*c.label)).collect();
    assert_eq!(ic_labels, [
        ("ic:zq_amber", "Zeqq Amber"),
        ("ic:zq_cobalt", "Zeqq Cobalt"),
        ("ic:zq_amber#2", "Zeqq Amber (2)"),
        ("ic:resource:4", dataset::resources::RESOURCE_NAME_NOT_RECORDED),
        ("ic:resource:5", dataset::resources::RESOURCE_NAME_NOT_RECORDED),
    ]);
    for slot in ["0", "1", "2"] {
        assert_eq!(cell(h0, slot, COL_IC), &Cell::Value(Value::Zero));
    }

    assert_eq!(cell(h0, "0>1", "ic:zq_amber"), &value(1_500_000, 5), "three civilian factories at a half-powered 3 + 0.5 × (7 - 3) = 5 IC a day");
    assert_eq!(cell(h0, "0>1", "ic:zq_cobalt"), &value(500_000, 5));
    assert_eq!(cell(h0, "0>1", COL_IC), &value(2_000_000, 5));
    assert_eq!(cell(at(&states, POWER_SHIFTED), "0>1", COL_IC), &value(2_800_000, 5), "the importer's own power share at that hour sets its factory output");

    assert_eq!(cell(h0, "1>0", "ic:zq_amber"), &value(620_000, 5), "a power impact of -20% leaves a fully powered importer 0.8 powered: 3 + 0.8 × 4 = 6.2");
    assert_eq!(cell(h0, "1>0", "ic:zq_amber#2"), &value(1_240_000, 5));
    assert_eq!(cell(h0, "1>0", COL_IC), &value(1_860_000, 5));

    assert_eq!(cell(h0, "2>0", "ic:resource:4"), &value(620_000, 5), "the factories paid stand on their own when the delivered amount was not recorded");
    assert!(says(cell(h0, "2>0", "ic:resource:5"), FACTORIES_UNRECORDED));
    assert!(says(cell(h0, "2>0", COL_IC), FACTORIES_UNRECORDED));

    let unpriced = cell(h0, "1>2", COL_IC);
    assert!(matches!(unpriced, Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("civilian factory output was not recorded")), "an importer without recorded production modifiers is not priced: {unpriced:?}");
    assert_eq!(cell(h0, "1>2", "ic:zq_amber"), &Cell::Value(Value::Zero), "no factories paid is no IC, priced or not");

    let mut bare = trade_campaign();
    bare.facts.definitions = Arc::new(Definitions::unavailable("zq content withheld"));
    let bare_states = dataset_fixtures::states(&bare, Registration::Chain(&DATASET), &instance);
    let no_defines = cell(at(&bare_states, 0), "0>1", COL_IC);
    assert!(matches!(no_defines, Cell::Value(Value::NotRecorded(why)) if why.as_str().contains("factory speed")), "missing defines name the define: {no_defines:?}");
    assert_eq!(cell(at(&bare_states, 0), "0>1", COL_DELIVERED), &value(850_000, 5), "units delivered need no defines");
}

#[test]
fn trade_flow_view_projects_exporters_importers_and_resource_parts_and_keeps_missing_missing() {
    let campaign = trade_campaign();
    let instance = TRADE.instance(TRADE.defaults());
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&DATASET), &instance);
    let countries = baked_countries(&campaign);
    let Program::Stamped(views::Stamped::Flow(program)) = FLOW_VIEW.program else { panic!("trade-flows/flow is a flow view") };
    let options = FLOW_VIEW.options(Vec::new()).unwrap();

    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(FLOW_VIEW.beside(), &sides);
    let model = program(&options, h0, &h0.population, &beside, 0).unwrap();

    let node_name = |key: &str| {
        let r = model.nodes.position(&RowKey::from(key)).unwrap_or_else(|| panic!("no node {key}"));
        model.nodes.cell(r, model.nodes.column(flow_col::NAME).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str().to_owned())
    };
    assert_eq!(node_name("l:0").as_deref(), Some("Korr Republic"));
    assert_eq!(node_name("r:1").as_deref(), Some("Menn Directorate"));
    assert_eq!(node_name("l:2").as_deref(), Some("Peqq Freeholds"));

    let edge = |from: &str, to: &str, col: &str| {
        let r = model.edges.position(&widget_models::flow::edge_key(from, to)).unwrap_or_else(|| panic!("no edge {from}->{to}"));
        model.edges.cell(r, model.edges.column(col).unwrap()).value().cloned().unwrap()
    };
    assert_eq!(edge("l:0", "r:1", flow_col::AMOUNT), Value::known(Fixed::integer(9)), "units are whole, each resource rounded on its own as the game's trade screen rounds them (6 and 2.5 make 6 and 3)");
    assert_eq!(edge("l:0", "r:1", &flow_col::part("part:zq_amber")), Value::known(Fixed::integer(6)));
    assert!(matches!(edge("l:2", "r:0", flow_col::AMOUNT), Value::NotRecorded(why) if why.as_str() == NOT_RECORDED));
    assert!(matches!(edge("l:2", "r:0", &flow_col::part("part:resource:4")), Value::NotRecorded(why) if why.as_str() == NOT_RECORDED));
    assert_eq!(edge("l:2", "r:0", &flow_col::part("part:resource:5")), Value::known(Fixed::integer(4)));
    assert_eq!(edge("l:1", "r:2", flow_col::AMOUNT), Value::Zero);
    assert_eq!(model.spec.0.unit.as_deref(), Some("Units Per Day"), "resource units are the default measure");

    let paid_options = FLOW_VIEW.options([("measure".to_owned(), OptionValue::Choice(Arc::from("ic")))]).unwrap();
    let paid = program(&paid_options, h0, &h0.population, &beside, 0).unwrap();
    let paid_edge = |col: &str| {
        let r = paid.edges.position(&widget_models::flow::edge_key("l:0", "r:1")).unwrap();
        paid.edges.cell(r, paid.edges.column(col).unwrap()).value().cloned().unwrap()
    };
    assert_eq!(paid.spec.0.unit.as_deref(), Some("IC Per Day"));
    assert_eq!(paid_edge(flow_col::AMOUNT), Value::known(Fixed::from_i64(2_000_000, 5).unwrap()));
    assert_eq!(paid_edge(&flow_col::part("ic:zq_amber")), Value::known(Fixed::from_i64(1_500_000, 5).unwrap()), "the hover breaks IC down by resource too");

    let held = |follow: &str| {
        let options = FLOW_VIEW.options([("top".to_owned(), OptionValue::Count(Some(1))), ("follow".to_owned(), OptionValue::Country(Some(Arc::from(follow))))]).unwrap();
        let model = program(&options, h0, &h0.population, &beside, 0).unwrap();
        let held = model.nodes.column(flow_col::HELD).unwrap();
        model.nodes.rows().iter().filter(|r| r.cells[held].int() == Some(1)).map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(held("PQQ"), ["l:2", "r:2"], "the country always shown is held on both sides");
    assert_eq!(held("MNN"), ["l:1", "r:1"], "and follows the selection");

    let drill = model.spec.0.drill.as_ref().expect("each country drills into its own trade");
    let into = drill.part("l:0").expect("an exporter drills");
    assert_eq!((into.ids.as_slice(), &*into.title), (&[Arc::from("KRR")][..], "Korr Republic Trade"));
    let drilled = program(&options.drilled(Some(views::Drilled { path: vec![Arc::from("KRR")], root: 0, label: None })), h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(drilled.spec.0.form, widget_models::flow::Form::Centred, "a drilled country sits in the centre");
    let keys: Vec<&str> = drilled.nodes.rows().iter().map(|r| r.key.as_str()).collect();
    assert!(keys.contains(&"c:0") && keys.contains(&"l:1") && keys.contains(&"r:1"), "its suppliers on the left, its customers on the right: {keys:?}");
    let foot = drilled.spec.0.foot.as_ref().expect("the drilled foot totals what came in and went out");
    let words: Vec<String> = foot.figure_words(false).into_iter().map(|(w, _)| w).collect();
    assert_eq!(words.first().map(String::as_str), Some("Total"));
    assert!(words.iter().any(|w| w == "In") && words.iter().any(|w| w == "Out") && words.last().map(String::as_str) == Some("Units Per Day"), "Total In n, Out n and the unit: {words:?}");

    let totals = dataset_fixtures::states(&campaign, Registration::Chain(&crate::trade::TOTALS_DATASET), &crate::trade::TRADE_TOTALS.instance(crate::trade::TRADE_TOTALS.defaults()));
    let ranged = FLOW_VIEW.options([("measure".to_owned(), OptionValue::Choice(Arc::from("ic"))), ("flow-period".to_owned(), OptionValue::Choice(Arc::from("total"))), ("flow-since".to_owned(), OptionValue::Number(Some(6))), ("flow-until".to_owned(), OptionValue::Number(Some(9)))]).unwrap();
    let h9 = at(&states, 9);
    let sides = [Side::Read(Arc::new(at(&countries, 9).clone())), Side::Read(Arc::new(at(&totals, 9).clone())), Side::Read(Arc::new(at(&totals, 6).clone()))];
    let totalled = Beside::new(FLOW_VIEW.beside(), &sides);
    let total = program(&ranged, h9, &h9.population, &totalled, views::stamp::UNSTAMPED).unwrap();
    let r = total.edges.position(&widget_models::flow::edge_key("l:0", "r:1")).unwrap();
    assert_eq!(total.edges.cell(r, total.edges.column(flow_col::AMOUNT).unwrap()).value(), Some(&Value::known(Fixed::from_i64(35, 1).unwrap())), "a date range totals the IC paid between its dates, three hours at 28 IC per day");
    assert_eq!(total.spec.0.unit.as_deref(), Some("IC"), "a total says IC, not IC Per Day");
    let amber = total.parts.position(&RowKey::from("ic:zq_amber")).unwrap();
    assert_eq!(total.parts.cell(amber, total.parts.column(flow_col::PART_NAME).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Zeqq Amber"), "a total's resources are named as the hour's trade names them");

    let refused = at(&states, FLOWS_GONE);
    assert!(program(&options, refused, &refused.population, &beside, i32::try_from(FLOWS_GONE).unwrap()).is_err());
    assert_eq!((FLOW_VIEW.kind, FLOW_VIEW.view, FLOW_VIEW.group, FLOW_VIEW.label), ("trade-flows", "flow", "Economy", "Flows"));
}

#[test]
fn trade_table_view_shows_signed_net_by_partner_and_resource_for_the_chosen_country() {
    let campaign = trade_campaign();
    let instance = TRADE.instance(TRADE.defaults());
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&DATASET), &instance);
    let countries = baked_countries(&campaign);
    let Program::Stamped(views::Stamped::Table(program)) = TABLE_VIEW.program else { panic!("trade-flows/table is a table view") };

    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(TABLE_VIEW.beside(), &sides);

    let unbound = TABLE_VIEW.options(Vec::new()).unwrap();
    assert_eq!(program(&unbound, h0, &h0.population, &beside, 0).unwrap_err(), views::common::choose_country());

    let unknown = TABLE_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert!(program(&unknown, h0, &h0.population, &beside, 0).unwrap_err() == views::common::country_absent());

    let krr = TABLE_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR"))))]).unwrap();
    let model = program(&krr, h0, &h0.population, &beside, 0).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["partner", "part:zq_amber", "part:zq_cobalt", "part:zq_amber#2", "part:resource:4", "part:resource:5", "net"]);
    assert_eq!(model.spec().sort, Some((u16::try_from(model.column("net").unwrap()).unwrap(), Direction::Descending)));
    assert!(model.spec().warnings.iter().any(|w| w.contains("1 trade deal")), "unlinked trade deals stay warned");

    let val = |row_key: &str, col: &str| -> Value {
        let r = model.rows().position(&RowKey::from(row_key)).unwrap_or_else(|| panic!("missing row {row_key}"));
        model.rows().cell(r, model.column(col).unwrap()).value().cloned().unwrap_or_else(|| panic!("expected Value at {row_key}/{col}"))
    };
    assert_eq!(val("MNN#1", "part:zq_amber"), Value::known(Fixed::from_i64(-400_000, 5).unwrap()));
    assert_eq!(val("MNN#1", "part:zq_cobalt"), Value::known(Fixed::from_i64(-250_000, 5).unwrap()));
    assert_eq!(val("MNN#1", "part:zq_amber#2"), Value::known(Fixed::from_i64(100_000, 5).unwrap()));
    assert_eq!(val("MNN#1", "net"), Value::known(Fixed::from_i64(-550_000, 5).unwrap()));
    assert!(matches!(val("PQQ#2", "part:resource:4"), Value::NotRecorded(why) if why.as_str() == NOT_RECORDED));
    assert_eq!(val("PQQ#2", "part:resource:5"), Value::known(Fixed::from_i64(400_000, 5).unwrap()));
    assert!(matches!(val("PQQ#2", "net"), Value::NotRecorded(why) if why.as_str() == NOT_RECORDED));

    let pqq = TABLE_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("PQQ"))))]).unwrap();
    let pqq_model = program(&pqq, h0, &h0.population, &beside, 0).unwrap();
    let pqq_keys: Vec<&str> = pqq_model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(pqq_keys[1..], ["partner", "part:resource:4", "part:resource:5", "net"], "unused resources for the chosen country are omitted");
    let krr_row = pqq_model.rows().position(&RowKey::from("KRR#0")).unwrap();
    assert_eq!(pqq_model.rows().cell(krr_row, pqq_model.column("part:resource:5").unwrap()).value(), Some(&Value::known(Fixed::from_i64(-400_000, 5).unwrap())));
    let mnn_row = pqq_model.rows().position(&RowKey::from("MNN#1")).unwrap();
    assert_eq!(pqq_model.rows().cell(mnn_row, pqq_model.column("net").unwrap()).value(), Some(&Value::Zero));

    let krr_ic = TABLE_VIEW.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("KRR")))), ("measure".to_owned(), OptionValue::Choice(Arc::from("ic")))]).unwrap();
    let ic_model = program(&krr_ic, h0, &h0.population, &beside, 0).unwrap();
    let ic_keys: Vec<&str> = ic_model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(ic_keys[1..], ["partner", "ic:zq_amber", "ic:zq_cobalt", "ic:zq_amber#2", "ic:resource:4", "ic:resource:5", "net"]);
    let mnn_ic = ic_model.rows().position(&RowKey::from("MNN#1")).unwrap();
    assert_eq!(ic_model.rows().cell(mnn_ic, ic_model.column("net").unwrap()).value(), Some(&Value::known(Fixed::from_i64(-140_000, 5).unwrap())), "KRR pays 18.6 IC a day for MNN's goods and MNN pays it 20");

    let refused = at(&states, FLOWS_GONE);
    assert!(program(&krr, refused, &refused.population, &beside, i32::try_from(FLOWS_GONE).unwrap()).is_err());
    assert_eq!((TABLE_VIEW.kind, TABLE_VIEW.view, TABLE_VIEW.group, TABLE_VIEW.label), ("trade-flows", "table", "Economy", "Table"));
}

fn matrix_entry<'a>(model: &'a MatrixModel, row: &str, col: &str) -> &'a Entry {
    let r = model.rows.position(&RowKey::from(row)).unwrap_or_else(|| panic!("missing matrix row {row}"));
    let cells_col = model.rows.column("cells").unwrap();
    let absent_col = model.rows.column("absent").unwrap();
    let entries = model.rows.get(r, cells_col).unwrap().entries();
    if let Ok(i) = entries.binary_search_by(|(k, _)| (**k).cmp(col)) {
        return &entries[i].1;
    }
    model.rows.get(r, absent_col).unwrap().entry().unwrap()
}

#[test]
fn trade_matrix_view_projects_directed_deliveries_zero_absent_pairs_and_missing_deals() {
    let campaign = trade_campaign();
    let instance = TRADE.instance(TRADE.defaults());
    let states = dataset_fixtures::states(&campaign, Registration::Chain(&DATASET), &instance);
    let countries = baked_countries(&campaign);
    let Program::Stamped(views::Stamped::HeatMatrix(program)) = MATRIX_VIEW.program else { panic!("trade-flows/matrix is a heat matrix view") };

    let h0 = at(&states, 0);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(MATRIX_VIEW.beside(), &sides);
    assert!(MATRIX_VIEW.beside().iter().all(|read| read.dataset.name != dataset::factories::FACTORIES.name), "the matrix ranks by trade and reads no factories");

    let all = MATRIX_VIEW.options(Vec::new()).unwrap();
    let model = program(&all, h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(matrix_entry(&model, "KRR#0", "MNN#1"), &Entry::Value(Value::known(Fixed::integer(9))), "each resource is whole units on its own, as the game's trade screen rounds it: Amber 6 and Cobalt 2.5 make 6 + 3");
    assert_eq!(matrix_entry(&model, "MNN#1", "KRR#0"), &Entry::Value(Value::known(Fixed::integer(3))));
    let whole_parts = |m: &MatrixModel| {
        let r = m.rows.position(&RowKey::from("KRR#0")).unwrap();
        let list = m.rows.get(r, m.rows.column("parts").unwrap()).unwrap().parts();
        list.iter().find(|(c, _)| &**c == "MNN#1").map(|(_, p)| p.iter().map(|p| (p.key.to_string(), p.value.clone())).collect::<Vec<_>>()).unwrap_or_default()
    };
    assert_eq!(whole_parts(&model), [("part:zq_amber".to_owned(), Value::known(Fixed::integer(6))), ("part:zq_cobalt".to_owned(), Value::known(Fixed::integer(3)))], "the drill's parts are whole units");
    let r = model.rows.position(&RowKey::from("KRR#0")).unwrap();
    assert_eq!(model.rows.get(r, model.rows.column("margin").unwrap()).unwrap().base().value(), Some(&Value::known(Fixed::integer(9))), "and the Total adds the whole figures");
    let tips = widget_models::heat::cell_tips(&model, r, "MNN#1");
    assert!(tips.iter().any(|t| t.value == widget_data::tooltip::TipValue::Figure("3".into())), "the hover's resources are whole units: {tips:?}");
    assert_eq!(matrix_entry(&model, "KRR#0", "PQQ#2"), &Entry::Value(Value::Zero), "an unlisted pair on a complete hour is zero trade, not missing");
    assert!(matches!(matrix_entry(&model, "PQQ#2", "KRR#0"), Entry::Value(Value::NotRecorded(why)) if why.as_str() == NOT_RECORDED));
    assert_eq!(model.spec.0.scale.unit.as_deref(), Some("Units Per Day"));

    let paid_options = MATRIX_VIEW.options([("measure".to_owned(), OptionValue::Choice(Arc::from("ic")))]).unwrap();
    let paid = program(&paid_options, h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(paid.spec.0.scale.unit.as_deref(), Some("IC Per Day"));
    assert_eq!(matrix_entry(&paid, "KRR#0", "MNN#1"), &Entry::Value(Value::known(Fixed::from_i64(2_000_000, 5).unwrap())));
    let parts_of = |m: &MatrixModel| {
        let r = m.rows.position(&RowKey::from("KRR#0")).unwrap();
        let list = m.rows.get(r, m.rows.column("parts").unwrap()).unwrap().parts();
        list.iter().find(|(c, _)| &**c == "MNN#1").map(|(_, p)| p.iter().map(|p| p.key.to_string()).collect::<Vec<_>>()).unwrap_or_default()
    };
    assert!(!parts_of(&model).is_empty() && parts_of(&model).iter().all(|k| k.starts_with("part:")), "units drill by delivered resource: {:?}", parts_of(&model));
    assert!(!parts_of(&paid).is_empty() && parts_of(&paid).iter().all(|k| k.starts_with("ic:")), "IC drills by the IC paid per resource: {:?}", parts_of(&paid));
    assert_eq!(paid.spec.0.drill.as_ref().map(|d| &*d.unit), Some("IC Per Day"), "the drilled total takes the measure's unit");
    let r = paid.rows.position(&RowKey::from("KRR#0")).unwrap();
    assert!(!widget_models::heat::cell_tips(&paid, r, "MNN#1").is_empty(), "the hover breaks the pair down by resource");

    let top2 = MATRIX_VIEW.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let ranked = program(&top2, h0, &h0.population, &beside, 0).unwrap();
    let keys: Vec<&str> = ranked.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KRR#0", "MNN#1"], "the two countries with the most trade a day, imports and exports together");
    let top1 = MATRIX_VIEW.options([("top".to_owned(), OptionValue::Count(Some(1)))]).unwrap();
    let first = program(&top1, h0, &h0.population, &beside, 0).unwrap();
    assert_eq!(first.rows.rows().iter().map(|r| r.key.as_str()).collect::<Vec<_>>(), ["KRR#0"], "a tie in trade goes to the lower slot");

    let with_unheld = MATRIX_VIEW.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KRR"), Arc::from("ZZZ")]))]).unwrap();
    let unheld_model = program(&with_unheld, h0, &h0.population, &beside, 0).unwrap();
    assert!(matches!(matrix_entry(&unheld_model, "KRR#0", "unheld:ZZZ"), Entry::Value(Value::NotRecorded(why)) if why.as_str().contains("not held")));

    let refused = at(&states, FLOWS_GONE);
    assert!(program(&all, refused, &refused.population, &beside, i32::try_from(FLOWS_GONE).unwrap()).is_err());
    assert_eq!((MATRIX_VIEW.kind, MATRIX_VIEW.view, MATRIX_VIEW.group, MATRIX_VIEW.label), ("trade-flows", "matrix", "Economy", "Matrix"));
}

#[test]
fn trade_totals_count_each_hours_paid_ic_across_the_branch_and_a_range_subtracts_its_start() {
    use crate::totals::{ic_at, ic_between};
    let states = states(&trade_campaign(), &crate::trade::TOTALS_DATASET);
    let registration = Registration::Chain(&crate::trade::TOTALS_DATASET);
    let descriptor = registration.descriptor();
    dataset_fixtures::read_again_at_a_load(&trade_campaign(), registration, &descriptor.instance(descriptor.defaults()), (0, 0), 6, 12);
    let total = |hour: u32| {
        let state = at(&states, hour);
        ic_at(state, row(state, "0>1"), COL_IC, i32::try_from(hour).unwrap())
    };
    let ic = |raw: i64| Value::known(Fixed::from_i64(raw, 1).unwrap());
    assert_eq!(total(0), Value::Zero, "nothing has moved before the first hour ends");
    assert_eq!(total(6), ic(50), "six hours at 20 IC per day");
    assert_eq!(total(9), ic(85), "then three hours at 28 IC per day, once the importer's power share rose");
    assert_eq!(ic_between(&total(9), Some(&total(6))), ic(35), "a range is its end's total less its start's");
    let after_refusal = total(13);
    assert!(matches!(&after_refusal, Value::Partial { value, bound: widget_data::Bound::AtLeast, .. } if *value == Fixed::from(12_i64)), "an hour economy.trade refused counts nothing and leaves the total at least what was counted: {after_refusal:?}");
    let state = at(&states, 13);
    assert!(cell(state, "0>1", crate::totals::SINCE) != &Cell::Empty, "the form keeps the hour the rate last changed");
    assert!(matches!(total(29), Value::Partial { .. }), "a gap leaves the total at least what was counted");
    assert!(total(29).measured().unwrap() > total(13).measured().unwrap(), "the pair keeps counting after the gap");

}

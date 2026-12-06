use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::level::Held;
use dataset::stream::{Dark, Reading};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Facts, Names, Registration, State, art};
use replay_data::rows::{CountryLinkRow, CountryResourceRow, LexicalTokenRow, ProductionLicenseRecordRow, ResourceDefinitionRow, TableId, WarLendLeaseHistoryRow, WarOwnedRelationRow};
use timeline::Span;
use views::series::part_key;
use views::{Beside, OptionValue, Program, Side, View};
use widget_bars::col as bars_col;
use widget_core::model::{Cell, RowKey};
use widget_core::{Fixed, TextValue, Value};
use widget_flow::col as flow_col;

use crate::tests::{HANDOVER, KRR, MNN, PQQ, UNLINKED, at, cell, facts, holders, known, links, says, tag_names, value};

const MOVED: u32 = 5;
const HISTORIES_GONE: u32 = 10;
const LICENCES_GONE: u32 = 11;
const ROSTERS_GONE: u32 = 12;
const RESOURCES_GONE: u32 = 13;
const DEFINITIONS_GONE: u32 = 14;
const STRAY: u32 = 103;

pub(crate) struct Hours {
    chunks: Vec<Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
}

impl dataset::chart_read::Source for Hours {
    fn chunks(&self) -> &[Span] {
        &self.chunks
    }

    fn hours(&mut self, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let shows = through.min(self.chunks[0].last());
        self.hours.iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }

    fn level(&mut self, level: usize, _: usize, from: i32, through: i32, each: &mut dyn FnMut(i32, &[u8])) -> Result<i32, String> {
        let span = dataset::level::level_span(self.chunks[0], dataset::level::LEVELS[level]);
        let shows = through.min(span.last());
        self.levels[level].iter().filter(|(at, _)| (from..=shows).contains(at)).for_each(|(at, bytes)| each(*at, bytes));
        Ok(shows)
    }
}

pub(crate) fn series_source(absent: &str, last: i32, values: impl Fn(i32) -> Vec<(u64, Reading)>) -> Hours {
    let mut out = dataset::stream_out::SeriesOut::new(absent);
    let hours: Vec<(i32, Vec<u8>)> = (0..=last)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            for (key, reading) in values(hour) {
                out.set(key, reading);
            }
            let mut bytes = Vec::new();
            if hour == 0 {
                out.take(&mut Vec::new());
                out.seed(&mut bytes);
            } else {
                out.take(&mut bytes);
            }
            (hour, bytes)
        })
        .collect();
    let chunk = Span::new(0, last).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    Hours { chunks: vec![chunk], hours, levels }
}

pub(crate) fn slice(source: &mut Hours, last: i32) -> views::Slice {
    let read = dataset::chart_read::read(source, None, 0, last, 0).unwrap();
    let window = views::Window::new(views::Base::Series(Box::new(read)), 0, last, Vec::new());
    views::Slice { window, through: last }
}

pub(crate) fn baked_countries(campaign: &Campaign) -> BTreeMap<i32, State> {
    let instance = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    bake::testing::states(campaign, Registration::Chain(&dataset::countries::DATASET), &instance)
}

pub(crate) fn country(view: &'static View, tag: Option<&str>) -> views::Options {
    view.options(tag.map(|tag| ("country".to_owned(), OptionValue::Country(Some(Arc::from(tag)))))).unwrap()
}

pub(crate) fn line_value(model: &widget_time_chart::TimeChartModel, key: &str, hour: i32) -> Value {
    match model.answer(&RowKey::from(key), hour) {
        Some(widget_time_chart::Answer::At { value, .. } | widget_time_chart::Answer::Listed { value, .. }) => value,
        other => panic!("{key} has no reading at {hour}: {other:?}"),
    }
}

pub(crate) fn line_name(model: &widget_time_chart::TimeChartModel, key: &str) -> Option<String> {
    model.name(&RowKey::from(key)).and_then(TextValue::text).map(|t| t.as_str().to_owned())
}

fn trade_aid_facts() -> Facts {
    let mut base = facts();
    let mut names = Names::default();
    names.insert("PRODUCTION_MATERIALS_ZQ_AMBER", "Zeqq Amber");
    names.insert("PRODUCTION_MATERIALS_ZQ_COBALT", "Zeqq Cobalt");
    base.names = Arc::new(names);
    base
}

fn history(country: u32, target: u32, figures: [i64; 4]) -> WarLendLeaseHistoryRow {
    let [industry_sent, fuel_sent, industry_received, fuel_received] = figures;
    WarLendLeaseHistoryRow { country, target, industry_sent, fuel_sent, industry_received, fuel_received }
}

fn licence(owner: u32, ordinal: u32, giver: u32) -> ProductionLicenseRecordRow {
    ProductionLicenseRecordRow { owner, ordinal, giver, ..Default::default() }
}

fn resource(country: u32, resource: u32, special_total: i64, production_demand: i64) -> CountryResourceRow {
    CountryResourceRow { country, resource, special_total, production_demand, ..Default::default() }
}

fn campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        let mut linked = links();
        linked.push(CountryLinkRow { id: STRAY, canonical_slot: 7 });
        snapshot(synthetic, TableId::CountryLinks, &linked);
        if hour != HISTORIES_GONE {
            let sent = if hour >= MOVED { 700_000 } else { 500_000 };
            snapshot(synthetic, TableId::WarLendLeaseHistories, &[
                history(KRR, MNN, [sent, 0, 0, 0]),
                history(KRR, PQQ, [100_000, 3_000_000, 0, 0]),
                history(PQQ, KRR, [0, 0, 100_000, 3_000_000]),
                history(STRAY, KRR, [0, 200_000, 0, 0]),
                history(UNLINKED, KRR, [0, 0, 1, 0]),
            ]);
        }
        if hour != ROSTERS_GONE {
            snapshot(synthetic, TableId::WarOwnedRelations, &[
                WarOwnedRelationRow { owner: KRR, ordinal: 0, first_country: KRR, second_country: MNN, ..Default::default() },
                WarOwnedRelationRow { owner: KRR, ordinal: 1, first_country: KRR, second_country: UNLINKED, ..Default::default() },
            ]);
        }
        if hour != LICENCES_GONE {
            let mut records = vec![licence(MNN, 0, KRR), licence(MNN, 1, KRR), licence(PQQ, 0, KRR), licence(KRR, 0, KRR), licence(PQQ, 1, UNLINKED)];
            if hour >= MOVED {
                records.push(licence(PQQ, 2, MNN));
            }
            snapshot(synthetic, TableId::ProductionLicenseRecords, &records);
        }
        if hour != DEFINITIONS_GONE {
            snapshot(synthetic, TableId::ResourceDefinitions, &[ResourceDefinitionRow { id: 1, token: 10, active: 1, factory_cost: 0 }, ResourceDefinitionRow { id: 2, token: 11, active: 1, factory_cost: 0 }, ResourceDefinitionRow { id: 3, token: 12, active: 1, factory_cost: 0 }]);
        }
        snapshot(synthetic, TableId::LexicalTokens, &[LexicalTokenRow { token: 10, literal: b"zq_amber".to_vec() }, LexicalTokenRow { token: 11, literal: b"zq_cobalt".to_vec() }]);
        if hour != RESOURCES_GONE {
            let amber = if hour >= MOVED { 1_000_000 } else { 800_000 };
            snapshot(synthetic, TableId::CountryResources, &[resource(KRR, 1, amber, -500_000), resource(KRR, 2, 200_000, -600_000), resource(MNN, 1, 500_000, -100_000), resource(UNLINKED, 1, 100_000, 0)]);
        }
    });
    Campaign { facts: trade_aid_facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

fn hour(at: u32) -> i32 {
    i32::try_from(at).unwrap()
}

#[test]
fn lend_lease_balance_sums_each_countrys_histories_and_lists_roster_countries_at_zero() {
    use crate::lend_lease_balance::{DATASET, FUEL_RECEIVED, FUEL_SENT, INDUSTRY_RECEIVED, INDUSTRY_SENT, LEND_LEASE_BALANCE};
    let campaign = campaign();
    let states = bake::testing::states(&campaign, Registration::Chain(&DATASET), &LEND_LEASE_BALANCE.instance(LEND_LEASE_BALANCE.defaults()));

    let h0 = at(&states, 0);
    assert_eq!(h0.missing, None);
    let keys: Vec<&str> = h0.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KRR#0", "MNN#1", "PQQ#2"], "every held slot with a history or a roster place; the stray link's slot 7 holds no tag");
    assert_eq!(cell(h0, "KRR#0", "name"), &known("Korr Republic"));
    assert_eq!(cell(h0, "KRR#0", INDUSTRY_SENT), &value(600_000, 5), "KRR's two histories summed");
    assert_eq!(cell(h0, "KRR#0", FUEL_SENT), &value(3_000_000, 5));
    assert_eq!(cell(h0, "KRR#0", INDUSTRY_RECEIVED), &Cell::Value(Value::known(Fixed::ZERO)));
    assert_eq!(cell(h0, "PQQ#2", INDUSTRY_RECEIVED), &value(100_000, 5));
    assert_eq!(cell(h0, "PQQ#2", FUEL_RECEIVED), &value(3_000_000, 5));
    assert_eq!(cell(h0, "MNN#1", INDUSTRY_SENT), &Cell::Value(Value::known(Fixed::ZERO)), "on a war roster without a history: a recorded zero");
    for key in [INDUSTRY_RECEIVED, INDUSTRY_SENT, FUEL_RECEIVED, FUEL_SENT] {
        let format = &h0.table.columns()[h0.table.column(key).unwrap()].format;
        assert_eq!(format, &widget_core::Format::Number(widget_core::NumberFormat::new(2).fixed()), "{key}: one precision down the column, 8,000.00 beside 2,419.71");
    }
    assert_eq!(h0.population.unplaced, 3, "the unlinked history, the unlinked roster entry and the unheld slot 7");
    assert!(h0.population.refused.as_ref().is_some_and(|why| why.as_str().contains("1 lend-lease histories name a country with no identity")));

    assert_eq!(cell(at(&states, MOVED), "KRR#0", INDUSTRY_SENT), &value(800_000, 5));

    let refused = at(&states, HISTORIES_GONE);
    assert!(refused.missing.as_ref().is_some_and(|why| why.contains("Lend-lease histories are not recorded")));
    assert_eq!(refused.table.len(), 0);

    let rosters = at(&states, ROSTERS_GONE);
    assert_eq!(rosters.missing, None);
    assert!(rosters.table.position(&RowKey::from("MNN#1")).is_none(), "without the rosters a country with no history is not known to have none");
    assert!(rosters.population.refused.as_ref().is_some_and(|why| why.as_str().contains("war rosters are not recorded")));

    let handed = at(&states, HANDOVER);
    assert!(handed.table.position(&RowKey::from("QRR#1")).is_some(), "the roster's country is named by who holds its slot at the hour");
    assert!(at(&states, 23).missing.is_none());
}

#[test]
fn lend_lease_balance_view_sets_received_against_sent_for_the_chosen_measure() {
    use crate::lend_lease_balance::{DATASET, LEND_LEASE_BALANCE};
    use crate::lend_lease_balance_view::BALANCE_VIEW;
    let campaign = campaign();
    let states = bake::testing::states(&campaign, Registration::Chain(&DATASET), &LEND_LEASE_BALANCE.instance(LEND_LEASE_BALANCE.defaults()));
    let Program::Bars(bind) = BALANCE_VIEW.program else { panic!("lend-lease-balance is a bound bars view") };
    BALANCE_VIEW.hosted().unwrap();
    let h0 = at(&states, 0);
    let project = |options: &views::Options| widget_bars::project_population(&bind(options), &h0.table, &widget_bars::Population::default(), 0).unwrap();
    let side = |model: &widget_bars::BarsModel, key: &str, col: &str| model.rows.cell(model.rows.position(&RowKey::from(key)).unwrap(), model.rows.column(col).unwrap()).clone();

    let industry = project(&BALANCE_VIEW.options(Vec::new()).unwrap());
    assert_eq!(industry.spec.0.form, widget_bars::Form::Paired);
    let spec = &industry.spec.0;
    assert_eq!((spec.ratio, spec.order, spec.name_header.as_deref()), (Some((widget_bars::RatioTone::Neutral, views::chart::RATIO_DECIMALS)), Some(widget_bars::Head::Left), Some("Country")), "received against sent has no better side, so its ratio is not coloured");
    assert_eq!((spec.foot.as_deref(), spec.unit.as_deref()), (Some("Top 10 By Industry Received"), Some("Industry")));
    assert_eq!(side(&industry, "KRR#0", bars_col::RIGHT), value(600_000, 5), "industry is the default measure, sent on the right");
    assert_eq!(side(&industry, "PQQ#2", bars_col::LEFT), value(100_000, 5), "received on the left");

    let fuel = project(&BALANCE_VIEW.options([("measure".to_owned(), OptionValue::Choice(Arc::from("fuel")))]).unwrap());
    assert_eq!(side(&fuel, "KRR#0", bars_col::RIGHT), value(3_000_000, 5));
    assert_eq!(side(&fuel, "PQQ#2", bars_col::LEFT), value(3_000_000, 5));
    assert_eq!((BALANCE_VIEW.kind, BALANCE_VIEW.view, BALANCE_VIEW.title, BALANCE_VIEW.group, BALANCE_VIEW.label), ("lend-lease-balance", "default", "Lend-Lease Balance", "Economy", "Butterfly"));
    let unratioed = project(&BALANCE_VIEW.options([("ratio".to_owned(), OptionValue::Toggle(false))]).unwrap());
    assert_eq!(unratioed.spec.0.ratio, None, "the Ratio switch turns the column off");
}

#[test]
fn licences_count_each_licensing_pair_and_flow_from_licensor_to_licensee() {
    use crate::licences::{COL_LICENCES, DATASET, LICENCES};
    use crate::licences_view::LICENCES_VIEW;
    let campaign = campaign();
    let states = bake::testing::states(&campaign, Registration::Chain(&DATASET), &LICENCES.instance(LICENCES.defaults()));

    let h0 = at(&states, 0);
    let keys: Vec<&str> = h0.table.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["0>1", "0>2"], "a country licensing itself is left out");
    assert_eq!(cell(h0, "0>1", COL_LICENCES), &Cell::Value(Value::known(Fixed::from(2_i64))));
    assert_eq!(h0.population.unplaced, 1);
    assert!(h0.population.refused.as_ref().is_some_and(|why| why.as_str().contains("1 licences name a country the recording cannot link")));
    assert_eq!(cell(at(&states, MOVED), "1>2", COL_LICENCES), &Cell::Value(Value::known(Fixed::from(1_i64))));
    assert!(at(&states, LICENCES_GONE).missing.as_ref().is_some_and(|why| why.contains("Licences are not recorded")));

    let countries = baked_countries(&campaign);
    let Program::Stamped(views::Stamped::Flow(program)) = LICENCES_VIEW.program else { panic!("production-licences is a flow view") };
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(LICENCES_VIEW.beside(), &sides);
    let options = LICENCES_VIEW.options(Vec::new()).unwrap();
    let model = program(&options, h0, &h0.population, &beside, 0).unwrap();
    let edge = |from: &str, to: &str| {
        let r = model.edges.position(&widget_flow::edge_key(from, to)).unwrap_or_else(|| panic!("no edge {from}->{to}"));
        model.edges.cell(r, model.edges.column(flow_col::AMOUNT).unwrap()).value().cloned().unwrap()
    };
    assert_eq!(edge("l:0", "r:1"), Value::known(Fixed::from(2_i64)));
    assert_eq!(edge("l:0", "r:2"), Value::known(Fixed::from(1_i64)));
    let node = model.nodes.position(&RowKey::from("l:0")).unwrap();
    assert_eq!(model.nodes.cell(node, model.nodes.column(flow_col::NAME).unwrap()).text().and_then(TextValue::text).map(|t| t.as_str()), Some("Korr Republic"));
    let edges_with = |pairs: Vec<(String, OptionValue)>| {
        let chosen = program(&LICENCES_VIEW.options(pairs).unwrap(), h0, &h0.population, &beside, 0).unwrap();
        chosen.edges.rows().iter().map(|r| r.key.as_str().to_owned()).collect::<Vec<_>>()
    };
    let countries = |tags: &[&str]| ("countries".to_owned(), OptionValue::Countries(tags.iter().map(|t| Arc::from(*t)).collect()));
    let between = ("between".to_owned(), OptionValue::Choice(Arc::from("between")));
    assert_eq!(edges_with(vec![countries(&["MNN"])]), [widget_flow::edge_key("l:0", "r:1").as_str().to_owned()], "a chosen country shows its licences with anyone");
    assert_eq!(edges_with(vec![countries(&["KRR", "PQQ"]), between.clone()]), [widget_flow::edge_key("l:0", "r:2").as_str().to_owned()], "only licences between the chosen countries");
    assert!(edges_with(vec![countries(&["MNN"]), between]).is_empty(), "one chosen country has no licences between chosen countries");
    assert_eq!(edges_with(vec![("top".to_owned(), OptionValue::Count(Some(1)))]).len(), 2, "Countries shown folds the rest into others but reads every licence");
    let refused = at(&states, LICENCES_GONE);
    assert!(program(&options, refused, &refused.population, &beside, hour(LICENCES_GONE)).is_err());
    assert_eq!((LICENCES_VIEW.kind, LICENCES_VIEW.view, LICENCES_VIEW.title, LICENCES_VIEW.label), ("production-licences", "default", "Production Licences", "Flow"));
}

#[test]
fn resource_series_holds_each_countrys_net_balance_per_resource_and_names_resources_apart() {
    use crate::resource_names::{self, RESOURCE_NAMES};
    use crate::resource_series::{self, RESOURCE_SERIES};
    let campaign = campaign();
    let series = bake::testing::series(&campaign, Registration::Stream(&resource_series::DATASET), &RESOURCE_SERIES.instance(RESOURCE_SERIES.defaults()));
    assert_eq!(series.at(0, part_key(0, 1)), Held::Value(300_000));
    assert_eq!(series.at(0, part_key(0, 2)), Held::Value(-400_000));
    assert_eq!(series.at(0, part_key(1, 1)), Held::Value(400_000));
    assert_eq!(series.at(0, part_key(1, 2)), Held::Absent, "no row is absent, never zero");
    assert_eq!(series.keys(0).len(), 3, "the unlinked country's row is on no slot");
    assert_eq!(series.at(hour(MOVED), part_key(0, 1)), Held::Value(500_000));
    assert!(matches!(series.dark(hour(RESOURCES_GONE)), Some(Dark::Blind(why)) if why.contains("Resources are not known")));
    assert_eq!(series.at(hour(HANDOVER), part_key(1, 1)), Held::Value(400_000), "the slot's new holder reads the same country's rows");
    assert!(matches!(series.dark(21), Some(Dark::Gap(_))));
    assert_eq!(series.at(23, part_key(0, 1)), Held::Value(500_000));

    let names = bake::testing::states(&campaign, Registration::Chain(&resource_names::DATASET), &RESOURCE_NAMES.instance(RESOURCE_NAMES.defaults()));
    let h0 = at(&names, 0);
    assert_eq!(cell(h0, "r#1", "name"), &known("Zeqq Amber"));
    assert_eq!(cell(h0, "r#1", "art"), &Cell::Art(art::resource("zq_amber", 1, "zq_amber")));
    assert!(says(cell(h0, "r#3", "name"), "no recorded spelling"));
    assert!(at(&names, DEFINITIONS_GONE).missing.as_ref().is_some_and(|why| why.contains("Resource definitions are not known")));
}

#[test]
fn resources_over_time_draw_one_line_per_resource_of_the_chosen_country() {
    use crate::resource_names::{self, RESOURCE_NAMES};
    use crate::resource_time_view::{PROMPT, TIME_VIEW};
    let campaign = campaign();
    let names = bake::testing::states(&campaign, Registration::Chain(&resource_names::DATASET), &RESOURCE_NAMES.instance(RESOURCE_NAMES.defaults()));
    let countries = baked_countries(&campaign);
    TIME_VIEW.hosted().unwrap();
    let Program::TimeChart(stepping) = TIME_VIEW.program else { panic!("resource-balance/time is a line chart") };
    let mut source = series_source(crate::resource_series::ABSENT, 8, |hour| {
        let mut values = vec![(part_key(0, 1), Reading::Value(if hour >= 4 { 500_000 } else { 300_000 })), (part_key(0, 2), Reading::Value(-400_000)), (part_key(1, 1), Reading::Value(400_000))];
        if hour >= 6 {
            values.push((part_key(0, 3), Reading::Missing(Arc::from(crate::resource_series::NOT_RECORDED))));
        }
        values
    });
    let read = slice(&mut source, 8);
    let sides = [Side::Read(Arc::new(dataset::testing::holders_of(at(&countries, 0), 0))), Side::Read(Arc::new(at(&names, 0).clone()))];
    let beside = Beside::new(TIME_VIEW.beside(), &sides);
    assert_eq!(TIME_VIEW.unbound(&country(&TIME_VIEW, None)).map(|choose| choose.prompt), Some(PROMPT));
    let model = (stepping.project)(&country(&TIME_VIEW, Some("KRR")), &read, &beside, 8).unwrap();
    let keys: Vec<String> = model.keys().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(keys, ["part1", "part2", "part3"], "one line per resource of KRR's slot, none of MNN's");
    assert_eq!(line_name(&model, "part1").as_deref(), Some("Zeqq Amber"));
    assert_eq!(line_name(&model, "part2").as_deref(), Some("Zeqq Cobalt"));
    assert_eq!(line_value(&model, "part1", 8), Value::known(Fixed::new(500_000, 5).unwrap()));
    assert_eq!(line_value(&model, "part2", 8), Value::known(Fixed::new(-400_000, 5).unwrap()));
    assert!(matches!(line_value(&model, "part3", 8), Value::NotRecorded(_)), "a net not recorded stays missing");
    assert_eq!((TIME_VIEW.kind, TIME_VIEW.view, TIME_VIEW.title, TIME_VIEW.label), ("resource-balance", "time", "Resource Balance", "Over Time"));
}

#[test]
fn trade_and_aid_datasets_stored_bytes_and_version_pins() {
    let campaign = campaign();
    let pins: [(Registration, &str); 4] = [
        (Registration::Chain(&crate::lend_lease_balance::DATASET), "3907 bytes bcc82088b426f216204ea346800d57da359fc5dcbedd4c33108b636152898c25"),
        (Registration::Chain(&crate::licences::DATASET), "1713 bytes aa9a710a75f26a5f55d260eea2e7f38da36c0067dc349786f54530113d58b1eb"),
        (Registration::Stream(&crate::resource_series::DATASET), "2651 bytes 6ad26334507ff0ae62c18f348f0e585d3428e65cd58610cc89a050bccd94862f"),
        (Registration::Chain(&crate::resource_names::DATASET), "2170 bytes 65fc70fc0c381fdd1d38a3dd6d0620e42963d6ae6e2426c850c338548e25dd13"),
    ];
    for (registration, _) in pins {
        let descriptor = registration.descriptor();
        let instance = descriptor.instance(descriptor.defaults());
        bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
        println!("{}: {}", descriptor.name, bake::testing::stored_digest(&campaign, registration, &instance, &[8, 17]));
    }
    for (registration, pin) in pins {
        let descriptor = registration.descriptor();
        bake::testing::assert_pin(&campaign, registration, &descriptor.instance(descriptor.defaults()), &[8, 17], 1, pin);
    }
}

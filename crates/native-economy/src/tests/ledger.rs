use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Registration, State};
use replay_data::rows::{MarketEventRow, TableId};
use timeline::Span;
use views::{Beside, Side};
use widget_core::model::{Cell, RowKey};
use widget_core::{Bound, Fixed, Value};

use super::requests::terms;
use super::*;
use crate::ledger::{self, DATASET, LEDGER};
use crate::ledger_view::{LEDGER_VIEW, ledger_table};

const SALE: u64 = 0x30;
const WANT: u64 = 0x31;

fn event(id: u64, hour: i32, agreement: u64, country: u32, receiver: u32, kind: u8) -> MarketEventRow {
    MarketEventRow { id, occurrence: id, hour, agreement, country, receiver, kind, ..MarketEventRow::default() }
}

fn events(hour: u32) -> Vec<MarketEventRow> {
    let h = i32::try_from(hour).unwrap();
    let sale = |id, kind| event(id, h, SALE, KRR, MNN, kind);
    match hour {
        1 => vec![event(1, h, WANT, MNN, 0, 10)],
        2 => vec![sale(2, 11)],
        4 => vec![MarketEventRow { variant: SUFFIXED, amount_raw: 100_000, ..sale(3, 20) }],
        5 => vec![MarketEventRow { amount_raw: 250_000, ..sale(4, 21) }],
        6 => vec![MarketEventRow { variant: SUFFIXED, amount_raw: 200_000, total_raw: 300_000, flags: 0x80, ..sale(5, 20) }],
        7 => vec![MarketEventRow { variant: SUFFIXED, mode: 20, ordinal: 2, ..sale(6, 34) }],
        8 => vec![MarketEventRow { flags: 1, ..sale(7, 12) }, MarketEventRow { variant: SUFFIXED, amount_raw: 50_000, ..sale(8, 20) }],
        13 => vec![MarketEventRow { variant: OWN_NAME, amount_raw: 70_000, ..sale(9, 20) }],
        _ => Vec::new(),
    }
}

fn campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(0));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(0));
        snapshot(synthetic, TableId::MarketContractTerms, &[terms(KRR, SALE, 1, MNN, &[(SUFFIXED, 500_000)], &[])]);
        snapshot(synthetic, TableId::MarketEvents, &events(hour));
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 9), (0, 12, 19)], span: Span::new(0, 19).unwrap(), witnessed: Default::default() }
}

fn instance() -> dataset::Instance {
    LEDGER.instance(LEDGER.defaults())
}

fn all() -> Ask {
    Ask { offset: 0, limit: 10, filter: None }
}

fn amount(raw: i64) -> Value {
    Value::known(Fixed::from_i64(raw, 5).unwrap())
}

fn named(cell: &Cell) -> Option<&str> {
    match cell {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }
}

fn value(cell: &Cell) -> &Value {
    match cell {
        Cell::Value(value) => value,
        other => panic!("not a value: {other:?}"),
    }
}

#[test]
fn the_market_ledger_logs_each_contract_once_with_its_dated_events_amended_through_its_life() {
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DATASET), &instance());

    let early = baked.page(4, all());
    assert_eq!(early.total, 2, "the request and the contract are each one occurrence");
    let sale = &early.rows[0].occurrence;
    assert_eq!((sale.born, early.rows[1].occurrence.born), (2, 1), "newest first");
    assert_eq!(sale.cells[ledger::SELLER], Cell::Int(0), "the seller by holder slot");
    assert_eq!(sale.cells[ledger::BUYER], Cell::Int(1));
    assert_eq!(value(&sale.cells[ledger::DELIVERED]), &amount(100_000), "the delivery witnessed by hour 4");
    assert_eq!(value(&sale.cells[ledger::CONTRACTED]), &amount(500_000), "from the terms at its start");
    assert_eq!(named(&sale.cells[ledger::STATUS]), Some(ledger::CONTRACT_STARTED));
    assert_eq!(sale.children.len(), 2, "started and one delivery by hour 4");
    assert_eq!(named(&sale.cells[ledger::EQUIPMENT]), Some("Korr pattern rifle Mk 2"), "named through the recording's designs");

    let ended = baked.page(9, all());
    let sale = &ended.rows[0].occurrence;
    assert_eq!(sale.children.len(), 7, "every event a child: start, three deliveries, a payment, a refusal and the end");
    assert_eq!(named(&sale.cells[ledger::STATUS]), Some(ledger::CONTRACT_ENDED));
    assert_eq!(value(&sale.cells[ledger::PAID]), &amount(250_000));
    match value(&sale.cells[ledger::DELIVERED]) {
        Value::Partial { value, bound: Bound::AtLeast, reason } => {
            assert_eq!(*value, Fixed::from_i64(350_000, 5).unwrap(), "the certified total plus the delivery read after it, the end's late delivery included");
            assert!(reason.as_str().contains("cumulative baseline uncertified"), "a refused delivery makes the total a lower bound naming why: {reason:?}");
        }
        other => panic!("a refused delivery leaves a lower bound, got {other:?}"),
    }
    assert_eq!(ended.rows[1].occurrence.born, 1, "the request keeps its place");

    let gap = baked.page(11, all());
    assert_eq!(gap.gaps.len(), 1, "the hours no session recorded are one placed gap");
    assert_eq!((gap.gaps[0].first, gap.gaps[0].last), (10, 11));
    assert!(gap.bounded, "the count is a lower bound once events went unrecorded");
    let request = &gap.rows[1].occurrence;
    assert_eq!(named(&request.cells[ledger::STATUS]), Some(ledger::REQUEST_POSTED), "a request open when its session ended keeps what it last was, beside the placed gap");

    let later = baked.page(13, all());
    assert_eq!(later.total, 3, "a delivery in the next session begins its contract again");
    let again = &later.rows[0].occurrence;
    assert!(matches!(value(&again.cells[ledger::DELIVERED]), Value::Partial { reason, .. } if reason.as_str() == ledger::START_UNSEEN), "and says it began before its first recorded event");

    let mut filtered = |slot| baked.page(9, Ask { filter: Some(Filter { column: ledger::COUNTRY as u8, value: slot }), ..all() }).total;
    assert_eq!((filtered(0), filtered(1), filtered(2)), (1, 2, 0), "the filter matches either party: the seller of one, a party to both, a party to none");

    let window = baked.page(9, Ask { offset: 1, limit: 1, filter: None });
    assert_eq!((window.total, window.rows.len(), window.rows[0].occurrence.born), (2, 1, 1), "a window below the newest row");
}

fn labels(campaign: &Campaign, hour: i32) -> State {
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    bake::testing::states(campaign, Registration::Chain(&dataset::countries::DATASET), &countries)[&hour].clone()
}

fn table(page: &Page, labels: State, country: Option<&str>) -> widget_table::TableModel {
    let sides = [Side::Read(std::sync::Arc::new(labels))];
    let beside = Beside::new(LEDGER_VIEW.beside(), &sides);
    let given = country.map(|c| ("country".to_owned(), views::OptionValue::Country(Some(c.into())))).into_iter();
    let options = LEDGER_VIEW.options(given).unwrap();
    (*ledger_table(&options, page, &beside, page.hour).unwrap()).clone()
}

#[test]
fn the_market_ledger_view_lists_contracts_newest_first_with_parties_children_gaps_and_a_count() {
    assert_eq!(LEDGER_VIEW.hosted(), Ok(()));
    let campaign = campaign();
    let mut baked = bake::testing::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(11, all());
    let model = table(&page, labels(&campaign, 9), None);
    let sale = model.rows().position(&RowKey::from("2-1")).expect("the contract's row, keyed by its birth hour and id");
    let request = model.rows().position(&RowKey::from("1-0")).expect("the request's row");
    assert_eq!(model.rows().position(&RowKey::from("2-1/0")).map(|_| ()), Some(()), "its events are child rows");
    let parties = model.column("parties").unwrap();
    let text = widget_table::exact_text(&model, sale, parties);
    assert!(text.contains("Korr Republic") && text.contains("Menn Directorate"), "both parties named through world.countries: {text}");
    assert_eq!(model.spec().gaps.len(), 1, "the gap is placed");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n.starts_with("At least 2 contracts")), "the count says it is a lower bound: {:?}", model.spec().end_note);
    let _ = request;

    let filtered = baked.page(11, Ask { filter: Some(Filter { column: ledger::COUNTRY as u8, value: 0 }), ..all() });
    let model = table(&filtered, labels(&campaign, 9), Some("KRR#0"));
    assert!(model.rows().position(&RowKey::from("1-0")).is_none(), "the request has no part of the chosen country");
    assert_eq!(views::log::country(&LEDGER, "country", &LEDGER_VIEW.options([("country".to_owned(), views::OptionValue::Country(Some("KRR#0".into())))]).unwrap(), "country"), Some(Filter { column: ledger::COUNTRY as u8, value: 0 }), "the view's country option is the store's filter");
}

#[test]
fn economy_market_ledger_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let registration = Registration::Stream(&DATASET);
    bake::testing::check_dataset(&campaign, registration, &instance(), &[5, 12]).unwrap();
    bake::carried::check_dataset(&campaign, registration, &instance(), &[5, 12]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance(), &[5, 12], 1, "4390 bytes f781d144fc5f78ec520e3c2c007728bd6f68c785b169aaf069dad31da34ac0d6");
}

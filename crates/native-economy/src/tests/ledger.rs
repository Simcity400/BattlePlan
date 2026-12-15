use dataset::log::Filter;
use dataset::log_read::{Ask, Page};
use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Registration, State};
use replay_data::rows::{MarketEventRow, TableId};
use timeline::Span;
use views::{Beside, Side};
use widget_data::model::{Cell, RowKey};
use widget_data::{Bound, Fixed, Value};

use super::requests::terms;
use super::*;
use crate::ledger::{self, DATASET, LEDGER};
use crate::ledger_view::{LEDGER_VIEW, ledger_table};

const SALE: u64 = 0x30;
const WANT: u64 = 0x31;
const LATE: u64 = 0x32;

fn event(id: u64, hour: i32, agreement: u64, country: u32, receiver: u32, kind: u8) -> MarketEventRow {
    MarketEventRow { id, occurrence: id, hour, agreement, country, receiver, kind, ..MarketEventRow::default() }
}

fn events(hour: u32) -> Vec<MarketEventRow> {
    let h = i32::try_from(hour).unwrap();
    let sale = |id, kind| event(id, h, SALE, KRR, MNN, kind);
    match hour {
        1 => vec![event(1, h, WANT, MNN, 0, 10)],
        2 => vec![sale(2, 11)],
        3 => vec![event(10, h, LATE, KRR, 0, 11)],
        4 => vec![MarketEventRow { variant: SUFFIXED, amount_raw: 100_000, ..sale(3, 20) }],
        5 => vec![MarketEventRow { amount_raw: 250_000, ..sale(4, 21) }],
        6 => vec![
            MarketEventRow { variant: SUFFIXED, amount_raw: 200_000, total_raw: 300_000, flags: 0x80, ..sale(5, 20) },
            MarketEventRow { variant: SUFFIXED, amount_raw: 40_000, ..event(11, h, LATE, KRR, MNN, 20) },
        ],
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
        let live = (2..8).contains(&hour) || hour >= 12;
        snapshot(synthetic, TableId::MarketContractTerms, &if live { vec![terms(KRR, SALE, 1, MNN, &[(SUFFIXED, 500_000)], &[])] } else { Vec::new() });
        snapshot(synthetic, TableId::MarketEvents, &events(hour));
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 9), (0, 12, 19)], span: Span::new(0, 19).unwrap(), witnessed: Default::default() }
}

fn instance() -> dataset::Instance {
    LEDGER.instance(LEDGER.defaults())
}

fn all() -> Ask {
    Ask { offset: 0, limit: 10, filter: None, sift: Default::default() }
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
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());

    let early = baked.page(4, all());
    assert_eq!(early.total, 3, "the request and both contracts are each one occurrence");
    let sale = &early.rows[1].occurrence;
    assert_eq!((early.rows[0].occurrence.born, sale.born, early.rows[2].occurrence.born), (3, 2, 1), "newest first");
    assert_eq!(sale.cells[ledger::SELLER], Cell::Int(0), "the seller by holder slot");
    assert_eq!(sale.cells[ledger::BUYER], Cell::Int(1));
    assert_eq!(value(&sale.cells[ledger::DELIVERED]), &amount(100_000), "the delivery witnessed by hour 4");
    assert_eq!(value(&sale.cells[ledger::CONTRACTED]), &amount(500_000), "from the terms at its start");
    assert_eq!(named(&sale.cells[ledger::STATUS]), Some(ledger::CONTRACT_STARTED));
    assert_eq!(sale.children.len(), 2, "started and one delivery by hour 4");
    assert_eq!(named(&sale.cells[ledger::EQUIPMENT]), Some("Korr pattern rifle Mk 2"), "named through the recording's designs");

    let ended = baked.page(9, all());
    let sale = &ended.rows[1].occurrence;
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
    assert_eq!(ended.rows[2].occurrence.born, 1, "the request keeps its place");

    let gap = baked.page(11, all());
    assert_eq!(gap.gaps.len(), 1, "the hours no session recorded are one placed gap");
    assert_eq!((gap.gaps[0].first, gap.gaps[0].last), (10, 11));
    assert!(gap.bounded, "the count is a lower bound once events went unrecorded");
    let request = &gap.rows[2].occurrence;
    assert_eq!(named(&request.cells[ledger::STATUS]), Some(ledger::REQUEST_POSTED), "a request open when its session ended keeps what it last was, beside the placed gap");

    let later = baked.page(13, all());
    assert_eq!(later.total, 4, "a delivery in the next session begins its contract again");
    let again = &later.rows[0].occurrence;
    assert!(matches!(value(&again.cells[ledger::DELIVERED]), Value::Partial { reason, .. } if reason.as_str() == ledger::START_UNSEEN), "and says it began before its first recorded event");
    assert_eq!(named(&again.cells[ledger::EQUIPMENT]), Some("Korr pattern rifle Mk 2 +1"), "a contract of two designs names the first and counts the other, as its totals cover both");

    let before_buyer = baked.page(5, Ask { filter: Some(Filter::one(ledger::COUNTRY as u8, 1)), ..all() });
    assert_eq!(before_buyer.total, 2, "before hour 6, the contract whose buyer is not yet known is not in a buyer filter");
    assert_eq!(before_buyer.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>(), vec![2, 1]);
    let after_buyer = baked.page(6, Ask { filter: Some(Filter::one(ledger::COUNTRY as u8, 1)), ..all() });
    assert_eq!(after_buyer.total, 3, "from hour 6, when its buyer is learned, the buyer filter includes the contract once at its birth place");
    assert_eq!(after_buyer.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>(), vec![3, 2, 1]);

    let mut filtered = |slot| baked.page(9, Ask { filter: Some(Filter::one(ledger::COUNTRY as u8, slot)), ..all() }).total;
    assert_eq!((filtered(0), filtered(1), filtered(2)), (2, 3, 0), "the filter matches either party from the hour each is known");

    let union = baked.page(9, Ask { filter: Some(Filter::new(ledger::COUNTRY as u8, [0, 1])), ..all() });
    assert_eq!(union.total, 3, "filtering on both seller and buyer counts each shared contract once");
    assert_eq!(union.rows.iter().map(|r| r.occurrence.born).collect::<Vec<_>>(), vec![3, 2, 1]);

    let window = baked.page(9, Ask { offset: 2, limit: 1, filter: None, sift: Default::default() });
    assert_eq!((window.total, window.rows.len(), window.rows[0].occurrence.born), (3, 1, 1), "a window below the newest row");
}

fn labels(campaign: &Campaign, hour: i32) -> State {
    let countries = dataset::countries::COUNTRIES.instance(dataset::countries::COUNTRIES.defaults());
    dataset_fixtures::states(campaign, Registration::Chain(&dataset::countries::DATASET), &countries)[&hour].clone()
}

fn table(page: &Page, labels: State, countries: &[&str]) -> widget_models::table::TableModel {
    let sides = [Side::Read(std::sync::Arc::new(labels))];
    let beside = Beside::new(LEDGER_VIEW.beside(), &sides);
    let given = (!countries.is_empty()).then(|| ("countries".to_owned(), views::OptionValue::Countries(countries.iter().map(|&c| c.into()).collect()))).into_iter();
    let options = LEDGER_VIEW.options(given).unwrap();
    (*ledger_table(&options, page, &beside, page.hour).unwrap()).clone()
}

#[test]
fn the_market_ledger_view_lists_contracts_newest_first_with_parties_children_gaps_and_a_count() {
    assert_eq!(LEDGER_VIEW.hosted(), Ok(()));
    assert!(LEDGER_VIEW.options.contains(&views::common::COUNTRIES), "the market ledger uses the standard multi-country option");
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(11, all());
    let model = table(&page, labels(&campaign, 9), &[]);
    let sale = model.rows().position(&RowKey::from("2-1")).expect("the contract's row, keyed by its birth hour and id");
    let request = model.rows().position(&RowKey::from("1-0")).expect("the request's row");
    assert_eq!(model.rows().position(&RowKey::from("2-1/0")).map(|_| ()), Some(()), "its events are child rows");
    let parties = model.column("parties").unwrap();
    let text = widget_models::table::exact_text(&model, sale, parties);
    assert!(text.contains("Korr Republic") && text.contains("Menn Directorate"), "both parties named through world.countries: {text}");
    assert_eq!(model.spec().gaps.len(), 1, "the gap is placed");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "3 Contracts"), "the count is plain: {:?}", model.spec().end_note);
    assert!(["date", "equipment", "status"].iter().all(|c| !model.look(model.column(c).unwrap()).hideable), "a compact ledger keeps what each contract trades and where it stands beside its date");
    let _ = request;

    let mut accepted = page;
    let contract = accepted.rows.iter().map(|row| &row.occurrence).find(|o| (o.born, o.id) == (2, 1)).expect("the contract").clone();
    let mut want = contract.clone();
    want.id = 9;
    want.children.clear();
    want.cells[ledger::DATE] = Cell::Int(i64::from(contract.born) - 1);
    want.cells[ledger::EQUIPMENT] = Cell::Text(widget_data::TextValue::NotRecorded(dataset::rows::reason("terms unread")));
    want.cells[ledger::ART] = Cell::Empty;
    want.cells[ledger::CONTRACTED] = Cell::Value(Value::NotRecorded(dataset::rows::reason("terms unread")));
    want.cells[ledger::STATUS] = Cell::Text(widget_data::TextValue::Known(widget_data::Text::new(ledger::REQUEST_ENDED).unwrap()));
    accepted.rows.push(dataset::log_read::Row { position: 99, occurrence: want });
    let sold = accepted.rows.iter_mut().map(|row| &mut row.occurrence).find(|o| (o.born, o.id) == (2, 1)).expect("the contract");
    sold.cells[ledger::PAID] = Cell::Value(Value::Partial { value: Fixed::from_i64(250_000, 5).unwrap(), reason: dataset::rows::reason(ledger::START_UNSEEN), bound: Bound::AtLeast });
    let model = table(&accepted, labels(&campaign, 9), &[]);
    let paid = model.column("paid").unwrap();
    assert_eq!(model.rows().cell(model.rows().position(&RowKey::from("2-1")).unwrap(), paid).value(), Some(&amount(250_000)), "a payment total read in part shows as recorded, with no lower-bound mark");
    let equipment = model.column("equipment").unwrap();
    let shown = |key: &str| widget_models::table::exact_text(&model, model.rows().position(&RowKey::from(key)).unwrap(), equipment);
    assert_eq!(shown("2-9"), shown("2-1"), "a request accepted the hour it was posted, its terms unread, shows the equipment of the contract born beside it, though it is dated the hour before");
    let mut named_late = accepted.clone();
    let held = named_late.rows.iter_mut().map(|row| &mut row.occurrence).find(|o| (o.born, o.id) == (2, 1)).expect("the contract");
    held.cells[ledger::DATE] = Cell::Int(2);
    held.born = 3;
    let model = table(&named_late, labels(&campaign, 9), &[]);
    let shown = |key: &str| widget_models::table::exact_text(&model, model.rows().position(&RowKey::from(key)).unwrap(), equipment);
    assert_eq!(shown("2-9"), shown("3-1"), "a contract started while designs were unavailable is born the next hour, when it is named, and the request it accepted still shows its equipment");

    let filtered = baked.page(11, Ask { filter: Some(Filter::one(ledger::COUNTRY as u8, 0)), ..all() });
    let model = table(&filtered, labels(&campaign, 9), &["KRR#0"]);
    assert!(model.rows().position(&RowKey::from("1-0")).is_none(), "the request has no part of the chosen country");
    assert!(model.rows().position(&RowKey::from("3-2")).is_some(), "the contract whose seller is Korr appears");
    let paid_col = model.column("paid").unwrap();
    let sale_seller = model.rows().position(&RowKey::from("2-1")).unwrap();
    assert_eq!(model.rows().cell(sale_seller, paid_col).value(), Some(&amount(250_000)), "paid is positive when the chosen country sold");

    let buyer_only = baked.page(11, Ask { filter: Some(Filter::one(ledger::COUNTRY as u8, 1)), ..all() });
    let buyer_model = table(&buyer_only, labels(&campaign, 9), &["MNN#1"]);
    let sale_buyer = buyer_model.rows().position(&RowKey::from("2-1")).unwrap();
    assert_eq!(buyer_model.rows().cell(sale_buyer, paid_col).value(), Some(&amount(-250_000)), "paid is negative when the chosen country bought");

    let multi = baked.page(11, Ask { filter: Some(Filter::new(ledger::COUNTRY as u8, [0, 1])), ..all() });
    let model = table(&multi, labels(&campaign, 9), &["KRR#0", "MNN#1"]);
    assert!(model.rows().position(&RowKey::from("1-0")).is_some() && model.rows().position(&RowKey::from("2-1")).is_some() && model.rows().position(&RowKey::from("3-2")).is_some(), "selecting both countries shows every matching contract once");
    let sale_both = model.rows().position(&RowKey::from("2-1")).unwrap();
    assert_eq!(model.rows().cell(sale_both, paid_col).value(), Some(&amount(250_000)), "paid stays positive when both seller and buyer are in the chosen set");
    assert_eq!(
        views::log::countries(&LEDGER, "country", &LEDGER_VIEW.options([("countries".to_owned(), views::OptionValue::Countries(vec!["KRR#0".into(), "MNN#1".into()]))]).unwrap(), "countries"),
        Some(Filter::new(ledger::COUNTRY as u8, [0, 1])),
        "the view's countries option is the store's multi-value filter"
    );
}

#[test]
fn economy_market_ledger_holds_the_bakes_property_and_its_pin() {
    let campaign = campaign();
    let registration = Registration::Stream(&DATASET);
    dataset_fixtures::shapes::property(&campaign, registration, &instance(), 16).unwrap();
}

fn opened_before_the_session() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(0));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(0));
        let mut live = vec![terms(MNN, WANT, 0, 0, &[(SUFFIXED, 200_000)], &[])];
        if hour < 3 {
            live.push(terms(KRR, SALE, 1, MNN, &[(SUFFIXED, 500_000)], &[]));
        }
        snapshot(synthetic, TableId::MarketContractTerms, &live);
        let h = i32::try_from(hour).unwrap();
        let sale = |id, kind| event(id, h, SALE, KRR, MNN, kind);
        let events = if hour == 3 { vec![MarketEventRow { amount_raw: 250_000, ..sale(1, 21) }, MarketEventRow { flags: 1, ..sale(2, 12) }] } else { Vec::new() };
        snapshot(synthetic, TableId::MarketEvents, &events);
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 5)], span: Span::new(0, 5).unwrap(), witnessed: Default::default() }
}

#[test]
fn a_contract_or_request_open_when_the_session_starts_is_read_whole_from_its_terms_at_the_first_hour() {
    let campaign = opened_before_the_session();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(5, all());
    assert_eq!(page.total, 2, "the open contract and the open request are each one occurrence");
    let sale = page.rows.iter().map(|row| &row.occurrence).find(|o| named(&o.cells[ledger::STATUS]) == Some(ledger::CONTRACT_ENDED)).expect("the contract");
    assert_eq!(sale.born, 0, "the contract is read at the session's first hour, before its first event");
    assert_eq!(value(&sale.cells[ledger::CONTRACTED]), &amount(500_000), "its terms were read while it ran, though they were gone by its last payment");
    assert_eq!(named(&sale.cells[ledger::EQUIPMENT]), Some("Korr pattern rifle Mk 2"));
    assert_eq!(sale.cells[ledger::BUYER], Cell::Int(1), "the buyer from its terms");
    assert!(matches!(value(&sale.cells[ledger::PAID]), Value::Partial { reason, .. } if reason.as_str() == ledger::START_UNSEEN), "payments before the session are not counted, and it says so");
    let want = page.rows.iter().map(|row| &row.occurrence).find(|o| named(&o.cells[ledger::STATUS]) == Some(ledger::REQUEST_POSTED)).expect("the request no event touched");
    assert_eq!(value(&want.cells[ledger::CONTRACTED]), &amount(200_000));
    assert_eq!(named(&want.cells[ledger::EQUIPMENT]), Some("Korr pattern rifle Mk 2"));
}

#[test]
fn a_contract_first_seen_while_designs_are_unavailable_is_named_at_the_next_complete_hour() {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(0));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        if hour == 1 {
            dataset::testing::unavailable::<replay_data::rows::VariantDefinitionRow>(synthetic, TableId::VariantDefinitions);
        } else {
            snapshot(synthetic, TableId::VariantDefinitions, &variants(0));
        }
        let live = if hour >= 1 { vec![terms(KRR, SALE, 1, MNN, &[(SUFFIXED, 500_000)], &[])] } else { Vec::new() };
        snapshot(synthetic, TableId::MarketContractTerms, &live);
        let h = i32::try_from(hour).unwrap();
        let events = if hour == 1 { vec![event(1, h, SALE, KRR, MNN, 11)] } else { Vec::new() };
        snapshot(synthetic, TableId::MarketEvents, &events);
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 4)], span: Span::new(0, 4).unwrap(), witnessed: Default::default() };
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(3, all());
    let sale = page.rows.iter().map(|row| &row.occurrence).find(|o| named(&o.cells[ledger::STATUS]) == Some(ledger::CONTRACT_STARTED)).expect("the contract");
    assert_eq!(named(&sale.cells[ledger::EQUIPMENT]), Some("Korr pattern rifle Mk 2"), "designs unavailable the hour the contract began are read again the next hour, never left unnamed: {:?}", sale.cells[ledger::EQUIPMENT]);
}

fn withdrawn_within_the_hour(copied: bool) -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(0));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(0));
        snapshot::<replay_data::rows::MarketContractTermsRow>(synthetic, TableId::MarketContractTerms, &[]);
        let h = i32::try_from(hour).unwrap();
        let want = |id, kind| event(id, h, WANT, MNN, 0, kind);
        let mut events = Vec::new();
        if hour == 2 {
            events.push(want(1, 10));
            if copied {
                events.push(MarketEventRow { variant: SUFFIXED, amount_raw: 200_000, ordinal: 0, ..want(2, 35) });
                events.push(MarketEventRow { variant: OWN_NAME, amount_raw: 50_000, ordinal: 1, ..want(3, 35) });
            }
            events.push(want(4, 12));
        }
        snapshot(synthetic, TableId::MarketEvents, &events);
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 3)], span: Span::new(0, 3).unwrap(), witnessed: Default::default() }
}

#[test]
fn a_request_withdrawn_between_two_reads_takes_its_terms_from_the_copy_made_as_it_ended() {
    let mut baked = dataset_fixtures::log(&withdrawn_within_the_hour(true), Registration::Stream(&DATASET), &instance());
    let page = baked.page(3, all());
    assert_eq!(page.total, 1);
    let want = &page.rows[0].occurrence;
    assert_eq!(named(&want.cells[ledger::STATUS]), Some(ledger::REQUEST_ENDED));
    assert_eq!(value(&want.cells[ledger::CONTRACTED]), &amount(250_000), "both items of the terms copied as it ended");
    assert_eq!(named(&want.cells[ledger::EQUIPMENT]), Some("Korr pattern rifle Mk 2 +1"), "named from its terms, the first and the count of the rest");
    let mut old = dataset_fixtures::log(&withdrawn_within_the_hour(false), Registration::Stream(&DATASET), &instance());
    let page = old.page(3, all());
    assert!(matches!(value(&page.rows[0].occurrence.cells[ledger::CONTRACTED]), Value::NotRecorded(why) if why.as_str() == ledger::NO_TERMS), "a recording made before the copy keeps saying its terms were not recorded");
}

#[test]
fn a_contract_open_at_a_load_goes_on_in_its_own_occurrence_when_the_loaded_game_keeps_its_id() {
    let recording = dataset::testing::recording_runs(&[(0, 4), (4, 4)], |synthetic, run, ordinal| {
        let hour = ordinal + if run == 0 { 0 } else { 4 };
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(0));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(0));
        let sale_terms = terms(KRR, SALE, 1, MNN, &[(SUFFIXED, 500_000)], &[]);
        let live = match hour {
            0 => vec![terms(MNN, WANT, 0, 0, &[(SUFFIXED, 200_000)], &[])],
            1..=3 => vec![sale_terms, terms(MNN, WANT, 0, 0, &[(SUFFIXED, 200_000)], &[])],
            4 | 5 => vec![sale_terms],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::MarketContractTerms, &live);
        let h = i32::try_from(hour).unwrap();
        let sale = |id, kind| event(id, h, SALE, KRR, MNN, kind);
        let events = match hour {
            1 => vec![sale(1, 11)],
            2 => vec![MarketEventRow { variant: SUFFIXED, amount_raw: 100_000, ..sale(2, 20) }],
            5 => vec![MarketEventRow { variant: SUFFIXED, amount_raw: 50_000, ..sale(3, 20) }],
            6 => vec![MarketEventRow { flags: 1, ..sale(4, 12) }],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::MarketEvents, &events);
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 3), (1, 4, 7)], span: Span::new(0, 7).unwrap(), witnessed: Default::default() };
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(7, all());
    let rows: Vec<_> = page.rows.iter().map(|r| (r.occurrence.born, r.occurrence.cells[ledger::STATUS].clone())).collect();
    assert_eq!(page.total, 2, "the contract the loaded game keeps under the same id is not logged again: {rows:?}");
    let sale = page.rows.iter().map(|row| &row.occurrence).find(|o| named(&o.cells[ledger::STATUS]) == Some(ledger::CONTRACT_ENDED)).expect("the contract ended in its own occurrence");
    assert_eq!(sale.born, 1, "the contract started before the load goes on in its own occurrence: {rows:?}");
    assert_eq!(value(&sale.cells[ledger::DELIVERED]), &amount(150_000), "the deliveries on both sides of the load, none counted twice");
    let want = page.rows.iter().map(|row| &row.occurrence).find(|o| o.born == 0 && o.id != sale.id).expect("the request");
    let unseen = format!("Ended while the game was paused on {}", widget_data::date::format_day(4));
    assert!(
        matches!(&want.cells[ledger::STATUS], Cell::Text(widget_data::TextValue::NotRecorded(why)) if why.as_str() == unseen),
        "the request the loaded game no longer holds ended unseen at the load, and says so: {:?}",
        want.cells[ledger::STATUS]
    );
}

#[test]
fn a_session_that_read_its_parents_last_hour_again_takes_up_the_parents_events_of_that_hour() {
    let recording = dataset::testing::recording_runs(&[(0, 5), (4, 4)], |synthetic, run, ordinal| {
        let hour = ordinal + if run == 0 { 0 } else { 4 };
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(0));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(0));
        snapshot(synthetic, TableId::MarketContractTerms, &if hour >= 1 { vec![terms(KRR, SALE, 1, MNN, &[(SUFFIXED, 500_000)], &[])] } else { Vec::new() });
        let h = i32::try_from(hour).unwrap();
        let sale = |id, kind| event(id, h, SALE, KRR, MNN, kind);
        if run == 1 && hour == 4 {
            synthetic.unavailable_unwritten(&[TableId::MarketEvents], b"event ledger first/branch/recovery interval is partial").expect("the partial interval is written");
            return;
        }
        let events = match hour {
            1 => vec![sale(1, 11)],
            4 => vec![MarketEventRow { variant: SUFFIXED, amount_raw: 100_000, ..sale(2, 20) }],
            5 => vec![MarketEventRow { variant: SUFFIXED, amount_raw: 50_000, ..sale(3, 20) }],
            _ => Vec::new(),
        };
        snapshot(synthetic, TableId::MarketEvents, &events);
    });
    let campaign = Campaign { facts: facts(), recording, stretches: vec![(0, 0, 4), (1, 5, 7)], span: Span::new(0, 7).unwrap(), witnessed: Default::default() };
    let mut baked = dataset_fixtures::log_across_a_reread(&campaign, Registration::Stream(&DATASET), &instance(), (0, 0), (1, 4, 7));
    let page = baked.page(7, all());
    assert!(page.gaps.is_empty(), "the hour the session read again is no gap: {:?}", page.gaps);
    assert_eq!(page.total, 1, "the contract goes on in its own occurrence");
    let sale = &page.rows[0].occurrence;
    let paused = format!("Deliveries and payments may be missed while the game was paused on {}", widget_data::date::format_day(4));
    assert!(
        matches!(value(&sale.cells[ledger::DELIVERED]), Value::Partial { value, bound: Bound::AtLeast, reason } if *value == Fixed::from_i64(150_000, 5).unwrap() && reason.as_str() == paused),
        "the parent's delivery in the hour of the load and the session's after it, each once, bounded only by what was done while paused there: {:?}",
        sale.cells[ledger::DELIVERED]
    );
    assert_eq!(named(&sale.cells[ledger::STATUS]), Some(ledger::CONTRACT_STARTED));
}

#[test]
fn equipment_the_recording_does_not_name_takes_a_named_fallback_never_a_dash() {
    let mut cells = vec![Cell::Empty; ledger::ART.max(ledger::EQUIPMENT) + 1];
    cells[ledger::EQUIPMENT] = Cell::Text(widget_data::TextValue::NotRecorded(widget_data::Reason::new("The equipment was not recorded").unwrap()));
    let who = crate::ledger_view::equipment_who(&cells);
    assert!(matches!(&who.name, widget_data::TextValue::Partial { text, .. } if text.as_str() == widget_data::missing::NAME_NOT_RECORDED), "a row's card is titled by the named state, not a dash or an invented name: {:?}", who.name);
}

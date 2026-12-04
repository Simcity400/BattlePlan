use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Registration, art};
use replay_data::rows::{MarketContractTermsRow, PurchaseContractRow, TableId};
use timeline::Span;
use views::{Beside, Program};
use widget_core::model::{Cell, RowKey};
use widget_core::{Direction, Value};

use super::requests::{terms, terms_key};
use super::*;
use crate::contracts::{CONTRACTS, DATASET, NO_PRICE, NO_PURCHASE};
use crate::contracts_view::CONTRACTS_VIEW;

const TERMS_GONE: u32 = 10;
const PURCHASES_GONE: u32 = 12;
const PAID: u32 = 5;

fn contract(country: u32, id: u64, buyer: u32, equipment: &[(u64, i64)], prices: &[(u64, i64)]) -> MarketContractTermsRow {
    MarketContractTermsRow { prices: pool(prices), ..terms(country, id, 1, buyer, equipment, &[]) }
}

fn purchase(id: u64, seller: u32, buyer: u32, convoys: (i32, i32), collected_raw: i64, completed_deliveries: i32) -> PurchaseContractRow {
    PurchaseContractRow { id, seller, buyer, convoys_assigned: convoys.0, convoys_total: convoys.1, collected_raw, completed_deliveries, ..Default::default() }
}

fn campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(hour));
        if hour != TERMS_GONE {
            let rows = vec![
                contract(KRR, 0x20, MNN, &[(SUFFIXED, 900_000)], &[(SUFFIXED, 1_250_000)]),
                contract(MNN, 0x21, PQQ, &[(OWN_NAME, 100_000)], &[]),
                contract(KRR, 0x22, PQQ, &[(ORIGIN, 100_000)], &[(ORIGIN, 500_000)]),
                terms(KRR, 0x23, 0, PQQ, &[(ORIGIN, 100_000)], &[]),
            ];
            snapshot(synthetic, TableId::MarketContractTerms, &rows);
        }
        if hour != PURCHASES_GONE {
            let paid = if hour >= PAID { (450_000, 3) } else { (250_000, 2) };
            let rows = vec![purchase(0x20, KRR, MNN, (3, 5), paid.0, paid.1), purchase(0x21, MNN, PQQ, (0, 2), 0, 0), purchase(0x22, KRR, MNN, (1, 1), 100_000, 1)];
            snapshot(synthetic, TableId::PurchaseContracts, &rows);
        }
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

#[test]
fn market_contracts_list_each_contract_with_its_agreed_price_and_purchase_progress() {
    let states = states(&campaign(), &DATASET);
    let h0 = at(&states, 0);
    assert_eq!((h0.missing.as_deref(), h0.population.refused.as_ref()), (None, None));
    assert_eq!(h0.table.len(), 3, "a request is not a contract");

    let one = terms_key(KRR, 0x20, 1);
    assert_eq!(cell(h0, &one, "name"), &known("Korr Republic"), "the seller leads the row");
    assert_eq!(cell(h0, &one, "buyer"), &known("Menn Directorate"));
    assert_eq!(cell(h0, &one, "buyer-art"), &Cell::Art(art::flag(["MNN"], "MNN")));
    assert_eq!(cell(h0, &one, "equipment"), &known("Korr pattern rifle Mk 2"));
    assert_eq!(cell(h0, &one, "price"), &value(1_250_000, 5));
    assert_eq!(cell(h0, &one, "convoys"), &value(3, 0));
    assert_eq!(cell(h0, &one, "convoys-needed"), &value(5, 0));
    assert_eq!(cell(h0, &one, "collected"), &value(250_000, 5));
    assert_eq!(cell(h0, &one, "deliveries"), &value(2, 0));

    let unpriced = terms_key(MNN, 0x21, 1);
    assert!(says(cell(h0, &unpriced, "price"), NO_PRICE));
    assert_eq!(cell(h0, &unpriced, "convoys"), &Cell::Value(Value::Zero), "no convoys yet is zero, not missing");
    assert_eq!(cell(h0, &unpriced, "collected"), &Cell::Value(Value::Zero));

    let mismatched = terms_key(KRR, 0x22, 1);
    for column in ["convoys", "convoys-needed", "collected", "deliveries"] {
        assert!(says(cell(h0, &mismatched, column), NO_PURCHASE), "a purchase between other countries is not this contract's progress: {column}");
    }
    assert_eq!(cell(h0, &mismatched, "price"), &value(500_000, 5));

    let paid = at(&states, PAID);
    assert_eq!(cell(paid, &one, "collected"), &value(450_000, 5), "progress that moves alone still reaches the row");
    assert_eq!(cell(paid, &one, "deliveries"), &value(3, 0));

    let gone = at(&states, TERMS_GONE);
    assert!(gone.missing.as_deref().is_some_and(|why| why.starts_with("Market requests and contracts are not known at this hour")), "{:?}", gone.missing);

    let unpaid = at(&states, PURCHASES_GONE);
    assert_eq!(unpaid.missing, None, "missing purchase progress does not refuse the hour");
    assert_eq!(cell(unpaid, &one, "price"), &value(1_250_000, 5));
    assert!(says(cell(unpaid, &one, "collected"), "Purchase progress is not known at this hour"));
    assert_eq!(cell(at(&states, PURCHASES_GONE + 1), &one, "collected"), &value(450_000, 5));

    assert_eq!(cell(at(&states, HANDOVER), &unpriced, "name"), &known("Qorr Commonwealth"));
    assert!(at(&states, 21).missing.is_some());
    assert!(at(&states, 23).table.position(&RowKey::from(one.as_str())).is_some());
}

#[test]
fn market_contracts_view_leads_with_the_seller_and_sorts_by_payment_collected() {
    let states = states(&campaign(), &DATASET);
    let Program::Stamped(views::Stamped::Table(program)) = CONTRACTS_VIEW.program else { panic!("contracts is a table view") };
    let options = CONTRACTS_VIEW.options(Vec::new()).unwrap();
    let state = at(&states, 0);
    let model = program(&options, state, &state.population, &Beside::NONE, 0).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|column| &*column.key).collect();
    assert_eq!(keys[1..], ["item", "buyer", "equipment", "price", "convoys", "collected", "deliveries"]);
    assert_eq!(model.columns()[1].label.as_ref(), "Seller");
    let convoys = model.column("convoys").unwrap();
    assert_eq!(model.look(convoys).kind, widget_table::Kind::OutOf, "convoys used read against the convoys needed, as one figure");
    let one = model.rows().position(&widget_core::model::RowKey::new(terms_key(KRR, 0x20, 1))).unwrap();
    let widget_table::TableCell::Figure(figure) = model.rows().cell(one, convoys) else { panic!("convoys is a figure") };
    assert_eq!((&figure.value, &figure.of), (&Value::known(widget_core::Fixed::from_i64(3, 0).unwrap()), &Some(Value::known(widget_core::Fixed::from_i64(5, 0).unwrap()))));
    assert_eq!(model.spec().sort, Some((u16::try_from(model.column("collected").unwrap()).unwrap(), Direction::Descending)));
    for row in 0..model.len() {
        let info = model.rows().info(row);
        let detail = info.detail.as_ref().expect("every contract row opens the market window");
        assert_eq!((&*detail.detail, &*detail.subject), (crate::market::DETAIL, format!("{}{}", crate::market::CONTRACT_SUBJECT, model.rows().key(row).as_str()).as_str()));
    }
}

#[test]
fn economy_market_contracts_stored_bytes_and_version_pin() {
    let campaign = campaign();
    let registration = Registration::Chain(&DATASET);
    let instance = CONTRACTS.instance(CONTRACTS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[8, 17], 1, "9387 bytes ba3a510093ed96edabd3f19359a267fb1eaa7ec3351c6947e454ad61a041c3d4");
}

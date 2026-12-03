use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Registration, art};
use replay_data::rows::{MarketContractTermsRow, MarketPriceLevel, TableId};
use timeline::Span;
use views::{Beside, Program};
use widget_core::Direction;
use widget_core::model::Cell;

use super::*;
use crate::requests::{DATASET, NO_LEVEL, REQUESTS};
use crate::requests_view::REQUESTS_VIEW;

const TERMS_GONE: u32 = 10;
const FILLED: u32 = 4;

pub fn terms_key(country: u32, id: u64, kind: u8) -> String {
    (u128::from(country) << 72 | u128::from(id) << 8 | u128::from(kind)).to_string()
}

pub fn terms(country: u32, id: u64, kind: u8, buyer: u32, equipment: &[(u64, i64)], levels: &[(u64, i32)]) -> MarketContractTermsRow {
    MarketContractTermsRow {
        country,
        id,
        kind,
        buyer,
        equipment: pool(equipment),
        price_levels: levels.iter().map(|&(variant, level)| MarketPriceLevel { variant, level }).collect::<Vec<_>>().into(),
        ..Default::default()
    }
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
            let mut rows = vec![
                terms(0, 0x11, 0, PQQ, &[(OWN_NAME, 100_000), (ORIGIN, 200_000)], &[(OWN_NAME, 1)]),
                terms(KRR, 0x12, 0, UNLINKED, &[], &[]),
                terms(KRR, 0x13, 1, MNN, &[(SUFFIXED, 900_000)], &[(SUFFIXED, 1)]),
            ];
            if hour < FILLED {
                rows.push(terms(KRR, 0x10, 0, MNN, &[(SUFFIXED, 400_000)], &[(SUFFIXED, 1)]));
            } else {
                rows.push(terms(MNN, 0x14, 0, KRR, &[(ORIGINAL_TAG, 300_000)], &[]));
            }
            snapshot(synthetic, TableId::MarketContractTerms, &rows);
        }
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

#[test]
fn market_requests_list_each_open_request_with_buyer_seller_wanted_design_amount_and_level() {
    let states = states(&campaign(), &DATASET);
    let h0 = at(&states, 0);
    assert_eq!((h0.missing.as_deref(), h0.population.refused.as_ref()), (None, None));
    assert_eq!(h0.table.len(), 3, "a contract is not a request");
    assert!(h0.table.position(&widget_core::model::RowKey::from(terms_key(KRR, 0x13, 1).as_str())).is_none());

    let one = terms_key(KRR, 0x10, 0);
    assert_eq!(cell(h0, &one, "name"), &known("Menn Directorate"), "the buyer leads the row");
    assert_eq!(cell(h0, &one, "seller"), &known("Korr Republic"));
    assert_eq!(cell(h0, &one, "seller-art"), &Cell::Art(art::flag(["KRR"], "KRR")));
    assert_eq!(cell(h0, &one, "equipment"), &known("Korr pattern rifle Mk 2"));
    assert_eq!(cell(h0, &one, "amount"), &value(400_000, 5));
    assert_eq!(cell(h0, &one, "level"), &known("Normal"));

    let several = terms_key(0, 0x11, 0);
    assert!(says(cell(h0, &several, "seller"), crate::market::NO_COUNTRY), "a request naming no seller says so");
    assert!(matches!(cell(h0, &several, "equipment"), Cell::Text(widget_core::TextValue::Partial { text, .. }) if text.as_str() == "Lancer") && says(cell(h0, &several, "equipment"), "the first is shown"));
    assert!(says(cell(h0, &several, "amount"), "The terms list 2 designs"));
    assert!(says(cell(h0, &several, "level"), "The terms list 2 designs"));

    let empty = terms_key(KRR, 0x12, 0);
    assert!(says(cell(h0, &empty, "name"), "Country 999 has no country link"));
    assert!(says(cell(h0, &empty, "equipment"), crate::market::NO_EQUIPMENT));
    assert!(says(cell(h0, &empty, "amount"), crate::market::NO_EQUIPMENT));

    let filled = at(&states, FILLED);
    assert!(filled.table.position(&widget_core::model::RowKey::from(one.as_str())).is_none(), "a request that leaves the market leaves the table");
    let new = terms_key(MNN, 0x14, 0);
    assert_eq!(cell(filled, &new, "equipment"), &known("Korr pattern rifle"));
    assert!(says(cell(filled, &new, "level"), NO_LEVEL));
    assert_eq!(cell(filled, &new, "seller"), &known("Menn Directorate"));

    let gone = at(&states, TERMS_GONE);
    assert!(gone.missing.as_deref().is_some_and(|why| why.starts_with("Market requests and contracts are not known at this hour")), "{:?}", gone.missing);
    assert!(gone.table.is_empty());
    assert_eq!(cell(at(&states, HANDOVER), &new, "seller"), &known("Qorr Commonwealth"));
    assert!(at(&states, 21).missing.is_some());
    assert_eq!(at(&states, 23).table.len(), 3);
}

#[test]
fn market_requests_view_leads_with_the_buyer_and_sorts_by_amount() {
    let states = states(&campaign(), &DATASET);
    let Program::Stamped(views::Stamped::Table(program)) = REQUESTS_VIEW.program else { panic!("requests is a table view") };
    let options = REQUESTS_VIEW.options(Vec::new()).unwrap();
    let state = at(&states, 0);
    let model = program(&options, state, &state.population, &Beside::NONE, 0).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|column| &*column.key).collect();
    assert_eq!(keys[1..], ["item", "seller", "equipment", "amount", "level"]);
    assert_eq!(model.columns()[1].label.as_ref(), "Buyer");
    assert_eq!(model.spec().sort, Some((u16::try_from(model.column("amount").unwrap()).unwrap(), Direction::Descending)));
    assert_eq!(model.len(), 3);
    for row in 0..model.len() {
        let info = model.rows().info(row);
        let detail = info.detail.as_ref().expect("every request row opens the market window");
        assert_eq!((&*detail.detail, &*detail.subject), (crate::market::DETAIL, format!("{}{}", crate::market::REQUEST_SUBJECT, model.rows().key(row).as_str()).as_str()));
    }
}

#[test]
fn economy_market_requests_stored_bytes_and_version_pin() {
    let campaign = campaign();
    let registration = Registration::Chain(&DATASET);
    let instance = REQUESTS.instance(REQUESTS.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[8, 17], 1, "9319 bytes 76c1f3dd29f618521d50b7e011483804a3062a20bd74bb295b7021a109b81fb1");
}

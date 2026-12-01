use dataset::testing::{Campaign, recording, snapshot};
use dataset::{Registration, art};
use replay_data::rows::{CountryMarketRow, MarketPriceLevel, TableId};
use timeline::Span;
use views::{Beside, Program};
use widget_core::Direction;
use widget_core::model::{Cell, RowKey};
use widget_table::TableCell;

use super::*;
use crate::inventory::{DATASET, INVENTORY, NO_LEVEL};
use crate::inventory_view::INVENTORY_VIEW;

const MARKET_GONE: u32 = 10;
const AMOUNT_CHANGE: u32 = 3;

fn campaign() -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        snapshot(synthetic, TableId::CountryLinks, &links());
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(hour));
        if hour != MARKET_GONE {
            let suffixed = if hour >= AMOUNT_CHANGE { 150_000 } else { 250_000 };
            let levels = |pairs: &[(u64, i32)]| pairs.iter().map(|&(variant, level)| MarketPriceLevel { variant, level }).collect::<Vec<_>>().into();
            let market = vec![
                CountryMarketRow { country: KRR, inventory: pool(&[(SUFFIXED, suffixed), (OWN_NAME, 1_000_000), (UNDEFINED, 300_000), (ORIGINAL_TAG, 0)]), prices: levels(&[(SUFFIXED, 2), (OWN_NAME, 7), (ORIGINAL_TAG, 0)]), ..Default::default() },
                CountryMarketRow { country: MNN, inventory: pool(&[(NO_TOKEN, 100_000), (NO_TOKEN, 200_000)]), prices: levels(&[(NO_TOKEN, 1)]), ..Default::default() },
                CountryMarketRow { country: UNLINKED, inventory: pool(&[(ORIGIN, 500_000), (NO_APPEARANCE, 100_000)]), ..Default::default() },
            ];
            snapshot(synthetic, TableId::CountryMarket, &market);
        }
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

#[test]
fn market_inventory_lists_each_sellers_items_with_design_names_icons_and_price_levels() {
    let states = states(&campaign(), &DATASET);
    let h0 = &states[&0];
    assert_eq!((h0.missing.as_deref(), h0.population.refused.as_ref()), (None, None));
    assert_eq!(h0.table.len(), 8);

    assert_eq!(cell(h0, "100:1001", "name"), &known("Korr Republic"));
    assert_eq!(cell(h0, "100:1001", "art"), &Cell::Art(art::flag(["KRR"], "KRR")));
    assert_eq!(cell(h0, "100:1001", "equipment"), &known("Korr pattern rifle Mk 2"), "the creator's tag picks the localised name, and the variant name is appended");
    assert_eq!(cell(h0, "100:1001", "equipment-art"), &Cell::Art(art::equipment(art::EquipmentIcon::Sprite("GFX_zq_rifle"), "Korr pattern rifle Mk 2")));
    assert_eq!(cell(h0, "100:1001", "amount"), &value(250_000, 5));
    assert_eq!(cell(h0, "100:1001", "level"), &known("High"));

    assert_eq!(cell(h0, "100:1002", "equipment"), &known("Lancer"), "a design's own name wins");
    assert_eq!(cell(h0, "100:1002", "equipment-art"), &Cell::Art(art::equipment(art::EquipmentIcon::Unresolved(art::EQUIPMENT_POOL_REASON), "Lancer")));
    assert_eq!(cell(h0, "100:1002", "amount"), &value(10, 0));
    assert!(says(cell(h0, "100:1002", "level"), "Price level 7 is not one this app knows"));

    assert!(says(cell(h0, "100:1005", "equipment"), "does not name this design"));
    assert!(says(cell(h0, "100:1005", "level"), NO_LEVEL));
    assert_eq!(cell(h0, "100:1006", "equipment"), &known("Korr pattern rifle"), "the creator's original tag names the design");
    assert_eq!(cell(h0, "100:1006", "amount"), &Cell::Value(widget_core::Value::Zero), "a listing of nothing is zero, not missing");
    assert_eq!(cell(h0, "100:1006", "level"), &known("Low"));

    assert!(says(cell(h0, "101:1004", "equipment"), "Lexical tokens lack equipment type token 9"));
    assert_eq!(cell(h0, "101:1004", "amount"), &value(100_000, 5));
    assert_eq!(cell(h0, "101:1004#1", "amount"), &value(200_000, 5), "a design listed twice keeps both listings");
    assert_eq!(cell(h0, "101:1004", "level"), &known("Normal"));
    assert_eq!(cell(h0, "101:1004", "name"), &known("Menn Directorate"));

    assert!(says(cell(h0, "999:1003", "name"), "Country 999 has no country link"));
    assert_eq!(cell(h0, "999:1003", "equipment"), &known("Zeqq field gun"), "an origin without its own localisation falls back to the generic name");
    assert_eq!(cell(h0, "999:1003", "equipment-art"), &Cell::Art(art::equipment(art::EquipmentIcon::Unresolved(art::EQUIPMENT_FALLBACK_REASON), "Zeqq field gun")));
    assert!(says(cell(h0, "999:1003", "level"), NO_LEVEL), "a seller listing no levels has none for the item");
    assert!(says(cell(h0, "999:1007", "equipment"), "Country appearance lacks the equipment creator's row"), "never the generic name when the naming country is unknown");

    assert_eq!(cell(at(&states, AMOUNT_CHANGE), "100:1001", "amount"), &value(150_000, 5));
    assert_eq!(cell(at(&states, RENAMED - 1), "100:1002", "equipment"), &known("Lancer"));
    assert_eq!(cell(at(&states, RENAMED), "100:1002", "equipment"), &known("Lancer II"), "a changed design definition renames its listings");

    let gone = at(&states, MARKET_GONE);
    assert!(gone.missing.as_deref().is_some_and(|why| why.starts_with("Market inventories are not known at this hour")), "{:?}", gone.missing);
    assert!(gone.table.is_empty());
    assert_eq!(at(&states, MARKET_GONE + 1).table.len(), 8);

    let handed = at(&states, HANDOVER);
    assert_eq!(cell(handed, "101:1004", "name"), &known("Qorr Commonwealth"), "the seller is whoever holds its slot at the hour");
    assert_eq!(cell(handed, "100:1001", "name"), &known("Korr Republic"));

    assert!(states[&21].missing.is_some() && states[&21].table.is_empty(), "a gap clears the table and says why");
    assert_eq!(states[&23].table.len(), 8);
    assert_eq!(cell(&states[&23], "100:1002", "equipment"), &known("Lancer II"));
}

#[test]
fn market_inventory_view_shows_seller_equipment_amount_and_level_sorted_by_amount() {
    let states = states(&campaign(), &DATASET);
    let Program::Table(program) = INVENTORY_VIEW.program else { panic!("the inventory is a table view") };
    let options = INVENTORY_VIEW.options(Vec::new()).unwrap();
    let state = &states[&0];
    let model = program(&options, state, &state.population, &Beside::NONE, 0).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|column| &*column.key).collect();
    assert_eq!(keys[1..], ["item", "equipment", "amount", "level"]);
    assert_eq!(model.spec().sort, Some((u16::try_from(model.column("amount").unwrap()).unwrap(), Direction::Descending)));
    assert_eq!(model.len(), 8);
    let at = model.rows().position(&RowKey::from("100:1005")).unwrap();
    assert!(matches!(model.rows().cell(at, model.column("level").unwrap()), TableCell::Text(TextValue::NotRecorded(_), _)), "a missing level shows as missing");
    assert!(INVENTORY_VIEW.options.is_empty());
}

#[test]
fn economy_market_inventory_stored_bytes_and_version_pin() {
    let campaign = campaign();
    let registration = Registration::Chain(&DATASET);
    let instance = INVENTORY.instance(INVENTORY.defaults());
    bake::testing::check_dataset(&campaign, registration, &instance, &[8, 17]).unwrap();
    bake::testing::assert_pin(&campaign, registration, &instance, &[8, 17], 1, "14553 bytes 4a40084847c683a29b85aa107e6c367c502f3a117800259bcc004db5efa370ed");
}

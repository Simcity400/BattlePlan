use dataset::testing::{Campaign, recording, snapshot};
use dataset::art;
use replay_data::rows::{LendLeaseAgreementRow, TableId};
use timeline::Span;
use views::{Beside, Program};
use widget_data::model::{Cell, RowKey};
use widget_data::{Direction, Fixed, TextValue, Value};

use super::*;
use crate::lend_lease::{DATASET, Fuel, LAST_UNKNOWN, NO_DELIVERY, last_delivery};
use crate::lend_lease_view::LEND_LEASE_VIEW;

const AGREEMENTS_GONE: u32 = 10;
const DELIVERED: u32 = 4;
const FUEL: i64 = 32_768;

fn key(country: u32, id: u64) -> String {
    (u128::from(country) << 64 | u128::from(id)).to_string()
}

type Pools<'a> = [&'a [(u64, i64)]; 5];

fn agreement(country: u32, id: u64, receiver: u32, since: i32, last: i32, [monthly, percentage, once, delivered, sunk]: Pools<'_>) -> LendLeaseAgreementRow {
    LendLeaseAgreementRow {
        country,
        id,
        receiver,
        revision: 1,
        active_since: since,
        last_delivery: last,
        monthly: pool(monthly),
        percentage: pool(percentage),
        once: pool(once),
        delivered: pool(delivered),
        sunk: pool(sunk),
        ..Default::default()
    }
}

fn campaign() -> Campaign {
    campaign_with_links_gone_at(None)
}

fn campaign_with_links_gone_at(gone: Option<u32>) -> Campaign {
    let recording = recording(1, |synthetic, hour| {
        snapshot(synthetic, TableId::TagNames, &tag_names());
        snapshot(synthetic, TableId::TagHolders, &holders(hour));
        if Some(hour) != gone {
            snapshot(synthetic, TableId::CountryLinks, &links());
        }
        snapshot(synthetic, TableId::LexicalTokens, &lexical());
        snapshot(synthetic, TableId::CountryAppearance, &appearance());
        snapshot(synthetic, TableId::VariantDefinitions, &variants(hour));
        if hour != AGREEMENTS_GONE {
            let (delivered, last) = if hour >= DELIVERED { (4_000_000, 180) } else { (3_000_000, 140) };
            let rows = vec![
                LendLeaseAgreementRow {
                    fuel_daily_raw: 3 * FUEL,
                    fuel_sent_raw: FUEL / 2,
                    ..agreement(KRR, 0x30, MNN, 100, last, [&[(SUFFIXED, 2_000_000)], &[], &[], &[(SUFFIXED, delivered), (SUFFIXED, 50_000)], &[(SUFFIXED, 100_000)]])
                },
                agreement(MNN, 0x31, UNLINKED, 50, 0, [&[], &[(ORIGIN, 12_500)], &[(OWN_NAME, 700_000)], &[], &[]]),
                agreement(PQQ, 0x32, KRR, 60, 0, [&[]; 5]),
                agreement(KRR, 0x33, PQQ, 70, 0, [&[], &[], &[], &[(NO_TOKEN, 100_000)], &[]]),
            ];
            snapshot(synthetic, TableId::LendLeaseAgreements, &rows);
        }
    });
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 19), (0, 23, 29)], span: Span::new(0, 29).unwrap(), witnessed: Default::default() }
}

fn hour(hour: i64) -> Cell {
    Cell::Value(Value::known(Fixed::from(hour)))
}

#[test]
fn the_last_delivery_is_the_recorded_date_and_otherwise_says_whether_anything_was_sent() {
    let none = Fuel { last_delivered_raw: 0, sent: Some(0), sunk: Some(0) };
    assert_eq!(last_delivery(140, false, none), Value::known(Fixed::from(140)));
    assert!(matches!(last_delivery(0, true, none), Value::NotRecorded(why) if why.as_str() == LAST_UNKNOWN), "equipment sent without a date");
    assert!(matches!(last_delivery(0, false, Fuel { sent: Some(5), ..none }), Value::NotRecorded(why) if why.as_str() == LAST_UNKNOWN), "fuel sent without a date");
    assert!(matches!(last_delivery(0, false, Fuel { last_delivered_raw: 9, ..none }), Value::NotRecorded(why) if why.as_str() == LAST_UNKNOWN));
    assert!(matches!(last_delivery(0, false, Fuel { sunk: None, ..none }), Value::NotRecorded(why) if why.as_str().contains("fuel sent or lost was not recorded")));
    assert!(matches!(last_delivery(0, false, Fuel { sent: Some(5), sunk: None, ..none }), Value::NotRecorded(why) if why.as_str() == LAST_UNKNOWN), "fuel known to be sent outranks fuel not read");
    assert!(matches!(last_delivery(0, false, none), Value::NotApplicable(why) if why.as_str() == NO_DELIVERY));
}

#[test]
fn lend_lease_lists_each_agreements_equipment_and_fuel_with_schedule_deliveries_and_dates() {
    let states = states(&campaign(), &DATASET);
    let h0 = at(&states, 0);
    assert_eq!((h0.missing.as_deref(), h0.population.refused.as_ref()), (None, None));
    assert_eq!(h0.table.len(), 6);

    let rifle = format!("{}:{SUFFIXED}", key(KRR, 0x30));
    assert_eq!(cell(h0, &rifle, "name"), &known("Korr Republic"), "the giver leads the row");
    assert_eq!(cell(h0, &rifle, "receiver"), &known("Menn Directorate"));
    assert_eq!(cell(h0, &rifle, "receiver-art"), &Cell::Art(art::flag(["MNN"], "MNN")));
    assert_eq!(cell(h0, &rifle, "equipment"), &known("Korr pattern rifle Mk 2"));
    assert_eq!(cell(h0, &rifle, "monthly"), &value(20, 0));
    assert_eq!(cell(h0, &rifle, "delivered"), &value(3_050_000, 5), "one design's deliveries are summed");
    assert_eq!(cell(h0, &rifle, "lost"), &value(1, 0));
    assert_eq!(cell(h0, &rifle, "last"), &hour(140));
    assert_eq!(cell(h0, &rifle, "since"), &hour(100));

    let fuel = format!("{}:fuel", key(KRR, 0x30));
    assert_eq!(cell(h0, &fuel, "equipment"), &known("Fuel"));
    assert!(says(cell(h0, &fuel, "monthly"), "3/Day"), "a fuel schedule is said as a reader says it: {:?}", cell(h0, &fuel, "monthly"));
    assert_eq!(cell(h0, &fuel, "delivered"), &value(5, 1), "fuel is recorded in 32,768ths");
    assert_eq!(cell(h0, &fuel, "lost"), &Cell::Value(Value::Zero));

    let share = format!("{}:{ORIGIN}", key(MNN, 0x31));
    assert!(says(cell(h0, &share, "monthly"), "12.5% Of Production"));
    assert_eq!(cell(h0, &share, "delivered"), &Cell::Value(Value::Zero));
    assert!(says(cell(h0, &share, "last"), NO_DELIVERY));
    assert!(says(cell(h0, &share, "receiver"), "This country is not known"));
    assert!(says(cell(h0, &format!("{}:{OWN_NAME}", key(MNN, 0x31)), "monthly"), "One Delivery Of 7"));
    assert!(h0.table.position(&RowKey::from(format!("{}:fuel", key(MNN, 0x31)).as_str())).is_none(), "no fuel row without a fuel schedule or delivery");

    let bare = format!("{}:terms", key(PQQ, 0x32));
    assert!(says(cell(h0, &bare, "equipment"), "Its terms list no equipment or fuel"));
    assert_eq!(cell(h0, &bare, "since"), &hour(60));

    assert!(says(cell(h0, &format!("{}:{NO_TOKEN}", key(KRR, 0x33)), "last"), LAST_UNKNOWN));

    let later = at(&states, DELIVERED);
    assert_eq!(cell(later, &rifle, "delivered"), &value(4_050_000, 5));
    assert_eq!(cell(later, &rifle, "last"), &hour(180));
    assert_eq!(cell(later, &fuel, "last"), &hour(180));

    let gone = at(&states, AGREEMENTS_GONE);
    assert!(gone.missing.as_deref().is_some_and(|why| why.starts_with("Lend-lease agreements are")), "{:?}", gone.missing);
    assert!(gone.table.is_empty());
    assert_eq!(cell(at(&states, HANDOVER), &rifle, "receiver"), &known("Qorr Commonwealth"));
    assert!(at(&states, 21).missing.is_some());
    assert_eq!(at(&states, 23).table.len(), 6);
}

#[test]
fn an_hour_without_country_links_names_no_party_even_on_an_agreement_that_lists_nothing() {
    const LINKS_GONE: u32 = 7;
    let states = states(&campaign_with_links_gone_at(Some(LINKS_GONE)), &DATASET);
    let bare = format!("{}:terms", key(PQQ, 0x32));
    assert_eq!(cell(at(&states, LINKS_GONE - 1), &bare, "name"), &known("Peqq Freeholds"));
    let gone = at(&states, LINKS_GONE);
    for column in ["name", "receiver"] {
        assert!(says(cell(gone, &bare, column), "at this hour"), "{column} at the hour without country links: {:?}", cell(gone, &bare, column));
    }
    let back = at(&states, LINKS_GONE + 1);
    assert_eq!((cell(back, &bare, "name"), cell(back, &bare, "receiver")), (&known("Peqq Freeholds"), &known("Korr Republic")));
}

#[test]
fn lend_lease_view_leads_with_the_giver_and_sorts_by_delivered() {
    let states = states(&campaign(), &DATASET);
    let Program::Stamped(views::Stamped::Table(program)) = LEND_LEASE_VIEW.program else { panic!("lend-lease is a table view") };
    let options = LEND_LEASE_VIEW.options(Vec::new()).unwrap();
    let state = at(&states, 0);
    let model = program(&options, state, &state.population, &Beside::NONE, 0).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|column| &*column.key).collect();
    assert_eq!(keys[1..], ["item", "receiver", "equipment", "schedule", "delivered", "lost", "last", "since"]);
    assert_eq!(model.columns()[1].label.as_ref(), "Giver");
    assert!(["receiver", "equipment"].iter().all(|key| !model.look(model.column(key).unwrap()).hideable), "both parties' terms name the agreement, so the receiver and what is sent are kept");
    let schedule = |key: &str| match model.rows().cell(model.rows().position(&RowKey::from(key)).unwrap(), model.column("schedule").unwrap()) {
        widget_models::table::TableCell::Text(TextValue::Known(text), _) => text.as_str().to_owned(),
        other => panic!("a schedule is words: {other:?}"),
    };
    assert_eq!(schedule(&format!("{}:{SUFFIXED}", key(KRR, 0x30))), "20/Month", "a monthly schedule reads with its period");
    assert_eq!(schedule(&format!("{}:fuel", key(KRR, 0x30))), "3/Day", "and fuel's daily one with its own");
    assert_eq!(model.spec().sort, Some((u16::try_from(model.column("delivered").unwrap()).unwrap(), Direction::Descending)));
    for column in ["delivered", "lost"] {
        let format = &model.columns()[model.column(column).unwrap()].format;
        let shown = |raw: i128, places: u8| widget_data::format::format_shown(widget_data::Fixed::new(raw, places).unwrap(), format).unwrap();
        assert_eq!([shown(83_433_332, 1), shown(225_581_212, 2), shown(9_955_902, 5), shown(20, 0)], ["8,343,333", "2,255,812", "99.55", "20"], "{column} uses the same precision as the balance at each magnitude");
    }
}

#[test]
fn lend_lease_view_filters_the_chosen_countries_by_the_side_the_direction_names_and_hovers_the_schedule() {
    use std::sync::Arc;
    use crate::lend_lease_view::{DIRECTION, SCHEDULE};
    use views::{OptionValue, Side};
    let campaign = campaign();
    let states = states(&campaign, &DATASET);
    let Program::Stamped(views::Stamped::Table(program)) = LEND_LEASE_VIEW.program else { panic!("lend-lease is a table view") };
    let countries = super::states(&campaign, &dataset::countries::DATASET);
    let sides = [Side::Read(Arc::new(at(&countries, 0).clone()))];
    let beside = Beside::new(LEND_LEASE_VIEW.beside(), &sides);
    let state = at(&states, 0);
    let rows = |tag: &str, direction: &str| {
        let options = LEND_LEASE_VIEW.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from(tag)])), (DIRECTION.name.to_owned(), OptionValue::Choice(Arc::from(direction)))]).unwrap();
        let model = program(&options, state, &state.population, &beside, 0).unwrap();
        let mut keys: Vec<String> = (0..model.rows().len()).map(|row| model.rows().key(row).as_str().to_owned()).collect();
        keys.sort();
        (keys, model.spec().empty.as_ref().map(|empty| empty.message.to_string()))
    };
    let menn_sends = [format!("{}:{ORIGIN}", key(MNN, 0x31)), format!("{}:{OWN_NAME}", key(MNN, 0x31))];
    let menn_receives = [format!("{}:{SUFFIXED}", key(KRR, 0x30)), format!("{}:fuel", key(KRR, 0x30))];
    let sorted = |mut keys: Vec<String>| {
        keys.sort();
        keys
    };
    assert_eq!(rows("MNN", "sent").0, sorted(menn_sends.to_vec()), "Sent keeps what the chosen country gives");
    assert_eq!(rows("MNN#1", "received").0, sorted(menn_receives.to_vec()), "Received keeps what it is given, matched by the receiver the recording names");
    assert_eq!(rows("MNN", "both").0, sorted(menn_sends.iter().chain(&menn_receives).cloned().collect()));
    assert_eq!(rows("ZZZ", "sent"), (Vec::new(), Some("No Lend-Lease Sent".to_owned())), "the empty title names the direction");
    assert_eq!(rows("ZZZ", "received").1.as_deref(), Some("No Lend-Lease Received"));

    let options = LEND_LEASE_VIEW.options(Vec::new()).unwrap();
    let model = program(&options, state, &state.population, &Beside::NONE, 0).unwrap();
    let schedule = |key: &str| {
        let row = model.rows().position(&RowKey::from(key)).unwrap();
        model.rows().info(row).tips.iter().find(|tip| &*tip.label == SCHEDULE).map(|tip| format!("{:?}", tip.figure))
    };
    assert!(schedule(&format!("{}:{ORIGIN}", key(MNN, 0x31))).is_some_and(|said| said.contains("Production share 12.5%")), "a design sent as a production share names its schedule on hover");
    assert_eq!(schedule(&format!("{}:{SUFFIXED}", key(KRR, 0x30))), None, "a monthly amount is its own column, so no schedule line repeats it");
}

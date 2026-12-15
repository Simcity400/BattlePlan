use std::sync::Arc;

use dataset::log::Filter;
use dataset::log_read::Ask;
use dataset::testing::{holder, snapshot};
use dataset::{Facts, Identities, Identity, Registration};
use replay_data::rows::{PeaceSettlementRow, SettledPeaceAction, SettledPeaceSubject, SettledPeaceTransfer, StateRow, TableId, TagNameRow};
use widget_data::{Text, TextValue};
use widget_data::model::{Cell, RowKey};

use crate::peace_deals_view::{DEFAULT, peace_table};
use crate::peace_log::*;

fn settlement(sequence: u64, winners: &[u32], losers: &[u32]) -> PeaceSettlementRow {
    PeaceSettlementRow { sequence, conference: Some(70 + sequence), hour: Some(0), winners: winners.to_vec(), losers: losers.to_vec(), ..PeaceSettlementRow::default() }
}

fn settlements(hour: u32) -> Vec<PeaceSettlementRow> {
    let h = i32::try_from(hour).unwrap();
    match hour {
        1 => vec![PeaceSettlementRow {
            hour: Some(h),
            transfers: vec![SettledPeaceTransfer { state: 11, taker: 41, automatic: false }, SettledPeaceTransfer { state: 12, taker: 43, automatic: true }],
            actions: vec![
                SettledPeaceAction { form: 0, state: Some(11), giver: 42, taker: 41, ..SettledPeaceAction::default() },
                SettledPeaceAction { form: 1, country_operand: Some(44), taker: 41, ordinal: 1, ..SettledPeaceAction::default() },
                SettledPeaceAction { form: 2, taker: 41, ordinal: 2, ..SettledPeaceAction::default() },
            ],
            subjects: vec![SettledPeaceSubject { overlord: 41, subject: 42 }],
            ..settlement(1, &[41], &[42])
        }],
        2 => vec![PeaceSettlementRow { hour: Some(h), ..settlement(2, &[43], &[44]) }],
        3 => vec![PeaceSettlementRow { conference: None, hour: None, failure: Some(b"conference vanished".to_vec()), omitted: 2, ..settlement(3, &[], &[]) }],
        8 => vec![PeaceSettlementRow {
            hour: Some(h),
            transfers: vec![SettledPeaceTransfer { state: 13, taker: 42, automatic: false }],
            actions: vec![SettledPeaceAction { form: 0, state: Some(13), giver: 41, taker: 42, ..SettledPeaceAction::default() }],
            ..settlement(4, &[42], &[41])
        }],
        _ => Vec::new(),
    }
}

fn campaign() -> dataset::testing::Campaign {
    let mut identities = Identities::default();
    identities.known(0, 1_000);
    for (tag, name, index) in [("KQA", "Qarn Union", 0), ("KQB", "Bexmark", 1), ("KQC", "Zedland", 2), ("KQD", "Dovrin Isles", 3)] {
        identities.push(tag, 0, Identity { name: TextValue::Known(Text::new(name).unwrap()), paint: widget_data::model::Paint::Series(index), art: Some(dataset::art::flag([tag], tag)) });
    }
    let facts = Facts { names: crate::test_content::names(&[("SYN_STATE_12", "Lowfen")]), definitions: crate::test_content::states(&[(12, "SYN_STATE_12")]), identities: Arc::new(identities), ..Facts::default() };
    crate::make_campaign!(facts, 10, vec![(0, 0, 5), (0, 7, 9)], |s, h| {
        let tags = ["KQA", "KQB", "KQC", "KQD"];
        snapshot(s, TableId::TagNames, &tags.iter().zip(1..).map(|(t, n)| TagNameRow { number: n, tag: t.as_bytes().to_vec() }).collect::<Vec<_>>());
        snapshot(s, TableId::TagHolders, &tags.iter().zip(1u32..).map(|(t, slot)| holder(t, slot, slot, 40 + slot)).collect::<Vec<_>>());
        snapshot(s, TableId::States, &[StateRow { id: 11, custom_name: b"Upper Varn".to_vec(), ..StateRow::default() }, StateRow { id: 12, ..StateRow::default() }, StateRow { id: 13, ..StateRow::default() }]);
        if h != 4 {
            snapshot(s, TableId::PeaceSettlements, &settlements(h));
        }
    })
}

fn instance() -> dataset::Instance {
    PEACE_LOG.instance(PEACE_LOG.defaults())
}

fn all() -> Ask {
    Ask { offset: 0, limit: 10, filter: None, sift: Default::default() }
}

fn shown(cell: &Cell) -> Option<&str> {
    cell.text().and_then(TextValue::text).map(|t| t.as_str())
}

fn why(cell: &Cell) -> String {
    match cell {
        Cell::Text(TextValue::Partial { reason, .. } | TextValue::NotRecorded(reason) | TextValue::NotApplicable(reason)) => reason.as_str().to_owned(),
        other => panic!("no reason in {other:?}"),
    }
}

#[test]
fn the_peace_log_holds_each_captured_settlement_once_with_its_terms_named_and_its_gaps_placed() {
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(9, all());
    assert_eq!(page.rows.iter().map(|r| (r.occurrence.born, r.occurrence.id)).collect::<Vec<_>>(), [(8, 4), (3, 3), (2, 2), (1, 1)], "one occurrence per settlement, newest first");
    assert!(page.bounded, "the count is a lower bound once an hour went unrecorded");
    assert_eq!(page.gaps.iter().map(|g| (g.first, g.last)).collect::<Vec<_>>(), [(4, 4), (6, 6)], "an hour without settlements read and an hour no session recorded are placed as gaps");

    let first = &page.rows[3].occurrence;
    assert_eq!(first.cells[DATE], Cell::Int(1));
    assert_eq!(shown(&first.cells[KIND]), Some(PEACE));
    assert_eq!((shown(&first.cells[WINNER]), shown(&first.cells[LOSER])), (Some("Qarn Union"), Some("Bexmark")), "the sides are named as the countries holding them at the hour");
    assert!(matches!(first.cells[WINNER_ART], Cell::Art(_)), "a held winner has its flag");
    assert_eq!(shown(&first.cells[TERMS]), Some("2 states · 1 puppet · 1 release"), "an action already counted as a transfer, and one that hands nothing over, are not terms");
    assert_eq!(first.index, [(COUNTRY as u8, 1), (COUNTRY as u8, 2)], "every side is indexed by its holder slot");
    let children: Vec<(Option<&str>, Option<&str>, Option<&str>)> = first.children.iter().map(|c| (shown(&c.cells[KIND]), shown(&c.cells[WINNER]), shown(&c.cells[TERMS]))).collect();
    assert_eq!(
        children,
        [(Some("State"), Some("Qarn Union"), Some("Upper Varn")), (Some("State"), Some("Zedland"), Some("Lowfen")), (Some("Puppet"), Some("Qarn Union"), Some("Bexmark")), (Some("Release"), Some("Qarn Union"), Some("Dovrin Isles"))],
        "a state by its custom name, else through the recording's content and names"
    );
    assert_eq!(shown(&first.children[0].cells[LOSER]), Some("Bexmark"), "the state's one giver gave it up");
    assert_eq!(why(&first.children[1].cells[LOSER]), NO_GIVER, "an automatic transfer names no giver");

    assert_eq!(shown(&page.rows[2].occurrence.cells[KIND]), Some(WHITE_PEACE));
    assert!(page.rows[2].occurrence.children.is_empty());
    let failed = &page.rows[1].occurrence;
    assert_eq!(shown(&failed.cells[KIND]), Some(NOT_CAPTURED));
    assert!(why(&failed.cells[TERMS]).contains("not recorded in full"), "a failed capture names why: {:?}", failed.cells[TERMS]);
    let last = &page.rows[0].occurrence.children[0];
    assert_eq!(
        (shown(&last.cells[TERMS]), why(&last.cells[TERMS])),
        (Some("State 13"), "This state is not in the recording's game content".to_owned()),
        "a state the content does not name is shown by its id, partial"
    );

    let mut count = |slot| baked.page(9, Ask { filter: Some(Filter::one(COUNTRY as u8, slot)), ..all() }).total;
    assert_eq!((count(1), count(3), count(4)), (2, 1, 1), "a filter matches any side");

}

#[test]
fn the_peace_deals_view_lists_settlements_newest_first_with_their_sides_terms_gaps_and_a_count() {
    assert_eq!(DEFAULT.hosted(), Ok(()));
    let campaign = campaign();
    let mut baked = dataset_fixtures::log(&campaign, Registration::Stream(&DATASET), &instance());
    let page = baked.page(9, all());
    let options = DEFAULT.options(Vec::new()).unwrap();
    let model = peace_table(&options, &page, &views::Beside::NONE, 9).unwrap();
    let first = model.rows().position(&RowKey::from("1-1")).expect("a settlement's row keyed by its birth hour and id");
    assert!(model.rows().position(&RowKey::from("1-1/3")).is_some(), "its terms are child rows");
    let drawn = widget_table::sorted_keys(&model, &widget_table::TableState::default());
    let at = |key: &str| drawn.iter().position(|k| k == &RowKey::from(key));
    assert_eq!(at("8-4"), Some(0), "the newest settlement is at the top: {drawn:?}");
    assert!(at("1-1") > at("2-2"), "an older settlement is drawn below a newer one: {drawn:?}");
    let sides = widget_table::exact_text(&model, first, model.column("sides").unwrap());
    assert!(sides.contains("Qarn Union") && sides.contains("Bexmark"), "both sides named: {sides}");
    let (kind, terms) = (model.column("kind").unwrap(), model.column("terms").unwrap());
    let white = (0..model.rows().len()).find(|&r| widget_table::exact_text(&model, r, kind) == crate::peace_log::WHITE_PEACE).expect("a white peace");
    assert_eq!(widget_table::exact_text(&model, white, terms), "", "a white peace hands nothing over: its terms do not apply and are blank, never a word or a dash");
    assert_eq!(model.spec().gaps.len(), 1, "only the gap in the recording is drawn");
    assert!(model.spec().end_note.as_deref().is_some_and(|n| n == "4 Peace Deals"), "{:?}", model.spec().end_note);
    let chosen = DEFAULT.options([("countries".to_owned(), views::OptionValue::Countries(vec![Arc::from("KQC#3"), Arc::from("KQA#1")]))]).unwrap();
    assert_eq!(views::log::countries(&PEACE_LOG, "country", &chosen, "countries"), Some(Filter::new(COUNTRY as u8, [1, 3])), "the view's chosen countries are the store's filter");
    let views::Program::Stamped(views::Stamped::Log(program)) = DEFAULT.program else { panic!("the peace deals view is a log") };
    assert_eq!((program.filter)(&DEFAULT.options([]).unwrap()), None, "every peace deal until countries are chosen");
}

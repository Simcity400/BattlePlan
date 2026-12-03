use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::fold::Facts;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Identities, Identity, Instance, Registration, State};
use replay_data::rows::{
    CountryLinkRow, PeaceConferenceSpanRow, PeaceOutcomeRow, PeaceSettlementRow, SettledPeaceAction, SettledPeaceTransfer, TableId, TagHolderRow, TagNameRow,
};
use timeline::Span;
use views::{OptionValue, Program};
use widget_core::model::{Cell, Paint, RowKey};
use widget_core::{Bound, Direction, Fixed, Text, TextValue, Value};
use widget_table::{Kind, TableCell};

use crate::territory_transfers::{self, PARTIAL, TERRITORY_TRANSFERS, VP_NOT_RECORDED};
use crate::territory_transfers_view::{EMPTY, EMPTY_PARTIAL, TABLE};

#[derive(Clone, Copy)]
struct Variant {
    ids: u32,
}

const ORDINARY: Variant = Variant { ids: 500 };
const LAST: u32 = 79;
const CUTS: [i32; 2] = [25, 62];

const TAGS: [&str; 5] = ["ZQA", "ZQB", "ZQC", "ZQD", "ZQE"];

fn id(variant: Variant, index: u32) -> u32 {
    variant.ids + index
}

fn named(text: &str, paint: Paint) -> Identity {
    Identity { name: TextValue::Known(Text::new(text).unwrap()), paint, art: None }
}

fn facts() -> Facts {
    let mut identities = Identities::default();
    identities.known(0, i32::try_from(LAST).unwrap());
    identities.push("ZQA", 0, named("Zorland Early", Paint::Series(0)));
    identities.push("ZQA", 25, named("Zorland Late", Paint::Series(1)));
    identities.push("ZQB", 0, named("Bramvale", Paint::Series(2)));
    identities.push("ZQC", 0, named("Cinderholm", Paint::Series(3)));
    identities.push("ZQD", 0, named("Duskmark", Paint::Series(4)));
    identities.push("ZQE", 0, named("Elvenfen", Paint::Series(5)));
    Facts { identities: Arc::new(identities), ..Facts::default() }
}

fn campaign(variant: Variant) -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let tag_names: Vec<TagNameRow> = TAGS.iter().enumerate().map(|(i, tag)| TagNameRow { number: i as u32 + 1, tag: tag.as_bytes().to_vec() }).collect();
        snapshot(synthetic, TableId::TagNames, &tag_names);

        let mut holders = vec![
            holder("ZQA", 1, 0, id(variant, 0)),
            holder("ZQC", 3, 2, id(variant, 2)),
            holder("ZQD", 4, 3, id(variant, 3)),
        ];
        let mut links = vec![
            CountryLinkRow { id: id(variant, 0), canonical_slot: 0 },
            CountryLinkRow { id: id(variant, 2), canonical_slot: 2 },
            CountryLinkRow { id: id(variant, 3), canonical_slot: 3 },
        ];
        if h < 30 {
            holders.push(holder("ZQB", 2, 1, id(variant, 1)));
            links.push(CountryLinkRow { id: id(variant, 1), canonical_slot: 1 });
        } else {
            holders.push(holder("ZQE", 5, 1, id(variant, 4)));
            links.push(CountryLinkRow { id: id(variant, 4), canonical_slot: 1 });
        }
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::CountryLinks, &links);

        let mut spans: Vec<PeaceConferenceSpanRow> = Vec::new();
        let mut outcomes: Vec<PeaceOutcomeRow> = Vec::new();
        let mut settlements: Vec<PeaceSettlementRow> = Vec::new();

        match h {
            10 => {
                spans.push(PeaceConferenceSpanRow {
                    conference: 7,
                    hour: 10,
                    first_observed_hour: 9,
                    last_observed_hour: 10,
                    current_turn: 1,
                    finalized: 1,
                    first_finalized_hour: Some(10),
                    first_absent_hour: None,
                    comparison: PeaceConferenceSpanRow::COMPARED,
                    before_hour: Some(9),
                    compared_hour: Some(10),
                });
                outcomes.push(PeaceOutcomeRow {
                    after_hour: 10,
                    ordinal: 0,
                    observation: PeaceOutcomeRow::RECORDED,
                    conference: Some(7),
                    before_hour: 9,
                    change: PeaceOutcomeRow::TRANSFER,
                    group: 0,
                    state: 10,
                    from_slot: 1,
                    from_id: id(variant, 1),
                    to_slot: 0,
                    to_id: id(variant, 0),
                    victory_points: Some(12),
                });
                outcomes.push(PeaceOutcomeRow {
                    after_hour: 10,
                    ordinal: 1,
                    observation: PeaceOutcomeRow::RECORDED,
                    conference: Some(7),
                    before_hour: 9,
                    change: PeaceOutcomeRow::TRANSFER,
                    group: 0,
                    state: 11,
                    from_slot: 1,
                    from_id: id(variant, 1),
                    to_slot: 0,
                    to_id: id(variant, 0),
                    victory_points: Some(8),
                });
                settlements.push(PeaceSettlementRow {
                    sequence: 1,
                    conference: Some(7),
                    hour: Some(10),
                    winners: vec![id(variant, 0)],
                    losers: vec![id(variant, 1)],
                    actions: vec![SettledPeaceAction {
                        country: id(variant, 0),
                        turn: 1,
                        ordinal: 0,
                        taker: id(variant, 0),
                        giver: id(variant, 1),
                        form: 0,
                        state: Some(10),
                        ..SettledPeaceAction::default()
                    }],
                    transfers: vec![
                        SettledPeaceTransfer { state: 10, taker: id(variant, 0), automatic: false },
                        SettledPeaceTransfer { state: 11, taker: 9999, automatic: false },
                    ],
                    ..PeaceSettlementRow::default()
                });
            }
            15 => {
                outcomes.push(PeaceOutcomeRow {
                    after_hour: 15,
                    ordinal: 0,
                    observation: PeaceOutcomeRow::RECORDED,
                    conference: Some(8),
                    before_hour: 14,
                    change: PeaceOutcomeRow::RELEASED,
                    group: 0,
                    state: 20,
                    from_slot: 2,
                    from_id: id(variant, 2),
                    to_slot: 3,
                    to_id: id(variant, 3),
                    victory_points: Some(5),
                });
            }
            16 => {
                spans.push(PeaceConferenceSpanRow {
                    conference: 8,
                    hour: 16,
                    first_observed_hour: 14,
                    last_observed_hour: 15,
                    current_turn: 1,
                    finalized: 1,
                    first_finalized_hour: Some(15),
                    first_absent_hour: Some(16),
                    comparison: PeaceConferenceSpanRow::COMPARED,
                    before_hour: Some(14),
                    compared_hour: Some(15),
                });
            }
            22 => {
                settlements.push(PeaceSettlementRow {
                    sequence: 2,
                    conference: Some(9),
                    hour: Some(20),
                    winners: vec![id(variant, 0)],
                    losers: vec![id(variant, 2)],
                    actions: vec![SettledPeaceAction {
                        country: id(variant, 0),
                        turn: 1,
                        ordinal: 0,
                        taker: id(variant, 0),
                        giver: id(variant, 2),
                        form: 0,
                        state: Some(12),
                        ..SettledPeaceAction::default()
                    }],
                    transfers: vec![SettledPeaceTransfer { state: 12, taker: id(variant, 0), automatic: false }],
                    ..PeaceSettlementRow::default()
                });
            }
            35 => {
                outcomes.push(PeaceOutcomeRow {
                    after_hour: 35,
                    ordinal: 0,
                    observation: PeaceOutcomeRow::UNKNOWN,
                    conference: None,
                    before_hour: 34,
                    change: PeaceOutcomeRow::TRANSFER,
                    group: 1,
                    state: 30,
                    from_slot: 3,
                    from_id: id(variant, 3),
                    to_slot: 1,
                    to_id: id(variant, 4),
                    victory_points: Some(15),
                });
            }
            42 => {
                settlements.push(PeaceSettlementRow {
                    sequence: 3,
                    conference: Some(11),
                    hour: Some(42),
                    winners: vec![id(variant, 0)],
                    losers: vec![id(variant, 3)],
                    actions: vec![SettledPeaceAction {
                        country: id(variant, 0),
                        turn: 1,
                        ordinal: 0,
                        taker: id(variant, 0),
                        giver: id(variant, 3),
                        form: 0,
                        state: Some(31),
                        ..SettledPeaceAction::default()
                    }],
                    transfers: vec![SettledPeaceTransfer { state: 31, taker: id(variant, 0), automatic: false }],
                    ..PeaceSettlementRow::default()
                });
            }
            60 => {
                outcomes.push(PeaceOutcomeRow {
                    after_hour: 60,
                    ordinal: 0,
                    observation: PeaceOutcomeRow::UNKNOWN,
                    conference: None,
                    before_hour: 59,
                    change: PeaceOutcomeRow::TRANSFER,
                    group: 2,
                    state: 40,
                    from_slot: 0,
                    from_id: id(variant, 0),
                    to_slot: 1,
                    to_id: id(variant, 4),
                    victory_points: Some(7),
                });
            }
            _ => {}
        }

        snapshot(synthetic, TableId::PeaceConferenceSpans, &spans);
        snapshot(synthetic, TableId::PeaceOutcomes, &outcomes);
        snapshot(synthetic, TableId::PeaceSettlements, &settlements);
    });
    let last = i32::try_from(LAST).unwrap();
    Campaign { facts: facts(), recording, stretches: vec![(0, 0, 49), (0, 55, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn defaults() -> Instance {
    TERRITORY_TRANSFERS.instance(TERRITORY_TRANSFERS.defaults())
}

fn registration() -> Registration {
    Registration::Chain(&territory_transfers::DATASET)
}

fn states(variant: Variant) -> BTreeMap<i32, State> {
    bake::testing::states(&campaign(variant), registration(), &defaults())
}

fn cell<'s>(state: &'s State, row: &str, column: &str) -> Option<&'s Cell> {
    let t = &state.table;
    Some(t.cell(t.position(&RowKey::from(row))?, t.column(column)?))
}

fn int_cell(n: i128) -> Cell {
    Cell::Value(Value::known(Fixed::integer(n)))
}

fn text_of(cell: Option<&Cell>) -> Option<&str> {
    cell?.text()?.text().map(|t| t.as_str())
}

fn figure(model: &widget_table::TableModel, row: &str, column: &str) -> Option<Value> {
    let at = model.rows().position(&RowKey::from(row))?;
    match model.rows().cell(at, model.column(column)?) {
        TableCell::Figure(figure) => Some(figure.value.clone()),
        _ => None,
    }
}

fn who_name(model: &widget_table::TableModel, row: &str) -> Option<String> {
    let at = model.rows().position(&RowKey::from(row))?;
    match model.rows().cell(at, model.column("country")?) {
        TableCell::Who(who) => who.name.text().map(|t| t.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn territory_transfers_count_captured_and_derived_peace_deals_keep_historical_holders_and_carry_across_gaps() {
    let hours = states(ORDINARY);
    let at = |h: i32| hours.get(&h).unwrap_or_else(|| panic!("no state at hour {h}"));

    assert_eq!(at(5).missing, None);
    assert!(at(5).table.rows().is_empty(), "no rows before any transfer");

    let ten = at(10);
    assert_eq!(ten.table.len(), 2);
    assert_eq!(cell(ten, "ZQA#0", "gained"), Some(&int_cell(2)));
    assert_eq!(cell(ten, "ZQA#0", "lost"), Some(&int_cell(0)));
    assert_eq!(cell(ten, "ZQA#0", "net"), Some(&int_cell(2)));
    assert_eq!(cell(ten, "ZQA#0", "victory-points"), Some(&int_cell(20)), "certified state 10 (12 VP) plus fallback state 11 (8 VP)");
    assert_eq!(text_of(cell(ten, "ZQA#0", "name")), Some("Zorland Early"));
    assert_eq!(cell(ten, "ZQB#1", "gained"), Some(&int_cell(0)));
    assert_eq!(cell(ten, "ZQB#1", "lost"), Some(&int_cell(2)));
    assert_eq!(cell(ten, "ZQB#1", "net"), Some(&int_cell(-2)));
    assert_eq!(cell(ten, "ZQB#1", "victory-points"), Some(&int_cell(-20)));

    assert_eq!(at(15).table.len(), 2, "conference 8 is not known before its span is compared at hour 16");
    let sixteen = at(16);
    assert_eq!(sixteen.table.len(), 4);
    assert_eq!(cell(sixteen, "ZQD#3", "gained"), Some(&int_cell(1)), "a released country counts its received states");
    assert_eq!(cell(sixteen, "ZQD#3", "victory-points"), Some(&int_cell(5)));
    assert_eq!(cell(sixteen, "ZQC#2", "lost"), Some(&int_cell(1)));
    assert_eq!(cell(sixteen, "ZQC#2", "victory-points"), Some(&int_cell(-5)));

    assert_eq!(cell(at(21), "ZQA#0", "gained"), Some(&int_cell(2)), "a settlement published at hour 22 is unknown at 21");
    let twenty_two = at(22);
    assert_eq!(cell(twenty_two, "ZQA#0", "gained"), Some(&int_cell(3)));
    assert_eq!(cell(twenty_two, "ZQA#0", "read-hour"), Some(&int_cell(20)), "resolved at the settlement's own hour 20");
    assert!(matches!(cell(twenty_two, "ZQA#0", "victory-points"), Some(Cell::Value(Value::NotRecorded(why))) if why.as_str() == VP_NOT_RECORDED));
    assert_eq!(cell(twenty_two, "ZQC#2", "lost"), Some(&int_cell(2)));
    assert!(matches!(cell(twenty_two, "ZQC#2", "victory-points"), Some(Cell::Value(Value::NotRecorded(why))) if why.as_str() == VP_NOT_RECORDED));

    let thirty_six = at(36);
    assert_eq!(thirty_six.table.len(), 5, "ZQB and ZQE both appear on slot 1 as separate historical holders");
    assert_eq!(text_of(cell(thirty_six, "ZQB#1", "name")), Some("Bramvale"), "former holder of slot 1 keeps its own name");
    assert_eq!(cell(thirty_six, "ZQB#1", "lost"), Some(&int_cell(2)));
    assert_eq!(cell(thirty_six, "ZQB#1", "net"), Some(&int_cell(-2)));
    assert_eq!(text_of(cell(thirty_six, "ZQE#1", "name")), Some("Elvenfen"), "new holder of slot 1 has its own row");
    assert_eq!(cell(thirty_six, "ZQE#1", "gained"), Some(&int_cell(1)));
    assert_eq!(cell(thirty_six, "ZQE#1", "victory-points"), Some(&int_cell(15)));
    assert_eq!(text_of(cell(thirty_six, "ZQA#0", "name")), Some("Zorland Early"), "identity stays at latest transfer read hour 20 until a later transfer");
    assert_eq!(cell(thirty_six, "ZQD#3", "gained"), Some(&int_cell(1)));
    assert_eq!(cell(thirty_six, "ZQD#3", "lost"), Some(&int_cell(1)));
    assert_eq!(cell(thirty_six, "ZQD#3", "net"), Some(&int_cell(0)));
    assert_eq!(cell(thirty_six, "ZQD#3", "victory-points"), Some(&int_cell(-10)));

    let forty_two = at(42);
    assert_eq!(text_of(cell(forty_two, "ZQA#0", "name")), Some("Zorland Late"), "a new transfer at hour 42 reads the country's identity at hour 42");
    assert_eq!(cell(forty_two, "ZQA#0", "gained"), Some(&int_cell(4)));

    assert!(at(52).missing.is_some(), "gap hours are refused");

    let sixty_five = at(65);
    assert_eq!(sixty_five.missing, None);
    assert_eq!(sixty_five.population.refused.as_ref().map(|r| r.as_str()), Some(PARTIAL));
    assert_eq!(sixty_five.table.len(), 5, "all pre-gap rows carry across the gap");
    assert!(matches!(
        cell(sixty_five, "ZQE#1", "gained"),
        Some(Cell::Value(Value::Partial { value, bound: Bound::AtLeast, reason })) if *value == Fixed::from(2) && reason.as_str() == PARTIAL
    ));
    assert!(matches!(
        cell(sixty_five, "ZQA#0", "lost"),
        Some(Cell::Value(Value::Partial { value, bound: Bound::AtLeast, reason })) if *value == Fixed::from(1) && reason.as_str() == PARTIAL
    ));
    assert!(matches!(cell(sixty_five, "ZQE#1", "net"), Some(Cell::Value(Value::NotRecorded(why))) if why.as_str() == PARTIAL));
    assert!(matches!(cell(sixty_five, "ZQE#1", "victory-points"), Some(Cell::Value(Value::NotRecorded(why))) if why.as_str() == PARTIAL));
}

#[test]
fn territory_transfers_surface_warnings_without_marking_exact_counts_partial_and_mark_incomplete_tables_partial() {
    let rec = recording(1, |synthetic, h| {
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 1, tag: b"ZQA".to_vec() }, TagNameRow { number: 2, tag: b"ZQB".to_vec() }]);
        snapshot(synthetic, TableId::TagHolders, &[holder("ZQA", 1, 0, 500), holder("ZQB", 2, 1, 501)]);
        snapshot(synthetic, TableId::CountryLinks, &[CountryLinkRow { id: 500, canonical_slot: 0 }, CountryLinkRow { id: 501, canonical_slot: 1 }]);
        snapshot(synthetic, TableId::PeaceConferenceSpans, &[] as &[PeaceConferenceSpanRow]);
        let outcomes = if h == 2 {
            vec![PeaceOutcomeRow {
                after_hour: 2,
                ordinal: 0,
                observation: PeaceOutcomeRow::UNKNOWN,
                conference: None,
                before_hour: 1,
                change: PeaceOutcomeRow::TRANSFER,
                group: 0,
                state: 1,
                from_slot: 1,
                from_id: 501,
                to_slot: 0,
                to_id: 500,
                victory_points: Some(4),
            }]
        } else {
            Vec::new()
        };
        snapshot(synthetic, TableId::PeaceOutcomes, &outcomes);
        if h != 6 {
            let settled = if h == 4 {
                vec![PeaceSettlementRow { sequence: 9, conference: None, hour: None, failure: Some(b"no conference".to_vec()), ..PeaceSettlementRow::default() }]
            } else {
                Vec::new()
            };
            snapshot(synthetic, TableId::PeaceSettlements, &settled);
        }
    });
    let camp = Campaign { facts: facts(), recording: rec, stretches: vec![(0, 0, 8)], span: Span::new(0, 8).unwrap(), witnessed: BTreeMap::new() };
    let hours = bake::testing::states(&camp, registration(), &defaults());
    let warned = &hours[&5];
    assert_eq!(cell(warned, "ZQA#0", "net"), Some(&int_cell(1)), "a warning alone leaves exact counts exact");
    assert_eq!(cell(warned, "ZQA#0", "victory-points"), Some(&int_cell(4)));
    assert!(warned.population.refused.as_ref().is_some_and(|why| why.as_str().contains("conference identity")));

    let partial = &hours[&7];
    assert_eq!(partial.population.refused.as_ref().map(|r| r.as_str()), Some(PARTIAL));
    assert!(matches!(cell(partial, "ZQA#0", "net"), Some(Cell::Value(Value::NotRecorded(why))) if why.as_str() == PARTIAL));
    assert!(matches!(cell(partial, "ZQA#0", "gained"), Some(Cell::Value(Value::Partial { bound: Bound::AtLeast, .. }))));
}

#[test]
fn territory_transfers_are_a_function_of_the_recording_carried_and_pinned() {
    let reg = registration();
    let instance = defaults();
    let stored = |variant: Variant| bake::testing::stored_digest(&campaign(variant), reg, &instance, &CUTS);
    assert_eq!(stored(Variant { ids: 900 }), stored(ORDINARY), "changing raw country ids stores the same bytes");
    let ordinary = campaign(ORDINARY);
    bake::testing::check_dataset(&ordinary, reg, &instance, &CUTS).unwrap();
    bake::carried::check_dataset(&ordinary, reg, &instance, &CUTS).unwrap();
    bake::shapes::property(&ordinary, reg, &instance, 16).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), reg, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, reg, &instance, &CUTS, 1, "9390 bytes 7e779ff4a670c1e99d86f06dbfb4cc8fbc0bbafa7cd124de0f6e57c5de5ef9fa");
}

#[test]
fn territory_transfers_view_shows_columns_sorting_filters_empty_and_partial_states() {
    let view = &TABLE;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group), ("territory-transfers", "default", "Territory transfers", "Table", "Diplomacy"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("territory transfers is a table") };

    let hours = states(ORDINARY);
    let beside = views::Beside::new(view.beside(), &[]);
    let options = view.options(Vec::new()).unwrap();

    let early = &hours[&5];
    let empty_model = program(&options, early, &dataset::rows::population(early), &beside, 5).unwrap();
    assert_eq!(empty_model.len(), 0);
    assert_eq!(empty_model.spec().empty.as_ref().map(|e| &*e.message), Some(EMPTY));

    let exact = &hours[&36];
    let model = program(&options, exact, &dataset::rows::population(exact), &beside, 36).unwrap();
    let columns: Vec<&str> = model.columns().iter().skip(1).map(|c| &*c.key).collect();
    assert_eq!(columns, ["country", "gained", "lost", "net", "victory-points"]);
    assert_eq!(model.look(model.column("net").unwrap()).kind, Kind::TwoWay);
    assert_eq!(model.spec().sort, Some((u16::try_from(model.column("net").unwrap()).unwrap(), Direction::Descending)));
    let keys: Vec<&str> = (0..model.len()).map(|i| model.rows().key(i).as_str()).collect();
    assert_eq!(keys, ["ZQA#0", "ZQE#1", "ZQD#3", "ZQB#1", "ZQC#2"], "largest net gain first, then gained, then tag");
    let ordered: Vec<String> = widget_table::sorted_keys(&model, &widget_table::TableState::default()).into_iter().map(|k| k.as_str().to_owned()).collect();
    assert_eq!(ordered, ["ZQA#0", "ZQE#1", "ZQD#3", "ZQB#1", "ZQC#2"], "table sorter matches the product's net-then-gained order");
    assert_eq!(who_name(&model, "ZQB#1").as_deref(), Some("Bramvale"));
    assert_eq!(who_name(&model, "ZQE#1").as_deref(), Some("Elvenfen"));
    assert_eq!(figure(&model, "ZQE#1", "victory-points"), Some(Value::known(Fixed::from(15))));
    assert!(matches!(figure(&model, "ZQA#0", "victory-points"), Some(Value::NotRecorded(why)) if why.as_str() == VP_NOT_RECORDED));
    assert_eq!(model.spec().end_note.as_deref(), Some("5 transfers"));

    let filtered_opts = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("ZQB")]))]).unwrap();
    let filtered = program(&filtered_opts, exact, &dataset::rows::population(exact), &beside, 36).unwrap();
    assert_eq!(filtered.len(), 1, "filtering finds a historical holder even after it lost its slot");
    assert_eq!(who_name(&filtered, "ZQB#1").as_deref(), Some("Bramvale"));

    let gap = &hours[&52];
    assert!(program(&options, gap, &dataset::rows::population(gap), &beside, 52).is_err(), "refused gap hour returns Err");

    let after = &hours[&65];
    let partial_model = program(&options, after, &dataset::rows::population(after), &beside, 65).unwrap();
    assert!(partial_model.spec().warnings.iter().any(|w| &**w == PARTIAL));
    assert_eq!(partial_model.spec().sort, None, "partial table is unranked in key order");
    let partial_keys: Vec<&str> = (0..partial_model.len()).map(|i| partial_model.rows().key(i).as_str()).collect();
    assert_eq!(partial_keys, ["ZQA#0", "ZQB#1", "ZQC#2", "ZQD#3", "ZQE#1"]);
    assert!(partial_model.spec().end_note.as_deref().is_some_and(|note| note.starts_with("At least 7 transfers:")));

    let fixed = bake::testing::states(&bake::testing::fixed_campaign(), registration(), &defaults());
    let fixed_first = fixed.values().next().unwrap();
    let fixed_model = program(&options, fixed_first, &dataset::rows::population(fixed_first), &beside, 0).unwrap();
    assert_eq!(fixed_model.spec().empty.as_ref().map(|e| &*e.message), Some(EMPTY_PARTIAL));
    assert_eq!(fixed_model.spec().empty.as_ref().and_then(|e| e.detail.as_deref()), Some(PARTIAL));
}

type Taken = Vec<(i32, Vec<u8>, Vec<(u128, Vec<u8>)>)>;

fn stores(hours: u32, mut write: impl FnMut(&mut replay_journal::synthetic::Synthetic, u32), seen: &mut dyn FnMut(&replay_columnar::store::Store, i32)) {
    let writers = recorder_derive_framework::framework::Writers::new(Vec::new());
    let mut file = replay_journal::fixtures::writer(writers, replay_journal::fixtures::identity(b"territory take-up", 0), |_| {});
    file.start_run(1, replay_columnar::envelope::epoch::START, 0).unwrap();
    let mut synthetic = replay_journal::synthetic::Synthetic::new(1, 0).unwrap();
    for ordinal in 0..replay_columnar::envelope::UNIT_ORDINALS {
        write(&mut synthetic, ordinal);
        let recorded = ordinal < hours;
        synthetic.end_encoded(|manifest, sections| file.hour_seen(manifest, sections, &mut |store, hour| if recorded { seen(store, hour) })).unwrap().unwrap();
    }
}

fn transfers_taken_up_after(hours: u32, write: impl Fn(&mut replay_journal::synthetic::Synthetic, u32), stop: Option<usize>) -> Taken {
    use dataset::fold::{self, Hour};
    use dataset::source::{Listings, StoreInputs};
    let facts = facts();
    let instance = defaults();
    let dataset = &territory_transfers::DATASET;
    let tables: Vec<(TableId, Vec<usize>, bool)> = dataset
        .inputs
        .iter()
        .map(|input| {
            let mut columns: Vec<usize> = input.columns.iter().map(|name| fold::column(input.table, name)).collect();
            columns.sort_unstable();
            (input.table, columns, input.keyed)
        })
        .collect();
    let map: Vec<usize> = (0..tables.len()).collect();
    let fields: Vec<Vec<usize>> = tables.iter().map(|(_, columns, _)| columns.clone()).collect();
    let mut transfers = (dataset.open)(&instance, &facts);
    let mut inputs: Option<StoreInputs> = None;
    let mut before = Vec::new();
    let mut held: Option<(Listings, Vec<_>)> = None;
    let mut recorded = 0usize;
    let mut took = Vec::new();
    stores(hours, write, &mut |store, hour| {
        let first = recorded == 0;
        let rebuilt = first || inputs.is_none();
        let mut resumed = false;
        if rebuilt {
            let mut fresh = StoreInputs::new(store, &tables);
            before = vec![None; tables.len()];
            if let Some((listings, statuses)) = held.take() {
                fresh.restore(store, &listings).unwrap();
                before = statuses;
                resumed = true;
            }
            inputs = Some(fresh);
        }
        let held_inputs = inputs.as_mut().expect("inputs for the hour");
        if resumed {
            held_inputs.resumed_hour(store).unwrap();
        } else {
            held_inputs.hour(store, rebuilt).unwrap();
        }
        let at = Hour::stored(hour, first, held_inputs.inputs(), store, &map, &before).projecting(&fields);
        transfers.hour(&if resumed { at.resuming() } else { at });
        held_inputs.statuses(store, &mut before);
        let mut bytes = Vec::new();
        transfers.take(&mut bytes);
        if first || hour.rem_euclid(24) == 23 {
            transfers.take_day(&mut Vec::new());
        }
        let mut records = Vec::new();
        assert!(transfers.export(&mut |key, bytes| records.push((key, bytes.to_vec()))), "the territory transfers hand over their state");
        took.push((hour, bytes, records.clone()));
        recorded += 1;
        if stop == Some(recorded) {
            transfers = (dataset.open)(&instance, &facts);
            transfers.import(&records).unwrap_or_else(|why| panic!("hour {hour}: {why}"));
            held = Some((held_inputs.listings(), before.clone()));
            inputs = None;
        }
    });
    took
}

fn two_holders_of_one_slot_close_together(s: &mut replay_journal::synthetic::Synthetic, h: u32) {
    let tag_names: Vec<TagNameRow> = TAGS.iter().enumerate().map(|(i, tag)| TagNameRow { number: i as u32 + 1, tag: tag.as_bytes().to_vec() }).collect();
    snapshot(s, TableId::TagNames, &tag_names);
    let mut holders = vec![holder("ZQC", 3, 2, id(ORDINARY, 2))];
    if h < 6 {
        holders.push(holder("ZQB", 2, 4, id(ORDINARY, 6)));
        if h >= 2 {
            holders.push(holder("ZQA", 1, 4, id(ORDINARY, 5)));
        }
    }
    snapshot(s, TableId::TagHolders, &holders);
    snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: id(ORDINARY, 2), canonical_slot: 2 }]);
    snapshot(s, TableId::PeaceConferenceSpans, &Vec::<PeaceConferenceSpanRow>::new());
    snapshot(s, TableId::PeaceOutcomes, &Vec::<PeaceOutcomeRow>::new());
    snapshot(s, TableId::PeaceSettlements, &Vec::<PeaceSettlementRow>::new());
}

#[test]
fn territory_transfers_taken_up_at_any_hour_keep_the_holder_history_of_two_holders_of_one_slot_closed_in_one_hour() {
    let unbroken = transfers_taken_up_after(9, two_holders_of_one_slot_close_together, None);
    for stop in 1..unbroken.len() {
        let resumed = transfers_taken_up_after(9, two_holders_of_one_slot_close_together, Some(stop));
        for (kept, continued) in unbroken.iter().zip(&resumed) {
            assert!(kept == continued, "taken up after {stop} recorded hours: the territory transfers differ at hour {}", kept.0);
        }
    }
}

fn one_number_spelled_twice(s: &mut replay_journal::synthetic::Synthetic, h: u32, partly: TagHolderRow) {
    use replay_journal::synthetic::{Input, Sample};
    let tag_names: Vec<TagNameRow> = TAGS.iter().enumerate().map(|(i, tag)| TagNameRow { number: i as u32 + 2, tag: tag.as_bytes().to_vec() }).collect();
    snapshot(s, TableId::TagNames, &tag_names);
    match h {
        0 => snapshot(s, TableId::TagHolders, &[holder("ZQC", 3, 2, id(ORDINARY, 2))]),
        1 => s.table(TableId::TagHolders, Input::Snapshot { rows: &[partly], partial: Some(1), read: true, sample: Sample::FromReadBit }).unwrap(),
        _ => snapshot(s, TableId::TagHolders, &[holder("AAA", 1, 7, id(ORDINARY, 7)), holder("ZZZ", 1, 3, id(ORDINARY, 3)), holder("ZQC", 3, 2, id(ORDINARY, 2))]),
    }
    snapshot(s, TableId::CountryLinks, &[CountryLinkRow { id: id(ORDINARY, 2), canonical_slot: 2 }]);
    snapshot(s, TableId::PeaceConferenceSpans, &Vec::<PeaceConferenceSpanRow>::new());
    snapshot(s, TableId::PeaceOutcomes, &Vec::<PeaceOutcomeRow>::new());
    snapshot(s, TableId::PeaceSettlements, &Vec::<PeaceSettlementRow>::new());
}

#[test]
fn territory_transfers_spell_a_tag_number_two_holder_rows_spell_differently_alike_whichever_one_storage_held_first() {
    let first_aaa = transfers_taken_up_after(5, |s, h| one_number_spelled_twice(s, h, holder("AAA", 1, 7, id(ORDINARY, 7))), None);
    let first_zzz = transfers_taken_up_after(5, |s, h| one_number_spelled_twice(s, h, holder("ZZZ", 1, 3, id(ORDINARY, 3))), None);
    for (one, other) in first_aaa.iter().zip(&first_zzz) {
        assert!(one.2 == other.2, "hour {}: the same holders hand over another spelling for which one a partial read stored first", one.0);
    }
}

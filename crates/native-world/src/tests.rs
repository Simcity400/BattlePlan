use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::stream::Reading;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Registration, State};
use replay_data::rows::{AirForcePartRow, AirForceTotalRow, AirForceWingKindRow, AirForceWingSignatureRow, CountryDeployedManpowerRow, CountryGameScoreRow, CountryNukeTotalRow, CountryRow, LexicalTokenRow, NavyClassRow, NavyTotalRow, NukeRow, Recorded, TableId, TagHolderRow, TagNameRow, TerritoryTotalRow, VariantDefinitionRow, VariantStatsRow};
use timeline::Span;
use views::{OptionValue, Program, View};
use widget_data::model::{Cell, Column, Paint, RowKey, Table};
use widget_data::{Fixed, Reason, TextValue};

#[derive(Clone, Copy)]
struct Variant {
    stray: bool,
    world: bool,
    ids: u32,
}

const ORDINARY: Variant = Variant { stray: true, world: true, ids: 3000 };
const STRAY: u32 = 500;

fn tag(number: u32) -> String {
    format!("K{number:02}")
}

fn value(n: u32) -> Recorded<i64> {
    Recorded::Value(i64::from(n))
}

fn campaign(count: u32, hours: u32, variant: Variant) -> Campaign {
    let id = move |slot: u32| variant.ids + slot;
    let recording = recording(hours.div_ceil(720), |synthetic, h| {
        let number = |slot: u32| if slot == 5 && h >= 60 { count } else { slot };
        let holders: Vec<TagHolderRow> = (0..count).filter(|&slot| slot != 3 || !(30..50).contains(&h)).map(|slot| holder(&tag(number(slot)), number(slot), slot, id(slot))).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        let names: Vec<TagNameRow> = (0..=count).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(synthetic, TableId::TagNames, &names);
        let air: Vec<AirForceTotalRow> = (0..count)
            .filter(|&slot| slot != 4 || h % 50 < 40)
            .map(|slot| AirForceTotalRow { slot, roster_planes: if slot == 2 && (h / 10) % 3 == 1 { Recorded::NotRecorded } else { value((h + slot * 7) / 12 * 10 + slot) }, ..Default::default() })
            .collect();
        snapshot(synthetic, TableId::AirForceTotals, &air);
        let navy: Vec<NavyTotalRow> = (0..count)
            .filter(|&slot| slot != 6 || h % 60 < 45)
            .map(|slot| NavyTotalRow { slot, roster_ships: if slot == 1 && (h / 8) % 4 == 2 { Recorded::NotRecorded } else { value((h + slot * 5) / 18 + slot * 3) }, ..Default::default() })
            .collect();
        snapshot(synthetic, TableId::NavyTotals, &navy);
        let mut nukes: Vec<CountryNukeTotalRow> = (0..count)
            .filter(|&slot| slot != 7 || h >= 20)
            .map(|slot| CountryNukeTotalRow { country: id(slot), total: if slot == 0 && (h / 12) % 3 == 1 { Recorded::NotRecorded } else { value(slot / 3 + h / 40) }, ..Default::default() })
            .collect();
        if variant.stray {
            nukes.push(CountryNukeTotalRow { country: id(STRAY), total: value(9), ..Default::default() });
        }
        snapshot(synthetic, TableId::CountryNukeTotals, &nukes);
        let mut territory: Vec<TerritoryTotalRow> = (0..count)
            .map(|slot| TerritoryTotalRow { slot, controlled_states: if slot == 3 && (h / 15) % 2 == 1 { Recorded::NotRecorded } else { value(10 + slot + h / 30) }, ..Default::default() })
            .collect();
        if variant.world {
            territory.push(TerritoryTotalRow { slot: TerritoryTotalRow::WORLD, controlled_states: value(900 + h / 30), ..Default::default() });
        }
        snapshot(synthetic, TableId::TerritoryTotals, &territory);
        let mut countries: Vec<CountryRow> = (0..count)
            .map(|slot| CountryRow { id: id(slot), canonical_slot: slot, tag: tag(number(slot)).into_bytes(), political_power_raw: (slot != 2 || (h / 9) % 3 != 0).then(|| i64::from(h * (slot + 1)) * 25_000), ..Default::default() })
            .collect();
        if variant.stray {
            countries.push(CountryRow { id: id(STRAY), canonical_slot: STRAY, tag: b"KZZ".to_vec(), political_power_raw: Some(500_000), ..Default::default() });
        }
        snapshot(synthetic, TableId::Countries, &countries);
        let mut scores: Vec<CountryGameScoreRow> = (0..count).filter(|&slot| slot != 8 || h % 70 < 55).map(|slot| score(id(slot), slot, h)).collect();
        if variant.stray {
            scores.push(score(id(STRAY), 1, h));
        }
        snapshot(synthetic, TableId::CountryGameScores, &scores);
    });
    let last = i32::try_from(hours).unwrap() - 1;
    Campaign { facts: dataset::Facts::default(), recording, stretches: vec![(0, 0, 44), (0, 50, last)], span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

fn score(country: u32, slot: u32, h: u32) -> CountryGameScoreRow {
    let part = |scale: u32| value((h / 6 + slot * 3) * scale * 1000);
    let mut row = CountryGameScoreRow { country, army: part(170), navy: part(90), air: part(60), industry: part(250), land: part(40), total: part(320), ..Default::default() };
    if slot == 1 && (h / 10) % 2 == 1 {
        row.navy = Recorded::NotRecorded;
        row.navy_reason = CountryGameScoreRow::NO_LINK;
    }
    if slot == 2 && h >= 80 {
        row.total = Recorded::NotRecorded;
        row.total_reason = CountryGameScoreRow::INPUTS_INCOMPLETE;
    }
    row
}

fn defaults(registration: Registration) -> dataset::Instance {
    let descriptor = registration.descriptor();
    descriptor.instance(descriptor.defaults())
}

fn stored(registration: Registration, variant: Variant) -> dataset_fixtures::shapes::Hours {
    dataset_fixtures::folded(&campaign(12, 120, variant), registration, &defaults(registration))
}

fn keyed_by_holder_slot(registration: Registration) {
    assert_eq!(stored(registration, Variant { stray: false, ..ORDINARY }), stored(registration, ORDINARY), "{}: a row whose country id no slot holds is withheld, so it stores nothing", registration.name());
    rekeyed_by_holder_slot(registration);
}

fn rekeyed_by_holder_slot(registration: Registration) {
    assert_eq!(stored(registration, Variant { ids: 7000, ..ORDINARY }), stored(registration, ORDINARY), "{}: rows are keyed by the slot holding their id, so other ids held by the same slots store the same bytes", registration.name());
}

#[test]
fn navy_size_is_a_function_of_the_recording_and_pinned() {
    use dataset::country_series::Said;
    let navy = &crate::navy::NAVY;
    let chosen = |given: &[(&str, &str)]| crate::navy::series_for(&navy.instance(navy.params(given.iter().copied()).unwrap())).parts[0];
    assert_eq!(chosen(&[]).value, "roster_ships", "ships counted for the country holding the fleet by default, as the old view did");
    assert_eq!(chosen(&[("measure", "strength")]).value, "roster_strength_raw");
    assert_eq!(chosen(&[("ownership", "logical")]).value, "logical_ships");
    assert_eq!(chosen(&[("measure", "strength"), ("ownership", "logical")]).value, "logical_strength_raw");
    assert_eq!(chosen(&[]).said(Some(12), || None), Said::Value(1_200_000), "a ship count is held in hundred-thousandths, so it reads whole beside a hull strength");
    assert_eq!(chosen(&[("measure", "strength")]).said(Some(1_234_567), || None), Said::Value(1_234_567), "a hull strength is held as recorded");
    let race = crate::navy::RACE.options([("measure".to_owned(), OptionValue::Choice(std::sync::Arc::from("strength")))]).unwrap();
    assert_eq!(crate::navy::measured(&race).label, "Current Hull Strength (HP)");
}

#[test]
fn nuclear_arsenal_is_keyed_by_the_holder_slot_a_function_of_the_recording_and_pinned() {
    use dataset_fixtures::{Dark, Held};
    let registration = Registration::Stream(&crate::nuclear::DATASET);
    let instance = defaults(registration);
    let ordinary = campaign(12, 120, ORDINARY);
    let read = dataset_fixtures::series(&ordinary, registration, &instance);
    assert_eq!(read.at(10, 6), Held::Value(2), "slot 6 holds its recorded nuclear arsenal at hour 10");
    assert_eq!(read.at(10, 7), Held::Absent, "slot 7 has no row before hour 20");
    assert_eq!(read.at(10, u64::from(STRAY)), Held::Absent, "an id held by no slot is withheld");
    assert!(!read.keys(10).contains_key(&u64::from(STRAY)));
    assert!(matches!(read.at(15, 0), Held::Missing(why) if why.contains("not recorded")), "slot 0 not recorded keeps its reason: {:?}", read.at(15, 0));
    assert_eq!(read.at(25, 7), Held::Value(2), "slot 7 appears once recorded");
    assert_eq!(read.at(25, 3), Held::Value(1));
    assert_eq!(read.at(35, 3), Held::Absent, "slot 3 disappears while unheld in TagHolders");
    assert!(matches!(read.dark(47), Some(Dark::Gap(_))), "hours 45..=49 are a gap: {:?}", read.dark(47));
    assert!(matches!(read.at(47, 6), Held::Dark(Dark::Gap(_))));
    assert_eq!(read.at(55, 3), Held::Value(2), "slot 3 returns after the gap and holder recovery");
    let fixed = dataset_fixtures::fixed_campaign();
    let blind = dataset_fixtures::series(&fixed, registration, &instance);
    let recorded_hour = fixed.stretches[0].1;
    assert!(
        matches!(blind.at(recorded_hour, 0), Held::Dark(Dark::Blind(why)) if why.contains("not recorded")),
        "missing CountryNukeTotals blinds the hour by name: {:?}",
        blind.at(recorded_hour, 0)
    );
    keyed_by_holder_slot(registration);
}

#[test]
fn territory_never_shows_the_world_row_and_is_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Stream(&crate::territory::DATASET);
    assert_eq!(stored(registration, Variant { world: false, ..ORDINARY }), stored(registration, ORDINARY), "the recording's whole-world row is not a country, so it stores nothing");
}

#[test]
fn political_power_is_keyed_by_the_holder_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Stream(&crate::political_power::DATASET);
    keyed_by_holder_slot(registration);
}

#[test]
fn game_scores_are_keyed_by_the_holder_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::game_scores::DATASET);
    rekeyed_by_holder_slot(registration);
    assert_ne!(stored(registration, Variant { stray: false, ..ORDINARY }), stored(registration, ORDINARY), "a score whose id no slot holds is counted as not placed, so the table can say its ranking is incomplete");
}

fn not_recorded(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Value(widget_data::Value::NotRecorded(why)) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn a_score_part_not_recorded_keeps_its_reason_and_the_other_parts_their_values() {
    use crate::game_scores::{PARTS, cell, reading};
    let parts = [reading(Some(12_345_000), Some(0)), reading(Some(400_000), Some(i64::from(CountryGameScoreRow::NO_LINK))), reading(None, Some(i64::from(CountryGameScoreRow::NO_LINK))), reading(None, Some(0)), reading(None, Some(200)), reading(Some(0), Some(0))];
    let cells: Vec<Cell> = PARTS.iter().zip(parts).map(|(column, part)| cell(column, part)).collect();
    assert_eq!(cells[0].value().and_then(widget_data::Value::measured), Some(Fixed::new(12_345_000, 5).unwrap()), "a recorded score is in points, from hundred-thousandths");
    assert_eq!(cells[1].value().and_then(widget_data::Value::measured), Some(Fixed::new(400_000, 5).unwrap()), "a recorded value is shown, as the score's line shows it");
    assert_eq!(not_recorded(&cells[2]).as_deref(), Some("The navy score was not recorded"), "a part not recorded says why, from the row's own reason");
    assert_eq!(not_recorded(&cells[3]).as_deref(), Some("The air score was not recorded at this hour"), "a part not recorded without a reason says so");
    assert_eq!(not_recorded(&cells[4]).as_deref(), Some("The industry score was not recorded at this hour"), "a reason this version does not know is not invented");
    assert_eq!(cells[5].value().and_then(widget_data::Value::measured), Some(Fixed::new(0, 5).unwrap()), "a zero score is a value, not missing");
}

fn scores_state() -> State {
    use crate::game_scores::{PARTS, Part, cell};
    let mut state = dataset::Fold::shown(&crate::game_scores::GameScores::new()).clone();
    let known = |text: &str| Cell::Text(TextValue::from_option(Some(text), Reason::new("not recorded").unwrap()));
    let rows: [(&str, &str, [Part; 6]); 3] = [
        ("KAA#3", "Kandor", [Ok(30_000_000), Ok(10_000_000), Ok(5_000_000), Ok(15_000_000), Ok(7_000_000), Ok(1_000_000)]),
        ("KBB#5", "Brell", [Ok(50_000_000), Ok(20_000_000), Err(CountryGameScoreRow::NO_LINK), Ok(30_000_000), Ok(9_000_000), Ok(2_000_000)]),
        ("KCC#9", "Covet", [Ok(10_000_000), Ok(5_000_000), Ok(5_000_000), Ok(0), Ok(3_000_000), Ok(500_000)]),
    ];
    for (key, name, parts) in rows {
        let tag = key.split_once('#').map_or(key, |(tag, _)| tag);
        let mut cells = vec![known(name), Cell::Paint(Paint::Series(1)), Cell::Art(widget_data::Art::new(format!("flag-chain/1/{tag}"), tag)), known(tag)];
        cells.extend(PARTS.iter().zip(parts).map(|(column, part)| cell(column, part)));
        state.table.push(RowKey::from(key), cells).unwrap();
    }
    state
}

#[test]
fn the_game_score_table_ranks_countries_by_total_and_shows_a_part_not_recorded_with_its_reason() {
    let view = &crate::game_score::TABLE;
    let Program::Stamped(views::Stamped::Table(program)) = view.program else { panic!("the game score table is a table program") };
    let model = program(&view.options(Vec::new()).unwrap(), &scores_state(), &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["country", "total", "army", "navy", "air", "industry", "land"], "who, then the total and its parts");
    let total = model.column("total").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(total).unwrap(), widget_data::Direction::Descending)), "sorted by the total score, highest first");
    let row = |key: &str| model.rows().position(&RowKey::from(key)).unwrap();
    assert_eq!(model.rows().cell(row("KBB#5"), total).value().and_then(widget_data::Value::measured), Some(Fixed::new(50_000_000, 5).unwrap()), "the total in points");
    let navy = model.rows().cell(row("KBB#5"), model.column("navy").unwrap()).value().cloned();
    assert!(matches!(&navy, Some(widget_data::Value::NotRecorded(why)) if why.as_str() == "The navy score was not recorded"), "a part not recorded keeps its reason, never zero: {navy:?}");
    assert_eq!(model.len(), 3);
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KCC")]))]).unwrap();
    let model = program(&only, &scores_state(), &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    assert_eq!((model.len(), model.rows().key(0).as_str()), (1, "KCC#9"), "chosen countries replace the top rows");
    let follow = view.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from("KBB"))))]).unwrap();
    let followed = program(&follow, &scores_state(), &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    assert_eq!(followed.spec().followed, Some(RowKey::from("KBB#5")), "the followed tag names the row its slot holds, so that row is tinted and pinned");
    let unread = &model.rows().info(0).tips;
    assert!(matches!(&unread[0].figure, widget_models::table::TipFigure::Text(TextValue::NotRecorded(_))), "a faction not read is not recorded: {unread:?}");
    assert!(unread.len() == 2 && matches!(&unread[1].figure, widget_models::table::TipFigure::Value(widget_data::Value::NotRecorded(_), _)), "multipliers not read are not recorded in one line, never one: {unread:?}");

    let mut multipliers = dataset::Fold::shown(&crate::score_multipliers::Multipliers::new()).clone();
    let raw = [100_000, 150_000, 50_000, 125_000, 0, 200_000];
    multipliers.table.push(RowKey::from("multipliers"), raw.iter().map(|&r| Cell::Value(widget_data::Value::known(Fixed::new(r, 5).unwrap()))).collect::<Vec<_>>()).unwrap();
    let mut members = Table::new(vec![Column::new(dataset::factions::FACTION.key, ""), Column::new(dataset::factions::FACTION_NAME.key, "")]);
    let known = |text: &str| Cell::Text(TextValue::from_option(Some(text), Reason::new("not recorded").unwrap()));
    for (country, faction, name) in [("KAA#3", "faction#7", "Northern Pact"), ("KCC#9", "faction#7", "Northern Pact")] {
        members.push(RowKey::from(country), vec![known(faction), known(name)]).unwrap();
    }
    let sides = [views::Side::Read(Arc::new(multipliers)), views::Side::Read(Arc::new(State::new(members)))];
    let beside = views::Beside::new(view.beside(), &sides);
    let model = program(&view.options(Vec::new()).unwrap(), &scores_state(), &views::Population::default(), &beside, 9).unwrap();
    let tips = &model.rows().info(row_of(&model, "KAA#3")).tips;
    let labels: Vec<&str> = tips.iter().map(|line| &*line.label).collect();
    assert_eq!(labels, ["Faction"], "the row tip gives the faction; the recorded multipliers sit on the score heads");
    let heads: Vec<&str> = model.columns().iter().skip(2).map(|c| &*c.label).collect();
    assert_eq!(heads, ["Total Score", "Army \u{d7}1.5", "Navy \u{d7}0.5", "Air \u{d7}1.25", "Industry \u{d7}0", "Land \u{d7}2"], "each head carries its recorded multiplier unless it is 1, a zero one included");
    assert_eq!(tips[0].figure, widget_models::table::TipFigure::Text(TextValue::from_option(Some("Northern Pact"), Reason::new("not recorded").unwrap())), "the faction at the hour");
    let alone = &model.rows().info(row_of(&model, "KBB#5")).tips[0].figure;
    assert!(matches!(alone, widget_models::table::TipFigure::Text(TextValue::Known(text)) if text.as_str() == "No faction"), "a country in no faction: {alone:?}");
    assert!(model.rows().info(0).group.is_none(), "rows are not grouped until asked");

    let by_faction = view.options([("factions".to_owned(), OptionValue::Toggle(true))]).unwrap();
    let model = program(&by_faction, &scores_state(), &views::Population::default(), &beside, 9).unwrap();
    let group = |key: &str| model.rows().info(row_of(&model, key)).group.map(|g| (&*model.spec().groups[usize::from(g)].key, model.spec().groups[usize::from(g)].order));
    assert_eq!(group("KAA#3"), Some(("faction#7", 7)));
    assert_eq!(group("KCC#9"), group("KAA#3"), "members of one faction share its group");
    assert_eq!(group("KBB#5"), Some(("no-faction", i64::MAX)), "countries in no faction come last, as in the old table");
}

fn row_of(model: &widget_models::table::TableModel, key: &str) -> usize {
    model.rows().position(&RowKey::from(key)).unwrap()
}

struct Hours {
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

fn three_countries(last: i32) -> Hours {
    let mut out = dataset::stream_out::SeriesOut::new("no row");
    let hours: Vec<(i32, Vec<u8>)> = (0..=last)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            out.set(3, Reading::Value(30));
            out.set(5, Reading::Value(20));
            out.set(9, Reading::Value(10));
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

fn slice(source: &mut Hours, last: i32) -> views::Slice {
    let read = dataset::chart_read::read(source, None, 0, last, 0).unwrap();
    let window = views::Window::new(views::Base::Series(Box::new(read)), 0, last, Vec::new());
    views::Slice { window, through: last }
}

fn labels() -> Arc<State> {
    let mut t = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in [("KAA#3", "Kandor", 4), ("KBB#5", "Brell", 6), ("KCC#9", "Covet", 8)] {
        let tag = key.split_once('#').map_or(key, |(tag, _)| tag);
        let known = |text: &str| TextValue::from_option(Some(text), Reason::new("not recorded").unwrap());
        let art = Cell::Art(widget_data::Art::new(format!("flag-chain/1/{tag}"), tag));
        t.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, Cell::Text(known(tag))]).unwrap();
    }
    Arc::new(State::new(t))
}

const LINE_VIEWS: &[(&View, Option<&View>, u8)] = &[
    (&crate::lines::NAVY_LINES, Some(&crate::navy::RACE), crate::navy::DECIMALS),
    (&crate::lines::NUCLEAR_LINES, None, 0),
    (&crate::lines::TERRITORY_LINES, Some(&crate::territory::RACE), 0),
    (&crate::lines::POLITICAL_POWER_LINES, None, 5),
];

fn race_at_the_playhead(race: &'static View, lines: &View, decimals: u8) {
    use dataset::level::{Held, RECORDED};
    assert_eq!((race.kind, race.view, race.title, race.label, race.family), (lines.kind, "race", lines.title, "Race", views::Family::Bars), "{}: the race is a view of the line chart's kind", lines.kind);
    assert_eq!(race.reads.iter().take(2).map(|read| read.dataset.name).collect::<Vec<_>>(), [lines.reads[0].dataset.name, "world.countries"], "{}: the race reads the line chart's series at the playhead, with the labels beside it", lines.kind);
    assert_eq!(race.hosted(), Ok(()), "{}", race.kind);
    let held: BTreeMap<u64, Held> = [(RECORDED, Held::Value(1)), (3, Held::Value(30)), (5, Held::Value(20)), (9, Held::Value(10))].into();
    let sides = [views::Side::Read(labels())];
    let state = views::series::label_state(&views::series::state(race.reads[0].dataset, &held), &views::Beside::new(race.beside(), &sides));
    let options = race.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let model = match race.program {
        Program::Bars(bind) => widget_models::bars::project_population(&bind(&options), &state.table, &widget_models::bars::Population::default(), 10).unwrap(),
        Program::BarsAt(project) => project(&options, &state, &views::Population::default(), &views::Beside::new(race.beside(), &sides), 10).unwrap(),
        _ => panic!("{} race is a bars view", race.kind),
    };
    let keys: Vec<&str> = model.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!((&keys[..2], model.spec.0.top), (&["KAA#3", "KBB#5"][..], Some(2)), "{}: the two highest countries at the playhead lead, keyed by their labels, and the Top says a tile draws two", race.kind);
    let (value, name) = (model.rows.column(widget_models::bars::col::VALUE).unwrap(), model.rows.column(widget_models::bars::col::NAME).unwrap());
    assert_eq!(model.rows.cell(0, value).value().and_then(widget_data::Value::measured), Some(Fixed::new(30, decimals).unwrap()), "{}: the stored number is read at the dataset's scale", race.kind);
    assert!(matches!(model.rows.cell(0, name), Cell::Text(text) if text.text().map(|t| t.as_str()) == Some("Kandor")), "{}: a bar is named by the country in its slot", race.kind);
}

#[test]
fn every_country_line_view_and_its_race_name_the_countries_from_the_labels_and_show_the_top_countries() {
    let mut source = three_countries(10);
    let slice = slice(&mut source, 10);
    let sides = [views::Side::Read(Arc::new(dataset::testing::holders_of(&labels(), 0)))];
    for &(view, race, decimals) in LINE_VIEWS {
        if let Some(race) = race {
            race_at_the_playhead(race, view, decimals);
        }
        let Program::TimeChart(stepping) = view.program else { panic!("{} is a line chart", view.kind) };
        assert_eq!(view.reads[1].dataset.name, "world.holders", "{} reads the holders beside its series", view.kind);
        let options = view.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
        let model = (stepping.project)(&options, &slice, &views::Beside::new(view.beside(), &sides), 10).unwrap();
        let keys: Vec<&str> = model.keys().map(RowKey::as_str).collect();
        assert_eq!(keys, ["KAA", "KBB"], "{}: the two highest countries at the playhead", view.kind);
        let name = model.name(&RowKey::from("KAA")).and_then(TextValue::text).map(|t| t.as_str().to_owned());
        assert_eq!(name.as_deref(), Some("Kandor"), "{}: a line is a country, named as itself", view.kind);
        let at = match model.answer(&RowKey::from("KAA"), 10) {
            Some(widget_models::time_chart::Answer::At { value, .. }) => value.measured(),
            other => panic!("{}: no reading at the playhead: {other:?}", view.kind),
        };
        assert_eq!(at, Some(Fixed::new(30, decimals).unwrap()), "{}: the stored number is read at the dataset's scale", view.kind);
    }

    let power = &crate::lines::POLITICAL_POWER_LINES;
    let Program::TimeChart(stepping) = power.program else { panic!("political power is a line chart") };
    let beside = views::Beside::new(power.beside(), &sides);
    let drawn = |options: Vec<(String, OptionValue)>| (stepping.project)(&power.options(options).unwrap(), &slice, &beside, 10).unwrap();
    let kandor = || ("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KAA")]));
    let one = drawn(vec![kandor()]);
    assert!(one.spec().area, "one country's political power is shaded by default");
    assert_eq!(one.spec().format, widget_data::Format::Number(widget_data::NumberFormat::new(0)), "whole points by default, as the old chart showed");
    let plain = drawn(vec![kandor(), ("area".to_owned(), OptionValue::Toggle(false)), ("decimals".to_owned(), OptionValue::Count(Some(2)))]);
    assert!(!plain.spec().area, "Area fill switched off");
    assert_eq!(plain.spec().format, widget_data::Format::Number(widget_data::NumberFormat::new(2)), "two decimals chosen");
    let two = drawn(vec![("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KAA"), Arc::from("KBB")]))]);
    assert!(!two.spec().area, "area fill shades a single country's line only");
}

#[test]
fn nuclear_arsenal_race_projects_from_baked_series_and_countries_labels() {
    use dataset::level::{Held, RECORDED};
    let view = &crate::nuclear::RACE;
    assert_eq!((view.kind, view.view, view.group), ("nuclear-arsenal", "race", "Research"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::BarsAt(race) = view.program else { panic!("nuclear-arsenal/race is a per-hour bars view") };

    let ordinary = campaign(12, 120, ORDINARY);
    let nukes_reg = Registration::Stream(&crate::nuclear::DATASET);
    let nukes_inst = defaults(nukes_reg);
    let countries_reg = Registration::Chain(&dataset::countries::DATASET);
    let countries_inst = defaults(countries_reg);
    let baked_series = dataset_fixtures::series(&ordinary, nukes_reg, &nukes_inst);
    let baked_countries = dataset_fixtures::states(&ordinary, countries_reg, &countries_inst);

    let state_at = |hour: i32| {
        let mut map: BTreeMap<u64, Held> = baked_series.keys(hour).clone();
        if let Some(dark) = baked_series.dark(hour) {
            map.insert(RECORDED, Held::Dark(dark.clone()));
        } else {
            map.insert(RECORDED, Held::Value(1));
        }
        let raw = views::series::state(&crate::nuclear::NUCLEAR, &map);
        let side = views::Side::Read(Arc::new(baked_countries[&hour].clone()));
        let sides = [side];
        let beside = views::Beside::new(view.beside(), &sides);
        views::series::label_state(&raw, &beside)
    };

    let types_reg = Registration::Chain(&crate::nuclear_types::DATASET);
    let types = dataset_fixtures::states(&nuclear_mix_campaign(12, 120, ORDINARY, true), types_reg, &defaults(types_reg));
    let project_with = |hour: i32, entries: Vec<(String, OptionValue)>| {
        let s = state_at(hour);
        let pop = dataset::rows::population(&s);
        let sides = [views::Side::Read(Arc::new(baked_countries[&hour].clone())), views::Side::Read(Arc::new(types[&hour].clone()))];
        let options = view.options(entries).unwrap();
        (s.clone(), race(&options, &s, &pop, &views::Beside::new(view.beside(), &sides), hour))
    };
    let top = || vec![("top".to_owned(), OptionValue::Count(Some(12)))];
    let project = |hour: i32| {
        let mut off = top();
        off.push(("split".to_owned(), OptionValue::Toggle(false)));
        project_with(hour, off)
    };

    let (s10, m10) = project(10);
    assert_eq!(s10.missing, None);
    let m10 = m10.unwrap();
    let val_col = m10.rows.column(widget_models::bars::col::VALUE).unwrap();
    let k06 = m10.rows.position(&RowKey::from("K06#6")).expect("slot 6 present with its tag#slot key");
    assert_eq!(m10.rows.cell(k06, val_col).value(), Some(&widget_data::Value::known(Fixed::integer(2))));
    let type_parts: Vec<String> = types[&10].table.columns().iter().filter(|c| c.key.starts_with(dataset::catalogue::PART)).map(|c| c.label.to_string()).collect();
    let unsplit_facts: Vec<String> = m10.rows.columns().iter().filter(|c| c.key.starts_with(widget_models::bars::col::FACT)).map(|c| c.label.to_string()).collect();
    assert!(!type_parts.is_empty());
    assert_eq!(unsplit_facts, type_parts, "with the weapon types not shown, a bar's hover still lists each type");
    assert!(m10.rows.position(&RowKey::from("K07#7")).is_none(), "slot 7 has no row at hour 10");
    assert!(m10.rows.rows().iter().all(|r| !r.key.as_str().ends_with(&format!("#{STRAY}"))), "stray id is withheld");

    let (_, m15) = project(15);
    let m15 = m15.unwrap();
    let k00 = m15.rows.position(&RowKey::from("K00#0")).expect("slot 0 present at hour 15");
    assert!(matches!(m15.rows.cell(k00, val_col).value(), Some(widget_data::Value::NotRecorded(why)) if why.as_str().contains("not recorded")), "missing count keeps its reason");

    let (_, m35) = project(35);
    let m35 = m35.unwrap();
    assert!(m35.rows.position(&RowKey::from("K03#3")).is_none(), "slot 3 absent while unheld in TagHolders");

    let s47 = state_at(47);
    assert!(s47.missing.is_some(), "gap hour 47 is refused with the darkness reason");
    assert!(s47.table.is_empty());

    let (_, split) = project_with(10, top());
    let split = split.unwrap();
    let value = split.rows.column(widget_models::bars::col::VALUE).unwrap();
    let flash = split.rows.columns().iter().position(|c| &*c.label == "Flash core").expect("a segment per weapon type, named from the recording");
    let sun = split.rows.columns().iter().position(|c| &*c.label == "Sun core").expect("Sun core segment");
    let k06 = split.rows.position(&RowKey::from("K06#6")).unwrap();
    assert_eq!(split.rows.cell(k06, value).value(), Some(&widget_data::Value::known(Fixed::integer(2))), "the bar is still the recorded total");
    let k11 = split.rows.position(&RowKey::from("K11#11")).unwrap();
    assert_eq!((integer(split.rows.cell(k11, flash)), integer(split.rows.cell(k11, sun))), (Some(12), Some(0)), "split into its recorded weapon types");
    let unnamed = split.rows.columns().iter().position(|c| &*c.label == crate::nuclear_types::UNNAMED).expect("a type the game does not name keeps its own segment");
    assert_eq!(integer(split.rows.cell(k06, unnamed)), Some(4));
    let (_, early) = project_with(25, top());
    let early = early.unwrap();
    let k04 = early.rows.position(&RowKey::from("K04#4")).expect("a total with no weapon-type rows still races");
    let early_flash = early.rows.columns().iter().position(|c| &*c.label == "Flash core").unwrap();
    assert!(not_recorded(early.rows.cell(k04, early_flash)).is_some(), "its types are not recorded, never zero");
    let whole = project(10).1.unwrap();
    assert!(whole.rows.columns().iter().filter(|c| !c.key.starts_with(widget_models::bars::col::FACT)).all(|c| &*c.label != "Flash core"), "with the split off the bars are whole stockpiles");
    assert!(whole.rows.columns().iter().any(|c| c.key.starts_with(widget_models::bars::col::FACT) && &*c.label == "Flash core"), "and each type's count is in the hover");

    let mut zeros = (*state_at(10)).clone();
    let at = zeros.table.column(crate::nuclear::NUKES.key).unwrap();
    for row in 0..zeros.table.len() {
        zeros.table.set(row, at, Cell::Value(widget_data::Value::Zero));
    }
    let pop = dataset::rows::population(&zeros);
    let sides = [views::Side::Read(Arc::new(baked_countries[&10].clone())), views::Side::Read(Arc::new(types[&10].clone()))];
    let none = race(&view.options(top()).unwrap(), &zeros, &pop, &views::Beside::new(view.beside(), &sides), 10).unwrap();
    assert_eq!((none.rows.len(), none.spec.0.empty.as_ref().map(|e| (e.label().to_owned(), e.why().cloned()))), (0, Some(("No Nuclear Weapons".to_owned(), Some(widget_data::body::Why::dated(format!("Every Country \u{b7} {}", widget_data::date::format_day(10))))))), "a race no country holds a place names what it counts, and its quiet line gives the scope and date, typed as dated so an expanded state never adds the date again");
}

fn part_of(state: &State, part: Option<&str>) -> Option<(String, Cell, Cell)> {
    let t = &state.table;
    let (at, name, value) = (t.column("part")?, t.column("name")?, t.column("value")?);
    (0..t.len()).find(|&i| (match t.cell(i, at) {
        Cell::Text(text) => text.text().map(|t| t.as_str()),
        _ => None,
    }) == part).map(|i| (t.rows()[i].key.as_str().to_owned(), t.cell(i, name).clone(), t.cell(i, value).clone()))
}

fn integer(cell: &Cell) -> Option<i128> {
    cell.value().and_then(widget_data::Value::exact).map(Fixed::units)
}

#[test]
fn territory_share_is_the_world_whole_and_each_countrys_part_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::territory_share::DATASET);
    let instance = defaults(registration);
    let states = dataset_fixtures::states(&campaign(12, 120, ORDINARY), registration, &instance);
    let at10 = &states[&10];
    assert_eq!(at10.missing, None);
    assert_eq!(at10.table.len(), 13, "the world's whole and one part for each of the twelve countries");
    let (key, _, whole) = part_of(at10, None).expect("the whole is the world's row");
    assert_eq!((key.as_str(), integer(&whole)), ("world", Some(900)), "the whole is the recorded whole-world count");
    assert_eq!(part_of(at10, Some("K06#6")).map(|(key, _, value)| (key, integer(&value))), Some(("world/K06#6".to_owned(), Some(16))), "a part is the country's recorded count, keyed by its holder slot");
    let (_, _, unread) = part_of(&states[&20], Some("K03#3")).expect("slot 3 keeps its part while its count is not recorded");
    assert!(not_recorded(&unread).is_some_and(|why| why.contains("not recorded")), "a count not recorded keeps its reason, never zero: {unread:?}");
    let (_, name, value) = part_of(&states[&35], Some("#3")).expect("slot 3 keeps its part while no tag names it");
    assert_eq!(integer(&value), Some(14), "an unnamed slot keeps its recorded count");
    assert!(matches!(&name, Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == crate::territory_share::NO_TAG), "an unnamed slot says why it has no name: {name:?}");
    assert!(states[&47].missing.is_some(), "hours 45..=49 are a gap");
    assert!(part_of(&states[&65], Some("K12#5")).is_some(), "slot 5 is named by the tag it holds after hour 60");
    let mut placeholder = campaign(12, 120, ORDINARY);
    let mut identities = dataset::Identities::default();
    identities.known(0, 119);
    identities.vacant("K11", 0);
    placeholder.facts.identities = std::sync::Arc::new(identities);
    let vacant = &dataset_fixtures::states(&placeholder, registration, &instance)[&10];
    assert!(vacant.table.rows().iter().all(|row| !row.key.as_str().ends_with("#11")), "a dynamic slot the game has not given a country is no part of the world, named or not");
    let worldless = dataset_fixtures::states(&campaign(12, 120, Variant { world: false, ..ORDINARY }), registration, &instance);
    let (_, _, whole) = part_of(&worldless[&10], None).expect("the whole stays without a world row");
    assert!(not_recorded(&whole).is_some_and(|why| why.contains("whole world was not recorded")), "no world row leaves the whole not recorded, never a sum: {whole:?}");
    let fixed = dataset_fixtures::fixed_campaign();
    let blind = dataset_fixtures::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Territory totals are")), "missing TerritoryTotals refuses the hour by name: {:?}", recorded.missing);
    rekeyed_by_holder_slot(registration);
}

fn share_state(rows: &[(Option<&str>, &str, Option<i64>)]) -> State {
    use dataset::parts::Row;
    let mut state = dataset::Fold::shown(&crate::territory_share::TerritoryShare::new()).clone();
    for &(part, name, value) in rows {
        let value = value.map_or_else(|| widget_data::Value::NotRecorded(Reason::new("not read").unwrap()), |v| widget_data::Value::known(Fixed::integer(i128::from(v))));
        let paint = part.map(|_| Paint::Series(1));
        let row = Row { owner: "world", parent: None, part, name: TextValue::from_option(Some(name), Reason::new("no name").unwrap()), paint, art: None, value, composition: None };
        state.table.push(row.key(), row.cells()).unwrap();
    }
    state
}

fn shares(state: &State) -> (Option<i128>, Vec<(String, Option<i128>)>) {
    let every = crate::territory_share::SHARE.options([("top".to_owned(), views::OptionValue::Count(None))]).unwrap();
    let model = crate::territory_share::share_with(&every, state, &views::Beside::NONE, 9).unwrap();
    let value = model.rows.column(widget_models::breakdown::col::VALUE).unwrap();
    let parts = model.rows.rows().iter().map(|row| (row.key.as_str().to_owned(), row.cells[value].value().and_then(widget_data::Value::exact).map(Fixed::units))).collect();
    (model.spec.0.whole.exact().map(Fixed::units), parts)
}

#[test]
fn the_territory_share_is_each_countrys_part_of_the_world_with_the_land_no_country_holds() {
    let owned = |pairs: &[(&str, Option<i128>)]| pairs.iter().map(|&(key, value)| (key.to_owned(), value)).collect::<Vec<_>>();
    let all = share_state(&[(None, "World", Some(12)), (Some("KAA#1"), "Kandor", Some(6)), (Some("KBB#2"), "Brell", Some(1)), (Some("#3"), "", Some(0)), (Some("KCC#4"), "Covet", Some(2))]);
    assert_eq!(shares(&all), (Some(12), owned(&[("KAA#1", Some(6)), ("KCC#4", Some(2)), ("KBB#2", Some(1)), ("unheld", Some(3))])), "countries by size, a country holding none left out, and the land no country holds is the world less the countries");
    let unread = share_state(&[(None, "World", Some(12)), (Some("KAA#1"), "Kandor", Some(6)), (Some("KBB#2"), "Brell", None)]);
    assert_eq!(shares(&unread), (Some(12), owned(&[("KAA#1", Some(6)), ("KBB#2", None)])), "no land is claimed unheld while a country's count is not recorded, and that country keeps its part");
    let worldless = share_state(&[(None, "World", None), (Some("KAA#1"), "Kandor", Some(6))]);
    assert_eq!(shares(&worldless), (None, owned(&[("KAA#1", Some(6))])), "the world not recorded leaves the whole unknown and keeps each recorded country");
    let model = crate::territory_share::share(&all, 9).unwrap();
    assert_eq!((model.spec.0.form, &*model.spec.0.label), (widget_models::breakdown::Form::Parts, "Controlled"), "the share is drawn in the parts form");
    assert_eq!(model.spec.0.unit.as_deref(), Some("States"));
    let keys: Vec<&str> = model.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys.last(), Some(&crate::territory_share::REST_OF_WORLD), "by default the top ten and the remainder: {keys:?}");
    let top_one = |follow: &str| {
        let options = crate::territory_share::SHARE.options([("top".to_owned(), views::OptionValue::Count(Some(1))), ("follow".to_owned(), views::OptionValue::Country(Some(std::sync::Arc::from(follow))))]).unwrap();
        let model = crate::territory_share::share_with(&options, &all, &views::Beside::NONE, 9).unwrap();
        let value = model.rows.column(widget_models::breakdown::col::VALUE).unwrap();
        model.rows.rows().iter().map(|row| (row.key.as_str().to_owned(), row.cells[value].value().and_then(widget_data::Value::exact).map(Fixed::units))).collect::<Vec<_>>()
    };
    assert_eq!(top_one("KCC"), owned(&[("KAA#1", Some(6)), ("KCC#4", Some(2)), (crate::territory_share::REST_OF_WORLD, Some(4))]), "the selected country ranked outside the top is drawn after it, before the rest of the world");
    assert_eq!(top_one("KAA"), owned(&[("KAA#1", Some(6)), (crate::territory_share::REST_OF_WORLD, Some(6))]), "inside the top it keeps its rank and is not drawn twice");
    let occupied = crate::territory_share::SHARE.options([("rule".to_owned(), views::OptionValue::Choice(std::sync::Arc::from("occupied")))]).unwrap();
    let model = crate::territory_share::share_with(&occupied, &all, &views::Beside::NONE, 9).unwrap();
    assert_eq!(&*model.spec.0.label, "Occupied");

    let view = &crate::territory_share::SHARE;
    assert_eq!((view.kind, view.view, view.title, view.label), ("territory", "share", "Territory", "Share"), "the old app's kind, view, title and label");
    assert_eq!(view.hosted(), Ok(()));
}

#[test]
fn the_baked_territory_share_counts_the_land_no_country_holds_against_the_world() {
    let registration = Registration::Chain(&crate::territory_share::DATASET);
    let states = dataset_fixtures::states(&campaign(12, 120, ORDINARY), registration, &defaults(registration));
    let (whole, parts) = shares(&states[&10]);
    let held: i128 = (0..12).map(|slot| 10 + slot).sum();
    assert_eq!(whole, Some(900));
    assert_eq!(parts.len(), 13, "twelve countries and the land no country holds");
    assert_eq!(parts[0], ("K11#11".to_owned(), Some(21)), "the largest country first");
    assert_eq!(parts.last(), Some(&("unheld".to_owned(), Some(900 - held))), "the world less every country's count");
    let (_, parts) = shares(&states[&20]);
    assert_eq!(parts.last(), Some(&("K03#3".to_owned(), None)), "a country not recorded comes last, and no land is claimed unheld");
}

struct MixDefs;

impl dataset::definitions::DefinitionSource for MixDefs {
    fn idea(&self, _: &str) -> Result<Option<dataset::definitions::Idea>, String> {
        Ok(None)
    }

    fn idea_category(&self, _: &str) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn decision(&self, _: &str) -> Result<Option<dataset::definitions::Decision>, String> {
        Ok(None)
    }

    fn focus(&self, _: &str) -> Result<Option<dataset::definitions::Focus>, String> {
        Ok(None)
    }

    fn faction_template(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<String>, String> {
        Ok(None)
    }

    fn faction_goal(&self, _: &str, _: &mut dataset::definitions::TokenOf<'_>) -> Result<Option<dataset::definitions::Goal>, String> {
        Ok(None)
    }

    fn leader_trait(&self, _: u32) -> Result<Option<dataset::definitions::LeaderTrait>, String> {
        Ok(None)
    }

    fn operation(&self, _: &str) -> Result<Option<dataset::definitions::Operation>, String> {
        Ok(None)
    }

    fn air_archetype_order(&self, archetype: &str) -> Result<Option<u32>, String> {
        Ok(match archetype {
            "zq_skyblade" => Some(0),
            "zq_cloudram" => Some(1),
            _ => None,
        })
    }

    fn sub_unit(&self, token: &str) -> Result<Option<dataset::definitions::SubUnit>, String> {
        Ok(match token {
            "zq_skiff" => Some(dataset::definitions::SubUnit { group: None, order: 0, naval: Ok(true), naval_order: Some(0), requirements: Vec::new(), role: role(0b10, &["zq_screen"]) }),
            "zq_dreadhull" => Some(dataset::definitions::SubUnit { group: None, order: 1, naval: Ok(true), naval_order: Some(1), requirements: Vec::new(), role: role(0b101, &["zq_capital", "zq_line"]) }),
            _ => None,
        })
    }

    fn digest(&self, _: &mut dataset::definitions::Hasher) {}
}

fn role(mask: u64, names: &[&str]) -> Result<dataset::definitions::Role, String> {
    Ok(dataset::definitions::Role { mask, names: names.iter().map(|name| (*name).to_owned()).collect() })
}

fn mix_names() -> dataset::Names {
    let mut names = dataset::Names::default();
    names.insert("zq_skyblade", "Skyblade");
    names.insert("zq_cloudram", "Cloudram");
    names.insert("zq_skiff", "Skiff");
    names.insert("zq_dreadhull", "Dreadhull");
    names.insert("zq_screen", "Screen");
    names.insert("zq_capital", "Capital");
    names.insert("nuclear_bomb", "Flash core");
    names.insert("thermonuclear_bomb", "Sun core");
    names
}

fn air_mix_campaign(count: u32, hours: u32, variant: Variant, include_parts: bool) -> Campaign {
    let id = move |slot: u32| variant.ids + slot;
    let recording = recording(hours.div_ceil(720), |synthetic, h| {
        let number = |slot: u32| if slot == 5 && h >= 60 { count } else { slot };
        let holders: Vec<TagHolderRow> = (0..count).filter(|&slot| slot != 3 || !(30..50).contains(&h)).map(|slot| holder(&tag(number(slot)), number(slot), slot, id(slot))).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        let names: Vec<TagNameRow> = (0..=count).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(synthetic, TableId::TagNames, &names);
        let tokens = [
            LexicalTokenRow { token: 10, literal: b"zq_skyblade".to_vec() },
            LexicalTokenRow { token: 11, literal: b"zq_cloudram".to_vec() },
            LexicalTokenRow { token: 12, literal: b"zq_glider".to_vec() },
        ];
        snapshot(synthetic, TableId::LexicalTokens, &tokens);
        let defs = [
            VariantDefinitionRow { id: 101, equipment_token: 10, archetype_token: 10, ..Default::default() },
            VariantDefinitionRow { id: 102, equipment_token: 10, archetype_token: 10, ..Default::default() },
            VariantDefinitionRow { id: 103, equipment_token: 11, archetype_token: 11, ..Default::default() },
            VariantDefinitionRow { id: 104, equipment_token: 12, archetype_token: 12, ..Default::default() },
        ];
        snapshot(synthetic, TableId::VariantDefinitions, &defs);
        let step = h / 20;
        let mut air = Vec::new();
        let mut parts = Vec::new();
        let mut wings = Vec::new();
        for slot in 0..count {
            let total = match slot {
                0 => value(30 + step * 3),
                1 => value(0),
                2 if (h / 10) % 3 == 1 => Recorded::NotRecorded,
                2 => value(18 + step),
                4 => value(25),
                5 => value(40),
                6 => value(15),
                7 => value(20),
                8 => value(14),
                _ => value(10 + slot + step),
            };
            let (roster_wings, effective_planes, effective_wings) = match slot {
                0 => (value(3), value(99), value(3)),
                6 => (value(1), value(0), value(0)),
                _ => (value(0), value(0), value(0)),
            };
            air.push(AirForceTotalRow { slot, roster_planes: total, roster_wings, effective_planes, effective_wings });
            match slot {
                0 => wings.extend([
                    AirForceWingKindRow { slot, ownership: 0, signature: 1, wings: 2 },
                    AirForceWingKindRow { slot, ownership: 0, signature: 2, wings: 1 },
                    AirForceWingKindRow { slot, ownership: 1, signature: 1, wings: 3 },
                ]),
                6 => wings.push(AirForceWingKindRow { slot, ownership: 0, signature: 9, wings: 1 }),
                _ => {}
            }
            match slot {
                0 => {
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(101), planes: value(12 + step) });
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(102), planes: value(8 + step) });
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(103), planes: value(10 + step) });
                    parts.push(AirForcePartRow { slot, ownership: 1, variant: Some(103), planes: value(99) });
                }
                1 | 4 => {}
                2 => {
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(101), planes: value(18 + step) });
                }
                5 => {
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(101), planes: value(30) });
                }
                6 => {
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: None, planes: value(10) });
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(999), planes: value(5) });
                }
                7 => {
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(101), planes: value(10) });
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(103), planes: Recorded::NotRecorded });
                }
                8 => {
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(104), planes: value(14) });
                }
                _ => {
                    parts.push(AirForcePartRow { slot, ownership: 0, variant: Some(101), planes: value(10 + slot + step) });
                }
            }
        }
        snapshot(synthetic, TableId::AirForceTotals, &air);
        if include_parts {
            snapshot(synthetic, TableId::AirForceParts, &parts);
            snapshot(synthetic, TableId::AirForceWingKinds, &wings);
            let signatures = [
                AirForceWingSignatureRow { number: 1, variants: AirForceWingSignatureRow::encode(&[101, 102]) },
                AirForceWingSignatureRow { number: 2, variants: AirForceWingSignatureRow::encode(&[101, 103]) },
            ];
            snapshot(synthetic, TableId::AirForceWingSignatures, &signatures);
            let deployed: Vec<CountryDeployedManpowerRow> = (0..count).filter(|&slot| slot != 2).map(|slot| CountryDeployedManpowerRow { slot, air: Recorded::Value(1_000 + i32::try_from(slot).unwrap()), ..Default::default() }).collect();
            snapshot(synthetic, TableId::CountryDeployedManpower, &deployed);
            let cost = |variant: u64, raw: i64| {
                let mut values = [None; 10];
                values[VariantStatsRow::BUILD_COST_IC] = Some(raw);
                VariantStatsRow { variant, values, ..Default::default() }
            };
            snapshot(synthetic, TableId::VariantStats, &[cost(101, 100_000), cost(102, 200_000), cost(103, 50_000)]);
        }
    });
    let last = i32::try_from(hours).unwrap() - 1;
    let stretches = if last >= 50 { vec![(0, 0, 44), (0, 50, last)] } else { vec![(0, 0, last)] };
    let facts = dataset::Facts {
        names: Arc::new(mix_names()),
        definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(MixDefs))),
        ..dataset::Facts::default()
    };
    Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn air_force_parts_groups_variants_by_archetype_checks_reconciliation_and_is_pinned() {
    let registration = Registration::Chain(&crate::air_force_parts::DATASET);
    let instance = defaults(registration);
    let ordinary = air_mix_campaign(12, 120, ORDINARY, true);
    let states = dataset_fixtures::states(&ordinary, registration, &instance);
    let at10 = &states[&10];
    assert_eq!(at10.missing, None);
    let col = |key: &str| at10.table.column(key).unwrap_or_else(|| panic!("missing column {key}"));
    let part_keys: Vec<&str> = at10.table.columns().iter().filter(|c| c.key.starts_with(dataset::catalogue::PART)).map(|c| &*c.key).collect();
    assert_eq!(
        part_keys,
        ["part:zq_skyblade", "part:zq_cloudram", "part:zq_glider", "part::not-identified", "part::variant/999"],
        "air parts follow sub-unit content order (skyblade before cloudram), then uncatalogued and unidentified last"
    );
    assert_eq!(&*at10.table.columns()[col("part:zq_skyblade")].label, "Skyblade");
    assert_eq!(&*at10.table.columns()[col("part:zq_cloudram")].label, "Cloudram");
    assert_eq!(&*at10.table.columns()[col("part:zq_glider")].label, "zq_glider", "an aircraft type the localisation has no entry for is its key, as the game shows it");
    assert_eq!(&*at10.table.columns()[col("part::not-identified")].label, crate::air_force_parts::UNIDENTIFIED_LABEL);
    assert_eq!(&*at10.table.columns()[col("part::variant/999")].label, crate::air_force_parts::UNAVAILABLE);
    let row = |key: &str| at10.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key}"));
    let k00 = row("K00#0");
    assert_eq!(integer(at10.table.cell(k00, col("planes"))), Some(30));
    assert_eq!(integer(at10.table.cell(k00, col("part:zq_skyblade"))), Some(20), "two variants sharing an archetype sum into one part column");
    assert_eq!(integer(at10.table.cell(k00, col("part:zq_cloudram"))), Some(10), "effective-ownership rows are excluded from roster mix");
    assert_eq!(at10.table.cell(k00, col("composition")), &Cell::Empty);
    let k01 = row("K01#1");
    assert_eq!(integer(at10.table.cell(k01, col("planes"))), Some(0));
    assert_eq!(integer(at10.table.cell(k01, col("part:zq_skyblade"))), Some(0), "a zero total with no part rows is zero across parts, not missing");
    assert_eq!(at10.table.cell(k01, col("composition")), &Cell::Empty);
    let k04 = row("K04#4");
    assert_eq!(integer(at10.table.cell(k04, col("planes"))), Some(25));
    assert!(not_recorded(at10.table.cell(k04, col("part:zq_skyblade"))).is_some_and(|why| why.contains("not recorded")), "missing breakdown leaves parts not recorded");
    assert!(matches!(at10.table.cell(k04, col("composition")), Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == crate::air_force_parts::NOT_SPLIT));
    let k05 = row("K05#5");
    assert_eq!(integer(at10.table.cell(k05, col("planes"))), Some(40));
    assert!(not_recorded(at10.table.cell(k05, col("part:zq_skyblade"))).is_some_and(|why| why.contains("reconcile")), "unreconciled breakdown withholds parts with reason");
    assert!(matches!(at10.table.cell(k05, col("composition")), Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == crate::air_force_parts::NOT_RECONCILED));
    let k06 = row("K06#6");
    assert_eq!(integer(at10.table.cell(k06, col("part::not-identified"))), Some(10));
    assert_eq!(integer(at10.table.cell(k06, col("part::variant/999"))), Some(5));
    let k07 = row("K07#7");
    assert_eq!(integer(at10.table.cell(k07, col("part:zq_skyblade"))), Some(10));
    assert!(not_recorded(at10.table.cell(k07, col("part:zq_cloudram"))).is_some_and(|why| why.contains("not recorded")));
    let at15 = &states[&15];
    let k02 = at15.table.position(&RowKey::from("K02#2")).unwrap();
    assert!(not_recorded(at15.table.cell(k02, at15.table.column("planes").unwrap())).is_some());
    assert!(states[&35].table.position(&RowKey::from("K03#3")).is_none(), "unheld slot is omitted and counted unplaced");
    assert_eq!(states[&35].population.unplaced, 1);
    assert!(states[&47].missing.is_some(), "gap hour is refused");
    assert!(states[&65].table.position(&RowKey::from("K12#5")).is_some(), "tag change on slot 5 rekeys the row");
    let no_parts = dataset_fixtures::states(&air_mix_campaign(12, 24, ORDINARY, false), registration, &instance);
    let unsplit = &no_parts[&10];
    assert_eq!(unsplit.missing, None, "missing AirForceParts keeps the country totals");
    assert!(unsplit.population.breakdown.as_ref().is_some_and(|why| why.as_str() == "This was not recorded at this hour"), "missing AirForceParts refuses the breakdown by name: {:?}", unsplit.population.breakdown);
    assert!(unsplit.table.columns().iter().all(|c| !c.key.starts_with(dataset::catalogue::PART)), "refused breakdown emits no part columns");
    let fixed = dataset_fixtures::fixed_campaign();
    let blind = dataset_fixtures::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Air force totals are")));
    let rekeyed = dataset_fixtures::folded(&air_mix_campaign(12, 120, Variant { ids: 7000, ..ORDINARY }, true), registration, &instance);
    assert_eq!(rekeyed, dataset_fixtures::folded(&ordinary, registration, &instance), "air.force-parts is keyed by holder slot");
}

#[test]
fn air_force_size_mix_projects_shares_from_baked_parts_and_matches_its_widget() {
    let view = &crate::air_force_parts::MIX;
    let lines = &crate::lines::AIR_FORCE_LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group, view.family), (lines.kind, "mix", lines.title, "Mix", "Air", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Bars(bind_fn) = view.program else { panic!("air-force-size/mix is a bars view") };
    let registration = Registration::Chain(&crate::air_force_parts::DATASET);
    let states = dataset_fixtures::states(&air_mix_campaign(12, 120, ORDINARY, true), registration, &defaults(registration));
    let at10 = &states[&10];
    let pop = dataset::rows::population(at10);
    let bars_pop = widget_models::bars::Population { refused: pop.refused, unplaced: pop.unplaced, breakdown: pop.breakdown };
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(12)))]).unwrap();
    let model = widget_models::bars::project_population(&bind_fn(&options), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.spec.0.form, widget_models::bars::Form::Shares);
    let skyblade = model.rows.columns().iter().position(|c| &*c.label == "Skyblade").expect("Skyblade part column");
    let cloudram = model.rows.columns().iter().position(|c| &*c.label == "Cloudram").expect("Cloudram part column");
    let whole = model.rows.column(widget_models::bars::col::WHOLE).unwrap();
    let k00 = model.rows.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(model.rows.cell(k00, whole)), Some(30));
    assert_eq!(integer(model.rows.cell(k00, skyblade)), Some(20));
    assert_eq!(integer(model.rows.cell(k00, cloudram)), Some(10));
    let k05 = model.rows.position(&RowKey::from("K05#5")).unwrap();
    assert_eq!(integer(model.rows.cell(k05, whole)), Some(40));
    assert!(not_recorded(model.rows.cell(k05, skyblade)).is_some_and(|why| why.contains("reconcile")));
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K06")]))]).unwrap();
    let model = widget_models::bars::project_population(&bind_fn(&only), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.rows.len(), 1);
    assert_eq!(model.rows.rows()[0].key.as_str(), "K06#6");
}

fn air_force_instance(measure: &str, ownership: &str) -> dataset::Instance {
    let descriptor = &crate::air_force_parts::AIR_FORCE_PARTS;
    descriptor.instance(descriptor.params([("measure", measure), ("ownership", ownership)]).unwrap())
}

#[test]
fn air_force_parts_count_wings_or_planes_for_the_roster_owner_or_the_country_they_fight_for() {
    let registration = Registration::Chain(&crate::air_force_parts::DATASET);
    let mix = air_mix_campaign(12, 120, ORDINARY, true);
    let read = |measure: &str, ownership: &str| dataset_fixtures::states(&mix, registration, &air_force_instance(measure, ownership)).remove(&10).unwrap();
    let cell = |state: &State, row: &str, column: &str| {
        let at = state.table.column(column).unwrap_or_else(|| panic!("missing column {column}"));
        state.table.cell(state.table.position(&RowKey::from(row)).unwrap_or_else(|| panic!("missing row {row}")), at).clone()
    };
    let label = |state: &State, column: &str| state.table.columns()[state.table.column(column).unwrap_or_else(|| panic!("missing column {column}"))].label.to_string();

    let wings = read("wings", "roster");
    assert_eq!(wings.missing, None);
    assert_eq!(integer(&cell(&wings, "K00#0", "planes")), Some(3), "the roster owner's air wings");
    assert_eq!(integer(&cell(&wings, "K00#0", "part:zq_skyblade")), Some(2), "a wing whose recorded composition is all of one archetype is a wing of that archetype");
    assert_eq!(integer(&cell(&wings, "K00#0", "part::mixed/zq_skyblade+zq_cloudram")), Some(1), "a wing of two archetypes is a mixed wing");
    assert_eq!(label(&wings, "part::mixed/zq_skyblade+zq_cloudram"), "Mixed types: Skyblade / Cloudram");
    assert_eq!(cell(&wings, "K00#0", "composition"), Cell::Empty);
    assert_eq!(integer(&cell(&wings, "K06#6", "part::composition/9")), Some(1), "a wing whose composition is not recorded stays its own part");
    assert_eq!(label(&wings, "part::composition/9"), crate::air_force_parts::UNAVAILABLE);

    let fights_for = read("wings", "effective");
    assert_eq!(integer(&cell(&fights_for, "K00#0", "planes")), Some(3), "the wings fighting for the country");
    assert_eq!(integer(&cell(&fights_for, "K00#0", "part:zq_skyblade")), Some(3), "only the wings of the chosen ownership are split");

    let planes = read("planes", "effective");
    assert_eq!(integer(&cell(&planes, "K00#0", "planes")), Some(99), "the aircraft fighting for the country");
    assert_eq!(integer(&cell(&planes, "K00#0", "part:zq_cloudram")), Some(99), "the aircraft parts of the chosen ownership");
    assert_eq!(cell(&planes, "K00#0", "composition"), Cell::Empty);
}

#[test]
fn air_force_manpower_and_equipment_value_are_read_per_country_and_say_by_name_why_one_is_not_recorded() {
    let registration = Registration::Chain(&crate::air_force_parts::DATASET);
    let mix = air_mix_campaign(12, 120, ORDINARY, true);
    let read = |campaign: &Campaign, measure: &str, ownership: &str| dataset_fixtures::states(campaign, registration, &air_force_instance(measure, ownership)).remove(&10).unwrap();
    let cell = |state: &State, row: &str, column: &str| {
        let at = state.table.column(column).unwrap_or_else(|| panic!("missing column {column}"));
        state.table.cell(state.table.position(&RowKey::from(row)).unwrap_or_else(|| panic!("missing row {row}")), at).clone()
    };
    let says = |state: &State, row: &str, what: &str| not_recorded(&cell(state, row, "planes")).is_some_and(|why| why.contains(what));

    let manpower = read(&mix, "manpower", "roster");
    assert_eq!(integer(&cell(&manpower, "K00#0", "planes")), Some(1_000), "the air force's manpower, as CountryDeployedManpower.air records it");
    assert!(says(&manpower, "K02#2", "Deployed manpower was not recorded"));
    assert!(manpower.table.columns().iter().all(|c| !c.key.starts_with(dataset::catalogue::PART)), "manpower has no parts");
    assert_eq!(manpower.population.breakdown.as_ref().map(|why| why.as_str()), Some(crate::air_force_parts::MANPOWER_PARTS), "and the views are told why by name");
    assert!(says(&read(&mix, "manpower", "effective"), "K00#0", crate::air_force_parts::MANPOWER_FIGHTS_FOR));
    let older = read(&air_mix_campaign(12, 24, ORDINARY, false), "manpower", "roster");
    assert!(says(&older, "K00#0", "Air force manpower is not recorded at this hour"), "a recording without CountryDeployedManpower says so: {:?}", cell(&older, "K00#0", "planes"));

    let value = read(&mix, "equipment", "roster");
    assert_eq!(integer(&cell(&value, "K00#0", "planes")), Some(33), "12 aircraft at 1 IC, 8 at 2 IC and 10 at 0.5 IC");
    assert_eq!((integer(&cell(&value, "K00#0", "part:zq_skyblade")), integer(&cell(&value, "K00#0", "part:zq_cloudram"))), (Some(28), Some(5)), "the value splits by aircraft type");
    assert!(says(&value, "K06#6", crate::air_force_parts::UNIDENTIFIED_DESIGN), "an unidentified design makes the total not recorded");
    assert!(says(&value, "K07#7", "not recorded"), "an aircraft count that is not recorded leaves the value not recorded");
    assert!(says(&value, "K08#8", "IC cost of design 104"), "a design whose cost is not recorded is named: {:?}", cell(&value, "K08#8", "planes"));
    assert!(says(&value, "K05#5", "reconcile"), "aircraft that do not reconcile with the total are not valued");
}

#[test]
fn air_force_size_views_pass_the_chosen_count_and_the_race_splits_bars_by_aircraft_type() {
    let chosen = |view: &'static View, split: bool| {
        let mut given = vec![("measure".to_owned(), OptionValue::Choice(Arc::from("wings"))), ("ownership".to_owned(), OptionValue::Choice(Arc::from("effective")))];
        if split {
            given.push(("split".to_owned(), OptionValue::Toggle(true)));
        }
        view.options(given).unwrap()
    };
    for view in [&crate::air_force::RACE, &crate::air_force_parts::MIX, &crate::lines::AIR_FORCE_LINES] {
        assert_eq!(view.hosted(), Ok(()), "{}", view.id());
        let sources = view.sources(&chosen(view, false)).unwrap();
        assert_eq!((sources[0].params.get("measure"), sources[0].params.get("ownership")), (Some("wings"), Some("effective")), "{} reads the count it was given", view.id());
        let defaults = view.sources(&view.options([]).unwrap()).unwrap();
        assert_eq!((defaults[0].params.get("measure"), defaults[0].params.get("ownership")), (Some("planes"), Some("roster")), "{} counts planes for the roster owner by default", view.id());
    }
    let race = &crate::air_force::RACE;
    let Program::Bars(bind) = race.program else { panic!("air-force-size/race is a bars view") };
    let registration = Registration::Chain(&crate::air_force_parts::DATASET);
    let options = chosen(race, true);
    let at10 = dataset_fixtures::states(&air_mix_campaign(12, 120, ORDINARY, true), registration, &race.sources(&options).unwrap()[0]).remove(&10).unwrap();
    let model = widget_models::bars::project_population(&bind(&options), &at10.table, &widget_models::bars::Population::default(), 10).unwrap();
    let k00 = model.rows.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(model.rows.cell(k00, model.rows.column(widget_models::bars::col::VALUE).unwrap())), Some(3));
    let skyblade = model.rows.columns().iter().position(|c| &*c.label == "Skyblade").expect("the split race has a part per aircraft type");
    assert_eq!(integer(model.rows.cell(k00, skyblade)), Some(3));
    let unsplit = chosen(race, false);
    let model = widget_models::bars::project_population(&bind(&unsplit), &at10.table, &widget_models::bars::Population::default(), 10).unwrap();
    assert!(model.rows.columns().iter().all(|c| &*c.label != "Skyblade"), "the race binds only its total unless split");
    let manpower = race.options([("measure".to_owned(), OptionValue::Choice(Arc::from("manpower"))), ("split".to_owned(), OptionValue::Toggle(true))]).unwrap();
    assert!(!manpower.toggle("split"), "manpower has no parts, so the race offers no split");
}

#[test]
fn air_force_lines_split_each_country_by_aircraft_type_for_every_measure_with_parts() {
    let view = &crate::lines::AIR_FORCE_LINES;
    let Program::TimeChart(stepping) = view.program else { panic!("air-force-size/lines is a line chart") };
    let registration = Registration::Chain(&crate::air_force_parts::DATASET);
    let campaign = air_mix_campaign(12, 120, ORDINARY, true);
    let hour = 10;
    let mut countries = Table::new(dataset::countries::COUNTRIES.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, name, paint) in [("K00#0", "Kay Zero", 0), ("K07#7", "Kay Seven", 1)] {
        let known = |text: &str| TextValue::from_option(Some(text), Reason::new("not recorded").unwrap());
        countries.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), Cell::Empty, Cell::Text(known(&key[..3]))]).unwrap();
    }
    let holders = Arc::new(dataset::testing::holders_of(&State::new(countries), 0));
    let draw = |given: Vec<(&str, OptionValue)>| {
        let mut given: Vec<(String, OptionValue)> = given.into_iter().map(|(name, value)| (name.to_owned(), value)).collect();
        given.push(("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K00"), Arc::from("K07")])));
        let options = view.options(given).unwrap();
        let instance = view.sources(&options).unwrap().remove(0);
        let mut read = dataset_fixtures::chart(&campaign, registration, &instance, 0, hour, 0);
        let gains: Vec<(i32, views::Gain)> = std::mem::take(&mut read.gains)
            .into_iter()
            .map(|g| {
                let at = match &g {
                    dataset::chart_read::Gain::Hour { hour, .. } => *hour,
                    dataset::chart_read::Gain::Closed { bucket } => i32::try_from(*bucket + 1).unwrap_or(i32::MAX),
                };
                (at, views::Gain::Series(g))
            })
            .collect();
        let slice = views::Slice { window: views::Window::new(views::Base::Series(Box::new(read)), 0, hour, gains), through: hour };
        let sides = [views::Side::Read(Arc::clone(&holders)), views::Side::Read(Arc::new(dataset_fixtures::states(&campaign, registration, &instance).remove(&hour).unwrap()))];
        (stepping.project)(&options, &slice, &views::Beside::new(view.beside(), &sides), hour).unwrap()
    };
    let parts = |model: &widget_models::time_chart::TimeChartModel, tag: &str| {
        model
            .parts_of(&RowKey::from(tag))
            .map(|k| {
                let name = model.name(k).and_then(TextValue::text).map_or_else(String::new, |t| t.as_str().to_owned());
                let value = match model.answer(k, hour) {
                    Some(widget_models::time_chart::Answer::Listed { value: widget_data::Value::NotRecorded(why), .. }) => Err(why.as_str().to_owned()),
                    Some(widget_models::time_chart::Answer::At { value, .. }) => value.measured().ok_or_else(|| format!("{value:?}")),
                    other => Err(format!("{other:?}")),
                };
                (name, model.paint(k), value)
            })
            .collect::<Vec<_>>()
    };
    let split = |measure: &str| vec![("measure", OptionValue::Choice(Arc::from(measure))), ("split", OptionValue::Toggle(true))];

    let planes = draw(split("planes"));
    assert!(planes.spec().split && planes.spec().measure.as_ref() == "Aircraft", "{:?}", planes.spec());
    assert_eq!(
        parts(&planes, "K00"),
        [("Skyblade".to_owned(), Paint::Series(0), Ok(Fixed::integer(20))), ("Cloudram".to_owned(), Paint::Series(1), Ok(Fixed::integer(10)))],
        "a country's aircraft by type under its line, the largest type across the chart first, named from the recording's localisation"
    );
    let k07 = parts(&planes, "K07");
    assert_eq!((k07[0].0.as_str(), &k07[0].2), ("Skyblade", &Ok(Fixed::integer(10))));
    assert!(matches!(&k07[1], (name, _, Err(why)) if name == "Cloudram" && why.contains("not recorded")), "a type whose aircraft were not recorded is not recorded, saying why: {k07:?}");

    let wings = draw(split("wings"));
    assert_eq!(parts(&wings, "K00").into_iter().map(|(name, _, value)| (name, value)).collect::<Vec<_>>(), [("Skyblade".to_owned(), Ok(Fixed::integer(2))), ("Mixed types: Skyblade / Cloudram".to_owned(), Ok(Fixed::integer(1)))], "air wings split by the aircraft types they fly");

    let value = draw(split("equipment"));
    assert_eq!(parts(&value, "K00").into_iter().map(|(name, _, value)| (name, value)).collect::<Vec<_>>(), [("Skyblade".to_owned(), Ok(Fixed::integer(28))), ("Cloudram".to_owned(), Ok(Fixed::integer(5)))], "the equipment value splits by aircraft type");
    let k07 = parts(&value, "K07");
    assert!(matches!(k07.as_slice(), [(name, _, Err(why))] if name == dataset::parts::UNSPLIT_NAME && why.contains("not recorded")), "a country whose value is not recorded lists its parts as not recorded, saying why: {k07:?}");

    let manpower = draw(split("manpower"));
    assert!(!manpower.spec().split && !manpower.has_parts(), "manpower has no parts, so it offers no Split and lists none");
}

fn navy_mix_campaign(count: u32, hours: u32, variant: Variant, include_classes: bool) -> Campaign {
    let id = move |slot: u32| variant.ids + slot;
    let recording = recording(hours.div_ceil(720), |synthetic, h| {
        let number = |slot: u32| if slot == 5 && h >= 60 { count } else { slot };
        let holders: Vec<TagHolderRow> = (0..count).filter(|&slot| slot != 3 || !(30..50).contains(&h)).map(|slot| holder(&tag(number(slot)), number(slot), slot, id(slot))).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        let names: Vec<TagNameRow> = (0..=count).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(synthetic, TableId::TagNames, &names);
        let tokens = [
            LexicalTokenRow { token: 20, literal: b"zq_skiff".to_vec() },
            LexicalTokenRow { token: 21, literal: b"zq_dreadhull".to_vec() },
            LexicalTokenRow { token: 22, literal: b"zq_ironbarge".to_vec() },
        ];
        snapshot(synthetic, TableId::LexicalTokens, &tokens);
        let step = h / 24;
        let mut navy = Vec::new();
        let mut classes = Vec::new();
        for slot in 0..count {
            let total = match slot {
                0 => value(18 + step * 2),
                1 => value(0),
                2 if (h / 10) % 3 == 1 => Recorded::NotRecorded,
                2 => value(12 + step),
                4 => value(9),
                5 => value(20),
                6 => value(7),
                7 => value(5),
                _ => value(4 + slot + step),
            };
            let held = |n: i64| Recorded::Value(n);
            navy.push(match slot {
                0 => NavyTotalRow { slot, roster_ships: total, roster_strength_raw: held(150_000_000), logical_ships: held(55), logical_strength_raw: held(42_000_000), ..Default::default() },
                _ => NavyTotalRow { slot, roster_ships: total, ..Default::default() },
            });
            match slot {
                0 => {
                    classes.push(NavyClassRow { slot, ownership: 0, class: 20, ships: i64::from(12 + step), strength_raw: held(100_000_000) });
                    classes.push(NavyClassRow { slot, ownership: 0, class: 21, ships: i64::from(6 + step), strength_raw: held(50_000_000) });
                    classes.push(NavyClassRow { slot, ownership: 1, class: 21, ships: 55, strength_raw: held(42_000_000) });
                }
                1 | 4 => {}
                2 => {
                    classes.push(NavyClassRow { slot, ownership: 0, class: 20, ships: i64::from(12 + step), strength_raw: Recorded::NotRecorded });
                }
                5 => {
                    classes.push(NavyClassRow { slot, ownership: 0, class: 20, ships: 15, strength_raw: Recorded::NotRecorded });
                }
                6 => {
                    classes.push(NavyClassRow { slot, ownership: 0, class: 999, ships: 7, strength_raw: Recorded::NotRecorded });
                }
                7 => {
                    classes.push(NavyClassRow { slot, ownership: 0, class: 22, ships: 5, strength_raw: Recorded::NotRecorded });
                }
                _ => {
                    classes.push(NavyClassRow { slot, ownership: 0, class: 20, ships: i64::from(4 + slot + step), strength_raw: Recorded::NotRecorded });
                }
            }
        }
        snapshot(synthetic, TableId::NavyTotals, &navy);
        if include_classes {
            snapshot(synthetic, TableId::NavyClasses, &classes);
        }
    });
    let last = i32::try_from(hours).unwrap() - 1;
    let stretches = if last >= 50 { vec![(0, 0, 44), (0, 50, last)] } else { vec![(0, 0, last)] };
    let facts = dataset::Facts {
        names: Arc::new(mix_names()),
        definitions: Arc::new(dataset::definitions::Definitions::with_source(Arc::new(MixDefs))),
        ..dataset::Facts::default()
    };
    Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn navy_classes_names_ship_classes_checks_reconciliation_and_is_pinned() {
    let registration = Registration::Chain(&crate::navy_classes::DATASET);
    let instance = defaults(registration);
    let ordinary = navy_mix_campaign(12, 120, ORDINARY, true);
    let states = dataset_fixtures::states(&ordinary, registration, &instance);
    let at10 = &states[&10];
    assert_eq!(at10.missing, None);
    let col = |key: &str| at10.table.column(key).unwrap_or_else(|| panic!("missing column {key}"));
    let part_keys: Vec<&str> = at10.table.columns().iter().filter(|c| c.key.starts_with(dataset::catalogue::PART)).map(|c| &*c.key).collect();
    assert_eq!(
        part_keys,
        ["part:class:zq_skiff", "part:class:zq_dreadhull", "part:class:zq_ironbarge", "part::ship/999"],
        "navy classes follow sub-unit content order (skiff before dreadhull), then uncatalogued and unresolved last"
    );
    assert_eq!(&*at10.table.columns()[col("part:class:zq_skiff")].label, "Skiff");
    assert_eq!(&*at10.table.columns()[col("part:class:zq_dreadhull")].label, "Dreadhull");
    assert_eq!(&*at10.table.columns()[col("part:class:zq_ironbarge")].label, "zq_ironbarge", "a ship class the localisation has no entry for is its key, as the game shows it");
    assert_eq!(&*at10.table.columns()[col("part::ship/999")].label, crate::navy_classes::UNAVAILABLE);
    let row = |key: &str| at10.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key}"));
    let k00 = row("K00#0");
    assert_eq!(integer(at10.table.cell(k00, col("ships"))), Some(18));
    assert_eq!(integer(at10.table.cell(k00, col("part:class:zq_skiff"))), Some(12));
    assert_eq!(integer(at10.table.cell(k00, col("part:class:zq_dreadhull"))), Some(6), "logical-ownership rows are excluded from roster mix");
    assert_eq!(at10.table.cell(k00, col("composition")), &Cell::Empty);
    let k01 = row("K01#1");
    assert_eq!(integer(at10.table.cell(k01, col("ships"))), Some(0));
    assert_eq!(integer(at10.table.cell(k01, col("part:class:zq_skiff"))), Some(0));
    assert_eq!(at10.table.cell(k01, col("composition")), &Cell::Empty);
    let k04 = row("K04#4");
    assert!(not_recorded(at10.table.cell(k04, col("part:class:zq_skiff"))).is_some_and(|why| why.contains("not recorded")));
    assert!(matches!(at10.table.cell(k04, col("composition")), Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == crate::air_force_parts::NOT_SPLIT));
    let k05 = row("K05#5");
    assert!(not_recorded(at10.table.cell(k05, col("part:class:zq_skiff"))).is_some_and(|why| why.contains("reconcile")));
    assert!(matches!(at10.table.cell(k05, col("composition")), Cell::Text(TextValue::NotRecorded(why)) if why.as_str() == crate::air_force_parts::NOT_RECONCILED));
    let k06 = row("K06#6");
    assert_eq!(integer(at10.table.cell(k06, col("part::ship/999"))), Some(7));
    let k07 = row("K07#7");
    assert_eq!(integer(at10.table.cell(k07, col("part:class:zq_ironbarge"))), Some(5));
    let descriptor = registration.descriptor();
    let other = |given: &[(&str, &str)]| dataset_fixtures::states(&ordinary, registration, &descriptor.instance(descriptor.params(given.iter().copied()).unwrap()));
    let hull = other(&[("measure", "strength")]);
    let hull10 = &hull[&10];
    let hull_col = |key: &str| hull10.table.column(key).unwrap_or_else(|| panic!("missing column {key}"));
    let hull_k00 = hull10.table.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(hull10.table.cell(hull_k00, hull_col("ships")).value().and_then(widget_data::Value::exact), Some(Fixed::new(150_000_000, 5).unwrap()), "the hull strength of the fleets the country holds");
    assert_eq!(hull10.table.cell(hull_k00, hull_col("part:class:zq_skiff")).value().and_then(widget_data::Value::exact), Some(Fixed::new(100_000_000, 5).unwrap()));
    assert_eq!(hull10.table.cell(hull10.table.position(&RowKey::from("K01#1")).unwrap(), hull_col("ships")).value().and_then(widget_data::Value::exact), Some(Fixed::new(0, 5).unwrap()), "a country with no ships holds no hull strength");
    let assigned = other(&[("ownership", "logical")]);
    let assigned10 = &assigned[&10];
    let assigned_col = |key: &str| assigned10.table.column(key).unwrap_or_else(|| panic!("missing column {key}"));
    let assigned_k00 = assigned10.table.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(assigned10.table.cell(assigned_k00, assigned_col("ships"))), Some(55), "ships counted for the country the fleet is assigned to");
    assert_eq!(integer(assigned10.table.cell(assigned_k00, assigned_col("part:class:zq_dreadhull"))), Some(55), "only the assigned country's class rows make its mix");
    let roles = other(&[("grouping", "type")]);
    let roles10 = &roles[&10];
    let role_parts: Vec<(&str, &str)> = roles10.table.columns().iter().filter(|c| c.key.starts_with(dataset::catalogue::PART)).map(|c| (&*c.key, &*c.label)).collect();
    assert_eq!(
        role_parts,
        [
            ("part:type:2", "Screen"),
            ("part:type:5", "Capital / zq_line"),
            ("part::role/zq_ironbarge", crate::navy_classes::UNAVAILABLE),
            ("part::ship/999", crate::navy_classes::UNAVAILABLE),
        ],
        "grouped by role, each part is the classes sharing the content's unit categories, named by each category (an unlocalised one by its key), in content order"
    );
    let roles_col = |key: &str| roles10.table.column(key).unwrap_or_else(|| panic!("missing column {key}"));
    let roles_k00 = roles10.table.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!((integer(roles10.table.cell(roles_k00, roles_col("part:type:2"))), integer(roles10.table.cell(roles_k00, roles_col("part:type:5")))), (Some(12), Some(6)));
    let mix = &crate::navy_classes::MIX;
    assert!(mix.options.iter().any(|spec| spec.name == "grouping" && spec.label == "Group By"), "the mix offers the old Group by choice");
    let by_role = mix.options([("grouping".to_owned(), views::OptionValue::Choice("type".into()))]).unwrap();
    assert_eq!(mix.sources(&by_role).unwrap()[0], descriptor.instance(descriptor.params([("grouping", "type")]).unwrap()), "Role reads the dataset grouped by role");
    let at15 = &states[&15];
    let k02 = at15.table.position(&RowKey::from("K02#2")).unwrap();
    assert!(not_recorded(at15.table.cell(k02, at15.table.column("ships").unwrap())).is_some());
    assert!(states[&35].table.position(&RowKey::from("K03#3")).is_none());
    assert_eq!(states[&35].population.unplaced, 1);
    assert!(states[&47].missing.is_some());
    assert!(states[&65].table.position(&RowKey::from("K12#5")).is_some());
    let no_classes = dataset_fixtures::states(&navy_mix_campaign(12, 24, ORDINARY, false), registration, &instance);
    let unsplit = &no_classes[&10];
    assert_eq!(unsplit.missing, None);
    assert!(unsplit.population.breakdown.as_ref().is_some_and(|why| why.as_str() == "This was not recorded at this hour"), "{:?}", unsplit.population.breakdown);
    assert!(unsplit.table.columns().iter().all(|c| !c.key.starts_with(dataset::catalogue::PART)));
    let fixed = dataset_fixtures::fixed_campaign();
    let blind = dataset_fixtures::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Navy totals are")));
    let rekeyed = dataset_fixtures::folded(&navy_mix_campaign(12, 120, Variant { ids: 7000, ..ORDINARY }, true), registration, &instance);
    assert_eq!(rekeyed, dataset_fixtures::folded(&ordinary, registration, &instance), "naval.navy-classes is keyed by holder slot");
}

#[test]
fn navy_size_mix_projects_shares_from_baked_classes_and_matches_its_widget() {
    let view = &crate::navy_classes::MIX;
    let lines = &crate::lines::NAVY_LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group, view.family), (lines.kind, "mix", lines.title, "Mix", "Navy", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Bars(bind_fn) = view.program else { panic!("navy-size/mix is a bars view") };
    let registration = Registration::Chain(&crate::navy_classes::DATASET);
    let states = dataset_fixtures::states(&navy_mix_campaign(12, 120, ORDINARY, true), registration, &defaults(registration));
    let at10 = &states[&10];
    let pop = dataset::rows::population(at10);
    let bars_pop = widget_models::bars::Population { refused: pop.refused, unplaced: pop.unplaced, breakdown: pop.breakdown };
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(12)))]).unwrap();
    let model = widget_models::bars::project_population(&bind_fn(&options), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.spec.0.form, widget_models::bars::Form::Shares);
    let skiff = model.rows.columns().iter().position(|c| &*c.label == "Skiff").expect("Skiff part column");
    let dreadhull = model.rows.columns().iter().position(|c| &*c.label == "Dreadhull").expect("Dreadhull part column");
    let whole = model.rows.column(widget_models::bars::col::WHOLE).unwrap();
    let k00 = model.rows.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(model.rows.cell(k00, whole)), Some(18));
    assert_eq!(integer(model.rows.cell(k00, skiff)), Some(12));
    assert_eq!(integer(model.rows.cell(k00, dreadhull)), Some(6));
    let k05 = model.rows.position(&RowKey::from("K05#5")).unwrap();
    assert!(not_recorded(model.rows.cell(k05, skiff)).is_some_and(|why| why.contains("reconcile")));
    let link = model.rows.column(widget_models::bars::col::ACTION).unwrap();
    assert!(model.rows.rows().iter().all(|row| row.cells[link].text().and_then(TextValue::text).map(|t| t.as_str()) == Some(crate::navy::DETAIL)), "every country's bar opens its navy management window, its key the subject");
    let Program::BarsAt(race) = crate::navy::RACE.program else { panic!("navy-size/race is a bars view") };
    let race_model = race(&crate::navy::RACE.options([]).unwrap(), at10, &views::Population::default(), &views::Beside::NONE, 10).unwrap();
    let race_link = race_model.rows.column(widget_models::bars::col::ACTION).unwrap();
    assert!(race_model.rows.rows().iter().all(|row| row.cells[race_link].text().and_then(TextValue::text).map(|t| t.as_str()) == Some(crate::navy::DETAIL)), "the race's bars open the same window");
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K06")]))]).unwrap();
    let model = widget_models::bars::project_population(&bind_fn(&only), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.rows.len(), 1);
    assert_eq!(model.rows.rows()[0].key.as_str(), "K06#6");
}

const ONE_NUKE: i64 = 100_000_000;

fn nuclear_mix_campaign(count: u32, hours: u32, variant: Variant, include_tokens: bool) -> Campaign {
    let id = move |slot: u32| variant.ids + slot;
    let recording = recording(hours.div_ceil(720), |synthetic, h| {
        let number = |slot: u32| if slot == 5 && h >= 60 { count } else { slot };
        let holders: Vec<TagHolderRow> = (0..count).filter(|&slot| slot != 3 || !(30..50).contains(&h)).map(|slot| holder(&tag(number(slot)), number(slot), slot, id(slot))).collect();
        snapshot(synthetic, TableId::TagHolders, &holders);
        let names: Vec<TagNameRow> = (0..=count).map(|number| TagNameRow { number, tag: tag(number).into_bytes() }).collect();
        snapshot(synthetic, TableId::TagNames, &names);
        if include_tokens {
            let tokens = [
                LexicalTokenRow { token: engine_reference_values::fixed_tokens::FixedToken::NuclearBomb.id(), literal: b"nuclear_bomb".to_vec() },
                LexicalTokenRow { token: engine_reference_values::fixed_tokens::FixedToken::ThermonuclearBomb.id(), literal: b"thermonuclear_bomb".to_vec() },
            ];
            snapshot(synthetic, TableId::LexicalTokens, &tokens);
        }
        let step = i64::from(h / 30);
        let mut nukes = Vec::new();
        for slot in 0..count {
            match slot {
                0 => {
                    nukes.push(NukeRow { country: id(slot), nuke_type: 0, amount_raw: (3 + step) * ONE_NUKE + ONE_NUKE / 2, ready: 1 });
                    nukes.push(NukeRow { country: id(slot), nuke_type: 1, amount_raw: (2 + step) * ONE_NUKE, ready: 0 });
                }
                1 => {
                    nukes.push(NukeRow { country: id(slot), nuke_type: 0, amount_raw: ONE_NUKE / 2, ready: 0 });
                }
                4 if h < 30 => {}
                6 => {
                    nukes.push(NukeRow { country: id(slot), nuke_type: 2, amount_raw: 4 * ONE_NUKE, ready: 0 });
                }
                _ => {
                    nukes.push(NukeRow { country: id(slot), nuke_type: 0, amount_raw: (i64::from(slot) + 1 + step) * ONE_NUKE, ready: 0 });
                }
            }
        }
        if variant.stray {
            nukes.push(NukeRow { country: id(STRAY), nuke_type: 0, amount_raw: 9 * ONE_NUKE, ready: 0 });
        }
        snapshot(synthetic, TableId::Nukes, &nukes);
    });
    let last = i32::try_from(hours).unwrap() - 1;
    let stretches = if last >= 50 { vec![(0, 0, 44), (0, 50, last)] } else { vec![(0, 0, last)] };
    let facts = dataset::Facts { names: Arc::new(mix_names()), ..dataset::Facts::default() };
    Campaign { facts, recording, stretches, span: Span::new(0, last).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn nuclear_types_groups_by_ordinal_keys_by_holder_slot_and_is_pinned() {
    let registration = Registration::Chain(&crate::nuclear_types::DATASET);
    let instance = defaults(registration);
    let ordinary = nuclear_mix_campaign(12, 120, ORDINARY, true);
    let states = dataset_fixtures::states(&ordinary, registration, &instance);
    let at10 = &states[&10];
    assert_eq!(at10.missing, None);
    let col = |key: &str| at10.table.column(key).unwrap_or_else(|| panic!("missing column {key}"));
    assert_eq!(&*at10.table.columns()[col("part:0")].label, "Flash core");
    assert_eq!(&*at10.table.columns()[col("part:1")].label, "Sun core");
    assert_eq!(&*at10.table.columns()[col("part:2")].label, crate::nuclear_types::UNNAMED);
    let row = |key: &str| at10.table.position(&RowKey::from(key)).unwrap_or_else(|| panic!("missing row {key}"));
    let k00 = row("K00#0");
    assert_eq!(integer(at10.table.cell(k00, col("nukes"))), Some(5), "fractional amounts truncate to whole bombs and sum across types");
    assert_eq!(integer(at10.table.cell(k00, col("part:0"))), Some(3));
    assert_eq!(integer(at10.table.cell(k00, col("part:1"))), Some(2));
    assert_eq!(at10.table.cell(k00, col("composition")), &Cell::Empty);
    let k01 = row("K01#1");
    assert_eq!(integer(at10.table.cell(k01, col("nukes"))), Some(0));
    assert_eq!(integer(at10.table.cell(k01, col("part:0"))), Some(0));
    assert!(at10.table.position(&RowKey::from("K04#4")).is_none(), "a country with no Nukes row before hour 30 has no row");
    assert!(states[&35].table.position(&RowKey::from("K04#4")).is_some(), "slot 4 appears once Nukes holds a row");
    let k06 = row("K06#6");
    assert_eq!(integer(at10.table.cell(k06, col("part:2"))), Some(4));
    assert_eq!(at10.population.unplaced, 1, "the stray id not held by any slot is counted unplaced");
    assert!(states[&35].table.position(&RowKey::from("K03#3")).is_none());
    assert_eq!(states[&35].population.unplaced, 2, "stray id plus unheld slot 3");
    assert!(states[&47].missing.is_some());
    assert!(states[&65].table.position(&RowKey::from("K12#5")).is_some());
    let no_tokens = dataset_fixtures::states(&nuclear_mix_campaign(12, 24, ORDINARY, false), registration, &instance);
    let unsplit = &no_tokens[&10];
    assert_eq!(unsplit.missing, None);
    assert!(unsplit.population.breakdown.as_ref().is_some_and(|why| why.as_str() == "This was not recorded at this hour"), "{:?}", unsplit.population.breakdown);
    assert!(unsplit.table.columns().iter().all(|c| !c.key.starts_with(dataset::catalogue::PART)));
    let fixed = dataset_fixtures::fixed_campaign();
    let blind = dataset_fixtures::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Nuclear stockpiles are")));
    let rekeyed = dataset_fixtures::folded(&nuclear_mix_campaign(12, 120, Variant { ids: 7000, ..ORDINARY }, true), registration, &instance);
    let base = dataset_fixtures::folded(&ordinary, registration, &instance);
    assert_eq!(rekeyed, base, "world.nuclear-types is keyed by holder slot");
    let no_stray = dataset_fixtures::folded(&nuclear_mix_campaign(12, 120, Variant { stray: false, ..ORDINARY }, true), registration, &instance);
    assert_ne!(no_stray, base, "a stray country id changes Population.unplaced");
}

#[test]
fn nuclear_arsenal_mix_projects_shares_from_baked_types_and_matches_its_widget() {
    let view = &crate::nuclear_types::MIX;
    let lines = &crate::lines::NUCLEAR_LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group, view.family), (lines.kind, "mix", lines.title, "Mix", "Research", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Bars(bind_fn) = view.program else { panic!("nuclear-arsenal/mix is a bars view") };
    let registration = Registration::Chain(&crate::nuclear_types::DATASET);
    let states = dataset_fixtures::states(&nuclear_mix_campaign(12, 120, ORDINARY, true), registration, &defaults(registration));
    let at10 = &states[&10];
    let pop = dataset::rows::population(at10);
    let bars_pop = widget_models::bars::Population { refused: pop.refused, unplaced: pop.unplaced, breakdown: pop.breakdown };
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(12)))]).unwrap();
    let model = widget_models::bars::project_population(&bind_fn(&options), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.spec.0.form, widget_models::bars::Form::Shares);
    let flash = model.rows.columns().iter().position(|c| &*c.label == "Flash core").expect("Flash core part column");
    let sun = model.rows.columns().iter().position(|c| &*c.label == "Sun core").expect("Sun core part column");
    let whole = model.rows.column(widget_models::bars::col::WHOLE).unwrap();
    let k00 = model.rows.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(model.rows.cell(k00, whole)), Some(5));
    assert_eq!(integer(model.rows.cell(k00, flash)), Some(3));
    assert_eq!(integer(model.rows.cell(k00, sun)), Some(2));
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K06")]))]).unwrap();
    let model = widget_models::bars::project_population(&bind_fn(&only), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.rows.len(), 1);
    assert_eq!(model.rows.rows()[0].key.as_str(), "K06#6");
}

fn score_part_hours(last: i32) -> Hours {
    use crate::score::{PART_AIR, PART_ARMY, PART_INDUSTRY, PART_LAND, PART_NAVY, PART_TOTAL};
    let mut out = dataset::stream_out::SeriesOut::new("no row");
    let hours: Vec<(i32, Vec<u8>)> = (0..=last)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            for (slot, vals) in [
                (3u64, [300_000i64, 500_000, 100_000, 200_000, 50_000, 10_000]),
                (5u64, [500_000, 200_000, 600_000, 100_000, 150_000, 20_000]),
                (9u64, [100_000, 50_000, 20_000, 700_000, 800_000, 900_000]),
            ] {
                for (part, val) in [PART_TOTAL, PART_ARMY, PART_NAVY, PART_AIR, PART_INDUSTRY, PART_LAND].into_iter().zip(vals) {
                    out.set((slot << 32) | u64::from(part), Reading::Value(val));
                }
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

#[test]
fn world_score_series_emits_all_six_domains_keyed_by_holder_slot_and_projects_lines() {
    use dataset_fixtures::Held;
    use crate::score::{PART_AIR, PART_ARMY, PART_INDUSTRY, PART_LAND, PART_NAVY, PART_TOTAL};

    let registration = Registration::Stream(&crate::score::DATASET);
    let instance = defaults(registration);
    let ordinary = campaign(12, 120, ORDINARY);
    let read = dataset_fixtures::series(&ordinary, registration, &instance);
    let key = |slot: u64, part: u32| (slot << 32) | u64::from(part);
    assert_eq!(read.at(10, key(1, PART_TOTAL)), Held::Value(1_280_000));
    assert_eq!(read.at(10, key(1, PART_ARMY)), Held::Value(680_000));
    assert!(matches!(read.at(10, key(1, PART_NAVY)), Held::Missing(why) if why.contains("no link resolves the country")));
    assert_eq!(read.at(10, key(1, PART_AIR)), Held::Value(240_000));
    assert_eq!(read.at(10, key(1, PART_INDUSTRY)), Held::Value(1_000_000));
    assert_eq!(read.at(10, key(1, PART_LAND)), Held::Value(160_000));
    assert!(matches!(read.at(85, key(2, PART_TOTAL)), Held::Missing(why) if why.contains("CountryGameScoreInputs was not complete")));
    assert_eq!(read.at(10, key(u64::from(STRAY), PART_TOTAL)), Held::Absent);
    keyed_by_holder_slot(registration);

    let view = &crate::game_score::LINES;
    let Program::TimeChart(stepping) = view.program else { panic!("game-score/lines is a time chart") };
    let mut source = score_part_hours(10);
    let s = slice(&mut source, 10);
    let sides = [views::Side::Read(Arc::new(dataset::testing::holders_of(&labels(), 0)))];
    for (rank_by, expected_top, expected_measure, expected_val) in [
        ("total", "KBB", "Total Score", 500_000),
        ("army", "KAA", "Army Score", 500_000),
        ("navy", "KBB", "Navy Score", 600_000),
        ("air", "KCC", "Air Score", 700_000),
        ("industry", "KCC", "Industry Score", 800_000),
        ("land", "KCC", "Land Score", 900_000),
    ] {
        let options = view.options([("rankBy".to_owned(), OptionValue::Choice(Arc::from(rank_by))), ("top".to_owned(), OptionValue::Count(Some(1)))]).unwrap();
        let model = (stepping.project)(&options, &s, &views::Beside::new(view.beside(), &sides), 10).unwrap();
        assert_eq!(model.spec().measure.as_ref(), expected_measure);
        let keys: Vec<&str> = model.keys().map(RowKey::as_str).collect();
        assert_eq!(keys, [expected_top], "rankBy={rank_by}");
        let at = match model.answer(&RowKey::from(expected_top), 10) {
            Some(widget_models::time_chart::Answer::At { value, .. }) => value.measured(),
            other => panic!("rankBy={rank_by}: unexpected {other:?}"),
        };
        assert_eq!(at, Some(Fixed::new(expected_val, 5).unwrap()));
    }
}

#[test]
fn game_score_race_and_table_rank_by_every_domain_split_total_and_exclude_zero_unchosen() {
    use crate::game_scores::{PARTS, Part, cell};

    let mut state = scores_state();
    let known = |text: &str| Cell::Text(TextValue::from_option(Some(text), Reason::new("not recorded").unwrap()));
    let zero_parts: [Part; 6] = [Ok(0), Ok(0), Ok(0), Ok(0), Ok(0), Ok(0)];
    let mut cells = vec![known("Drelor"), Cell::Paint(Paint::Series(4)), Cell::Art(widget_data::Art::new("flag-chain/1/KDD", "KDD")), known("KDD")];
    cells.extend(PARTS.iter().zip(zero_parts).map(|(column, part)| cell(column, part)));
    state.table.push(RowKey::from("KDD#12"), cells).unwrap();

    let race = &crate::game_score::RACE;
    assert_eq!(race.hosted(), Ok(()));
    let Program::Stamped(views::Stamped::Bars(race_fn)) = race.program else { panic!("game-score/race is BarsAt") };

    let default_model = race_fn(&race.options(Vec::new()).unwrap(), &state, &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    let keys: Vec<&str> = default_model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["KBB#5", "KAA#3", "KCC#9"], "zero-score unchosen KDD#12 is excluded");
    assert_eq!(default_model.spec.0.unit.as_deref(), Some("Points"));
    let part_cols: Vec<&str> = default_model.rows.columns().iter().filter(|c| c.key.starts_with(widget_models::bars::col::PART)).map(|c| &*c.label).collect();
    assert_eq!(part_cols, ["Army", "Navy", "Air"], "total score defaults to three-part split");

    let unsplit_opts = race.options([("split".to_owned(), OptionValue::Toggle(false))]).unwrap();
    let unsplit = race_fn(&unsplit_opts, &state, &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    assert!(unsplit.rows.columns().iter().all(|c| !c.key.starts_with(widget_models::bars::col::PART)), "split=false drops part columns");

    let land_opts = race.options([("rankBy".to_owned(), OptionValue::Choice(Arc::from("land")))]).unwrap();
    let land = race_fn(&land_opts, &state, &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    assert!(land.rows.columns().iter().all(|c| !c.key.starts_with(widget_models::bars::col::PART)), "non-total domains never split into army/navy/air");
    let val_col = land.rows.column(widget_models::bars::col::VALUE).unwrap();
    assert_eq!(land.rows.columns()[val_col].label.as_ref(), "Land");
    let land_keys: Vec<&str> = land.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(land_keys, ["KBB#5", "KAA#3", "KCC#9"]);

    let air_opts = race.options([("rankBy".to_owned(), OptionValue::Choice(Arc::from("air")))]).unwrap();
    let air = race_fn(&air_opts, &state, &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    let air_keys: Vec<&str> = air.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(air_keys, ["KBB#5", "KAA#3"], "KCC has zero air score so is excluded when unchosen");

    let followed_opts = race.options([("follow".to_owned(), OptionValue::Country(Some(Arc::from("KDD"))))]).unwrap();
    let followed = race_fn(&followed_opts, &state, &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    assert!(followed.rows.position(&RowKey::from("KDD#12")).is_some(), "followed zero-score country stays visible");

    let chosen_opts = race.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KDD")]))]).unwrap();
    let chosen = race_fn(&chosen_opts, &state, &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    assert_eq!(chosen.rows.len(), 1);
    assert_eq!(chosen.rows.rows()[0].key.as_str(), "KDD#12");

    let table = &crate::game_score::TABLE;
    let Program::Stamped(views::Stamped::Table(table_fn)) = table.program else { panic!("game-score/table is Table") };
    let ind_opts = table.options([("rankBy".to_owned(), OptionValue::Choice(Arc::from("industry")))]).unwrap();
    let ind_model = table_fn(&ind_opts, &state, &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    let ind_col = ind_model.column("industry").unwrap();
    assert_eq!(ind_model.spec().sort, Some((u16::try_from(ind_col).unwrap(), widget_data::Direction::Descending)));
    for key in ["total", "army", "navy", "air", "industry", "land"] {
        let look = &ind_model.spec().looks[ind_model.column(key).unwrap()];
        assert_eq!(look.unit.as_deref(), None);
        assert!(look.hint.is_some(), "{key} column carries a hint");
        assert!(look.bars, "{key} column shows play bars");
    }
}

fn territory_measures_campaign() -> Campaign {
    let recording = recording(1, |synthetic, h| {
        let holders = [holder("K00", 0, 0, 100), holder("K01", 1, 1, 101), holder("K02", 2, 2, 102)];
        snapshot(synthetic, TableId::TagHolders, &holders);
        snapshot(synthetic, TableId::TagNames, &[TagNameRow { number: 0, tag: b"K00".to_vec() }, TagNameRow { number: 1, tag: b"K01".to_vec() }, TagNameRow { number: 2, tag: b"K02".to_vec() }]);
        let step = h / 10;
        let rows = [
            TerritoryTotalRow {
                slot: 0,
                controlled_states: value(10 + step),
                owned_states: value(12),
                occupied_states: value(2 + step),
                controlled_provinces: value(40),
                owned_provinces: value(55),
                occupied_provinces: value(6),
                controlled_victory_points: value(100),
                owned_victory_points: value(120),
                occupied_victory_points: value(30),
                controlled_area: value(1000),
                owned_area: value(1200),
                occupied_area: value(150),
            },
            TerritoryTotalRow {
                slot: 1,
                controlled_states: value(20),
                owned_states: value(18),
                occupied_states: value(5),
                controlled_provinces: value(80),
                owned_provinces: value(70),
                occupied_provinces: value(14),
                controlled_victory_points: value(250),
                owned_victory_points: value(200),
                occupied_victory_points: value(70),
                controlled_area: value(3000),
                owned_area: value(2400),
                occupied_area: value(450),
            },
            TerritoryTotalRow {
                slot: 2,
                controlled_states: value(5),
                owned_states: value(5),
                occupied_states: value(0),
                controlled_provinces: value(15),
                owned_provinces: value(15),
                occupied_provinces: value(0),
                controlled_victory_points: value(50),
                owned_victory_points: value(50),
                occupied_victory_points: value(0),
                controlled_area: value(500),
                owned_area: value(500),
                occupied_area: value(0),
            },
            TerritoryTotalRow {
                slot: TerritoryTotalRow::WORLD,
                controlled_states: value(50),
                owned_states: value(50),
                occupied_states: value(7 + step),
                controlled_provinces: value(200),
                owned_provinces: value(200),
                occupied_provinces: value(20),
                controlled_victory_points: value(500),
                owned_victory_points: value(500),
                occupied_victory_points: value(100),
                controlled_area: value(6000),
                owned_area: value(6000),
                occupied_area: value(600),
            },
        ];
        snapshot(synthetic, TableId::TerritoryTotals, &rows);
    });
    Campaign { facts: dataset::Facts::default(), recording, stretches: vec![(0, 0, 29)], span: Span::new(0, 29).unwrap(), witnessed: BTreeMap::new() }
}

#[test]
fn territory_measures_and_rules_work_across_series_race_lines_and_share_with_rest_of_world() {
    use dataset_fixtures::Held;

    let camp = territory_measures_campaign();
    let terr_reg = Registration::Stream(&crate::territory::DATASET);
    for (measure, rule, slot0, slot1) in [
        ("provinces", "owned", 55, 70),
        ("victoryPoints", "occupied", 30, 70),
        ("area", "controlled", 1000, 3000),
    ] {
        let params = crate::territory::TERRITORY.params([("measure", measure), ("rule", rule)]).unwrap();
        let inst = crate::territory::TERRITORY.instance(params);
        let read = dataset_fixtures::series(&camp, terr_reg, &inst);
        assert_eq!(read.at(5, 0), Held::Value(slot0), "{measure}/{rule} slot 0");
        assert_eq!(read.at(5, 1), Held::Value(slot1), "{measure}/{rule} slot 1");
        assert_eq!(read.at(5, u64::from(TerritoryTotalRow::WORLD)), Held::Absent, "{measure}/{rule} excludes world row");
    }

    let race = &crate::territory::RACE;
    let Program::Bars(bind_fn) = race.program else { panic!("territory/race is Bars") };
    let race_opts = race.options([("measure".to_owned(), OptionValue::Choice(Arc::from("victoryPoints"))), ("rule".to_owned(), OptionValue::Choice(Arc::from("occupied")))]).unwrap();
    let bind = bind_fn(&race_opts);
    assert_eq!(bind.label.as_deref(), Some("Victory Points Occupied"));
    assert_eq!(bind.unit.as_deref(), Some("VP"));

    let lines = &crate::lines::TERRITORY_LINES;
    let Program::TimeChart(stepping) = lines.program else { panic!("territory/lines is TimeChart") };
    let mut source = three_countries(10);
    let s = slice(&mut source, 10);
    let sides = [views::Side::Read(Arc::new(dataset::testing::holders_of(&labels(), 0)))];
    let lines_opts = lines.options([("measure".to_owned(), OptionValue::Choice(Arc::from("area"))), ("rule".to_owned(), OptionValue::Choice(Arc::from("owned")))]).unwrap();
    let lines_model = (stepping.project)(&lines_opts, &s, &views::Beside::new(lines.beside(), &sides), 10).unwrap();
    assert_eq!(lines_model.spec().measure.as_ref(), "Map Area Owned");
    assert_eq!(lines_model.spec().unit.as_deref(), Some("Map Cells"), "the unit sits at the plot's top left");

    let share_reg = Registration::Chain(&crate::territory_share::DATASET);
    let occ_vp_params = crate::territory_share::TERRITORY_SHARE.params([("measure", "victoryPoints"), ("rule", "occupied")]).unwrap();
    let occ_vp_inst = crate::territory_share::TERRITORY_SHARE.instance(occ_vp_params);
    let states = dataset_fixtures::states(&camp, share_reg, &occ_vp_inst);
    let at5 = &states[&5];
    let share_view = &crate::territory_share::SHARE;
    let Program::Stamped(views::Stamped::Breakdown(share_fn)) = share_view.program else { panic!("territory/share is Breakdown") };
    let occ_opts = share_view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("victoryPoints"))), ("rule".to_owned(), OptionValue::Choice(Arc::from("occupied")))]).unwrap();
    let all_occ = share_fn(&occ_opts, at5, &views::Population::default(), &views::Beside::NONE, 5).unwrap();
    assert_eq!(all_occ.spec.0.label.as_ref(), "Occupied");
    assert_eq!(all_occ.spec.0.unit.as_deref(), Some("VP"));
    assert_eq!(all_occ.spec.0.whole, widget_data::Value::known(Fixed::integer(100)));
    let val_col = all_occ.rows.column(widget_models::breakdown::col::VALUE).unwrap();
    let pairs = |m: &widget_data::model::Valid<widget_models::breakdown::BreakdownModel>| -> Vec<(String, Option<i128>)> {
        m.rows.rows().iter().map(|r| (r.key.as_str().to_owned(), r.cells[val_col].value().and_then(widget_data::Value::exact).map(Fixed::units))).collect()
    };
    assert_eq!(pairs(&all_occ), vec![("K01#1".to_owned(), Some(70)), ("K00#0".to_owned(), Some(30))], "occupied VP totals 100 with no unheld slice");

    let top1_opts = share_view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("victoryPoints"))), ("rule".to_owned(), OptionValue::Choice(Arc::from("occupied"))), ("top".to_owned(), OptionValue::Count(Some(1)))]).unwrap();
    let top1 = share_fn(&top1_opts, at5, &views::Population::default(), &views::Beside::NONE, 5).unwrap();
    assert_eq!(pairs(&top1), vec![("K01#1".to_owned(), Some(70)), ("~rest".to_owned(), Some(30))], "top=1 groups remaining share into Rest of the world");

    let chosen_opts = share_view.options([("measure".to_owned(), OptionValue::Choice(Arc::from("victoryPoints"))), ("rule".to_owned(), OptionValue::Choice(Arc::from("occupied"))), ("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K00")]))]).unwrap();
    let chosen = share_fn(&chosen_opts, at5, &views::Population::default(), &views::Beside::NONE, 5).unwrap();
    assert_eq!(pairs(&chosen), vec![("K00#0".to_owned(), Some(30)), ("~rest".to_owned(), Some(70))], "countries filter shows Rest of the world");
}

#[test]
fn a_score_whose_recorded_multipliers_zero_it_says_so_by_name_in_the_score_views() {
    use crate::game_scores::{PARTS, cell};
    let mut state = scores_state();
    let total = PARTS.iter().find(|c| c.key == "total").unwrap();
    let at = state.table.column("total").unwrap();
    for row in 0..state.table.rows().len() {
        state.table.set(row, at, cell(total, Ok(0)));
    }
    let multipliers = |raw: [i64; 6]| {
        let mut t = Table::new(crate::score_multipliers::MULTIPLIERS.iter().map(|c| Column::new(c.key, c.label)).collect());
        t.push(RowKey::from("multipliers"), raw.iter().map(|&r| Cell::Value(widget_data::Value::known(Fixed::new(i128::from(r), 5).unwrap()))).collect::<Vec<_>>()).unwrap();
        Arc::new(State::new(t))
    };
    assert_eq!(crate::game_score::LINES.hosted(), Ok(()));
    let race = &crate::game_score::RACE;
    let table = &crate::game_score::TABLE;
    let lines = &crate::game_score::LINES;
    let (Program::Stamped(views::Stamped::Bars(race_fn)), Program::Stamped(views::Stamped::Table(table_fn)), Program::TimeChart(stepping)) = (race.program, table.program, lines.program) else { panic!("game-score race and table are stamped, lines a time chart") };
    let mut source = score_part_hours(9);
    let s = slice(&mut source, 9);
    let holders = views::Side::Read(Arc::new(dataset::testing::holders_of(&labels(), 0)));
    let one = 100_000;
    let mod_zeroing_four = [one, 0, 0, 0, 0, 10_000];
    let cases: [([i64; 6], &str, Option<(&str, Option<&str>)>); 8] = [
        (mod_zeroing_four, "total", Some(("Every Country Scores 0", Some("land")))),
        (mod_zeroing_four, "industry", Some(("Every Industry Score Is 0", Some("land")))),
        (mod_zeroing_four, "land", None),
        ([one, 0, one, 0, 0, one], "total", None),
        ([one, 0, one, 0, 0, one], "army", Some(("Every Army Score Is 0", Some("total")))),
        ([0, one, one, one, one, one], "total", Some(("Every Country Scores 0", Some("army")))),
        ([0; 6], "total", Some(("Every Country Scores 0", None))),
        ([one; 6], "total", None),
    ];
    for (raw, by, zeroed) in cases {
        let sides = [views::Side::Read(multipliers(raw))];
        let rank = [("rankBy".to_owned(), OptionValue::Choice(Arc::from(by)))];
        let multiplier = match (by, raw[0]) {
            ("total", 0) => "This campaign multiplies the total score by 0".to_owned(),
            ("total", _) => "This campaign multiplies army, navy and air scores by 0".to_owned(),
            (part, _) => format!("This campaign multiplies {part} scores by 0"),
        };
        let said = |empty: Option<&widget_data::body::Empty>, zeroed: Option<(&str, Option<&str>)>| {
            let label = empty.map(|e| e.label().to_owned());
            assert!(label.as_deref().is_none_or(|l| !l.contains("No Current") && !l.contains("Not Recorded")), "a known zero never reads as missing: {label:?}");
            match zeroed {
                None => assert!(empty.is_none_or(|e| !e.label().starts_with("Every ") && e.pick().is_none()), "ranked by {by} under {raw:?} the score is live, so it is never said to be 0: {empty:?}"),
                Some((words, offer)) => {
                    let empty = empty.unwrap_or_else(|| panic!("ranked by {by} under {raw:?} every score is 0 and the view says so"));
                    assert_eq!(empty.label(), words, "the state states the fact");
                    assert_eq!(empty.why().map(|why| why.as_str()), Some(multiplier.as_str()), "and its one short reason names the recorded multiplier in the player's words");
                    let pick = empty.pick().map(|p| (p.option.as_ref(), match &p.set { widget_data::body::Set::Choice(choice) => choice.as_ref(), _ => "" }));
                    assert_eq!(pick, offer.map(|o| ("rankBy", o)), "it offers ranking by the part the game does score, and nothing when none is");
                }
            }
        };
        let offer = zeroed.and_then(|(_, offer)| offer);
        let nothing = zeroed.filter(|_| offer.is_none());
        let shown = offer.unwrap_or(by);
        let bars = race_fn(&race.options(rank.clone()).unwrap(), &state, &views::Population::default(), &views::Beside::new(race.beside(), &sides), 9).unwrap();
        said(bars.spec.0.empty.as_ref(), nothing);
        assert!(nothing.is_none() || bars.rows.len() == 0, "with every score 0 the race draws no bars at all, not a row of zero bars: {} rows", bars.rows.len());
        let line_sides = [holders.clone(), views::Side::Read(multipliers(raw))];
        let chart = (stepping.project)(&lines.options(rank.clone()).unwrap(), &s, &views::Beside::new(lines.beside(), &line_sides), 9).unwrap();
        said(chart.spec().empty.as_ref(), nothing);
        let measure = |key: &str| match key {
            "total" => "Total Score",
            "army" => "Army Score",
            "navy" => "Navy Score",
            "air" => "Air Score",
            "industry" => "Industry Score",
            _ => "Land Score",
        };
        assert_eq!(&*chart.spec().measure, measure(shown), "ranked by {by} under {raw:?}, the lines draw the score the table ranks by, as the race does");
        let rows = table_fn(&table.options(rank).unwrap(), &state, &views::Population::default(), &views::Beside::new(table.beside(), &sides), 9).unwrap();
        assert_eq!(rows.rows().len(), 3, "the table always lists every scored country with the scores the game gives it");
        let keys = ["total", "army", "navy", "air", "industry", "land"];
        let zero = |key: &str| {
            let i = keys.iter().position(|k| *k == key).unwrap();
            raw[i] == 0 || key == "total" && raw[1..4].iter().all(|r| *r == 0)
        };
        for column in rows.columns().iter().filter(|c| keys.contains(&&*c.key)) {
            assert_eq!(column.label.ends_with(" \u{d7}0"), zero(&column.key), "a column the campaign multiplies by 0 says so at its head, and only such a column: {} under {raw:?}", column.label);
            let multiplied = raw[keys.iter().position(|k| *k == &*column.key).unwrap()];
            assert_eq!(column.label.contains('\u{d7}'), multiplied != one || zero(&column.key), "a head carries its multiplier unless it is 1: {} under {raw:?}", column.label);
        }
        let sorted = rows.spec().sort.map(|(c, _)| rows.columns()[usize::from(c)].key.to_string());
        for key in keys {
            let look = rows.look(rows.column(key).unwrap());
            if sorted.as_deref() == Some(key) {
                assert!(!look.optional, "the ranked score must be visible");
            } else if zero(key) && !zero(sorted.as_deref().unwrap_or(key)) {
                assert!(look.hidden, "the campaign disables {key} while it scores the ranked part, so its column of zeros is neither drawn, offered nor listed in a row's card");
            } else if zero(key) {
                assert!(look.optional, "with every part disabled the zeros are the table, so {key} stays in the column chooser");
            }
        }
        match zeroed {
            None => {
                assert_eq!((rows.spec().empty.as_ref(), rows.spec().end_note.as_deref(), rows.spec().end_why.as_deref()), (None, None, None), "a live score keeps the ordinary state and foot");
                assert_eq!(sorted.as_deref(), Some(by), "and its chosen ranking");
            }
            Some((words, offer)) => {
                let ranked = offer.map(|o| format!("Ranked By {}", measure(o).trim_end_matches(" Score")).replace("By Total", "By Total Score"));
                assert_eq!(rows.spec().end_note.as_deref(), Some(ranked.as_deref().unwrap_or(words)), "the foot says what the table is ranked by while the chosen score is 0, or that every score is 0");
                assert!(rows.spec().end_why.as_deref().is_some_and(|w| w.starts_with(&multiplier)), "and its note says why: {:?}", rows.spec().end_why);
                let empty = rows.spec().empty.as_ref().map(|e| (e.message.to_string(), e.why.as_deref().is_some_and(|w| w.starts_with(&multiplier))));
                assert_eq!(empty, Some((words.to_owned(), true)), "and so does the body if a top count leaves no row above 0");
                assert_eq!(sorted.as_deref(), Some(offer.unwrap_or(by)), "tied zeros are ordered by the part the game does score");
                let hint = rows.look(rows.column(by).unwrap()).hint.as_deref().map(str::to_owned);
                assert!(hint.is_some_and(|h| h.contains(&multiplier)), "the zeroed column's head says why it is 0");
                let ranks = if offer.is_some() { widget_models::table::Ranks::On } else { widget_models::table::Ranks::Off };
                assert_eq!(rows.spec().ranks, ranks, "a table ranked by the live score numbers its ranks; tied zeros are not ranked");
            }
        }
    }
}

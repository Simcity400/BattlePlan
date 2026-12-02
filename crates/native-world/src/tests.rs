use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::stream::Reading;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Registration, State};
use replay_data::rows::{AirForcePartRow, AirForceTotalRow, CountryGameScoreRow, CountryNukeTotalRow, CountryRow, LexicalTokenRow, NavyClassRow, NavyTotalRow, NukeRow, Recorded, TableId, TagHolderRow, TagNameRow, TerritoryTotalRow, VariantDefinitionRow};
use timeline::Span;
use views::{OptionValue, Program, View};
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue};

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

fn stored(registration: Registration, variant: Variant) -> String {
    bake::testing::stored_digest(&campaign(12, 120, variant), registration, &defaults(registration), &[33, 70])
}

fn keyed_by_holder_slot(registration: Registration) {
    assert_eq!(stored(registration, Variant { stray: false, ..ORDINARY }), stored(registration, ORDINARY), "{}: a row whose country id no slot holds is withheld, so it stores nothing", registration.name());
    rekeyed_by_holder_slot(registration);
}

fn rekeyed_by_holder_slot(registration: Registration) {
    assert_eq!(stored(registration, Variant { ids: 7000, ..ORDINARY }), stored(registration, ORDINARY), "{}: rows are keyed by the slot holding their id, so other ids held by the same slots store the same bytes", registration.name());
}

fn pinned(registration: Registration, version: u32, digest: &str) {
    let instance = defaults(registration);
    let ordinary = campaign(12, 120, ORDINARY);
    bake::testing::check_dataset(&ordinary, registration, &instance, &[33, 70]).unwrap();
    bake::testing::check_dataset(&bake::testing::fixed_campaign(), registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &[33, 70], version, digest);
}

#[test]
fn air_force_size_is_a_function_of_the_recording_and_pinned() {
    pinned(Registration::Stream(&crate::air_force::DATASET), 1, "5752 bytes c5cd17440775441a882e2d07aa2eab46bc29ba153e11003157dae0ea21afde92");
}

#[test]
fn navy_size_is_a_function_of_the_recording_and_pinned() {
    pinned(Registration::Stream(&crate::navy::DATASET), 1, "4623 bytes 9835556cd81cf07944486e64e16cebadebab9b3e105b26837b5be67aa2d5330a");
}

#[test]
fn nuclear_arsenal_is_keyed_by_the_holder_slot_a_function_of_the_recording_and_pinned() {
    use bake::testing::{Dark, Held};
    let registration = Registration::Stream(&crate::nuclear::DATASET);
    let instance = defaults(registration);
    let ordinary = campaign(12, 120, ORDINARY);
    let read = bake::testing::series(&ordinary, registration, &instance);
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
    let fixed = bake::testing::fixed_campaign();
    let blind = bake::testing::series(&fixed, registration, &instance);
    let recorded_hour = fixed.stretches[0].1;
    assert!(
        matches!(blind.at(recorded_hour, 0), Held::Dark(Dark::Blind(why)) if why.contains("not recorded")),
        "missing CountryNukeTotals blinds the hour by name: {:?}",
        blind.at(recorded_hour, 0)
    );
    keyed_by_holder_slot(registration);
    pinned(registration, 1, "4078 bytes ae4c6288811722f5cefc6293c28d87183afa534127da2de45c5e4ecde27cc7f4");
}

#[test]
fn territory_never_shows_the_world_row_and_is_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Stream(&crate::territory::DATASET);
    assert_eq!(stored(registration, Variant { world: false, ..ORDINARY }), stored(registration, ORDINARY), "the recording's whole-world row is not a country, so it stores nothing");
    pinned(registration, 1, "4607 bytes aee254a314f8bd09ee08db65df018b618428c49ac463c8e681df9237eec3cb72");
}

#[test]
fn political_power_is_keyed_by_the_holder_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Stream(&crate::political_power::DATASET);
    keyed_by_holder_slot(registration);
    pinned(registration, 1, "15279 bytes 301a1f82067e19d786ee56819254bb49deb859bdfd95efe1c160689cbea93d81");
}

#[test]
fn game_scores_are_keyed_by_the_holder_slot_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::game_scores::DATASET);
    rekeyed_by_holder_slot(registration);
    assert_ne!(stored(registration, Variant { stray: false, ..ORDINARY }), stored(registration, ORDINARY), "a score whose id no slot holds is counted as not placed, so the table can say its ranking is incomplete");
    pinned(registration, 1, "28926 bytes c8181043d623e79a8ae8b2acfa17b3db831dd69f1cf57323006ea7a0bf4467fa");
}

fn not_recorded(cell: &Cell) -> Option<String> {
    match cell {
        Cell::Value(widget_core::Value::NotRecorded(why)) => Some(why.as_str().to_owned()),
        _ => None,
    }
}

#[test]
fn a_score_part_not_recorded_keeps_its_reason_and_the_other_parts_their_values() {
    use crate::game_scores::{PARTS, cell, reading};
    let parts = [reading(Some(12_345_000), Some(0)), reading(Some(400_000), Some(i64::from(CountryGameScoreRow::NO_LINK))), reading(None, Some(i64::from(CountryGameScoreRow::NO_LINK))), reading(None, Some(0)), reading(None, Some(200)), reading(Some(0), Some(0))];
    let cells: Vec<Cell> = PARTS.iter().zip(parts).map(|(column, part)| cell(column, part)).collect();
    assert_eq!(cells[0].value().and_then(widget_core::Value::measured), Some(Fixed::new(12_345_000, 5).unwrap()), "a recorded score is in points, from hundred-thousandths");
    assert_eq!(cells[1].value().and_then(widget_core::Value::measured), Some(Fixed::new(400_000, 5).unwrap()), "a recorded value is shown, as the score's line shows it");
    assert_eq!(not_recorded(&cells[2]).as_deref(), Some("The navy score was not recorded: no link resolves the country, so its air bases' registrations cannot be joined"), "a part not recorded says why, from the row's own reason");
    assert_eq!(not_recorded(&cells[3]).as_deref(), Some("The air score was not recorded at this hour"), "a part not recorded without a reason says so");
    assert_eq!(not_recorded(&cells[4]).as_deref(), Some("The industry score was not recorded at this hour"), "a reason this version does not know is not invented");
    assert_eq!(cells[5].value().and_then(widget_core::Value::measured), Some(Fixed::new(0, 5).unwrap()), "a zero score is a value, not missing");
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
        let mut cells = vec![known(name), Cell::Paint(Paint::Series(1)), Cell::Art(widget_core::Art::new(format!("flag-chain/1/{tag}"), tag)), known(tag)];
        cells.extend(PARTS.iter().zip(parts).map(|(column, part)| cell(column, part)));
        state.table.push(RowKey::from(key), cells).unwrap();
    }
    state
}

#[test]
fn the_game_score_table_ranks_countries_by_total_and_shows_a_part_not_recorded_with_its_reason() {
    let view = &crate::game_score::TABLE;
    let Program::Table(program) = view.program else { panic!("the game score table is a table program") };
    let model = program(&view.options(Vec::new()).unwrap(), &scores_state(), &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["country", "total", "army", "navy", "air", "industry", "land"], "who, then the total and its parts");
    let total = model.column("total").unwrap();
    assert_eq!(model.spec().sort, Some((u16::try_from(total).unwrap(), widget_core::Direction::Descending)), "sorted by the total score, highest first");
    let row = |key: &str| model.rows().position(&RowKey::from(key)).unwrap();
    assert_eq!(model.rows().cell(row("KBB#5"), total).value().and_then(widget_core::Value::measured), Some(Fixed::new(50_000_000, 5).unwrap()), "the total in points");
    let navy = model.rows().cell(row("KBB#5"), model.column("navy").unwrap()).value().cloned();
    assert!(matches!(&navy, Some(widget_core::Value::NotRecorded(why)) if why.as_str().contains("no link resolves the country")), "a part not recorded keeps its reason, never zero: {navy:?}");
    assert_eq!(model.len(), 3);
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("KCC")]))]).unwrap();
    let model = program(&only, &scores_state(), &views::Population::default(), &views::Beside::NONE, 9).unwrap();
    assert_eq!((model.len(), model.rows().key(0).as_str()), (1, "KCC#9"), "chosen countries replace the top rows");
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
        let art = Cell::Art(widget_core::Art::new(format!("flag-chain/1/{tag}"), tag));
        t.push(RowKey::from(key), vec![Cell::Text(known(name)), Cell::Paint(Paint::Series(paint)), art, Cell::Text(known(tag))]).unwrap();
    }
    Arc::new(State::new(t))
}

const LINE_VIEWS: &[(&View, Option<&View>, u8)] = &[
    (&crate::game_score::LINES, Some(&crate::game_score::RACE), 5),
    (&crate::lines::AIR_FORCE_LINES, Some(&crate::air_force::RACE), 0),
    (&crate::lines::NAVY_LINES, Some(&crate::navy::RACE), 0),
    (&crate::lines::NUCLEAR_LINES, Some(&crate::nuclear::RACE), 0),
    (&crate::lines::TERRITORY_LINES, Some(&crate::territory::RACE), 0),
    (&crate::lines::POLITICAL_POWER_LINES, None, 5),
];

fn race_at_the_playhead(race: &'static View, lines: &View, decimals: u8) {
    use dataset::level::{Held, RECORDED};
    assert_eq!((race.kind, race.view, race.title, race.label, race.family), (lines.kind, "race", lines.title, "Race", views::Family::Bars), "{}: the race is a view of the line chart's kind", lines.kind);
    assert_eq!(race.reads.iter().map(|read| read.dataset.name).collect::<Vec<_>>(), [lines.reads[0].dataset.name, "world.countries"], "{}: the race reads the line chart's series at the playhead, with the labels beside it", lines.kind);
    assert_eq!(race.hosted(), Ok(()), "{}", race.kind);
    let Program::Bars(bind) = race.program else { panic!("{} race is a bars view", race.kind) };
    let held: BTreeMap<u64, Held> = [(RECORDED, Held::Value(1)), (3, Held::Value(30)), (5, Held::Value(20)), (9, Held::Value(10))].into();
    let sides = [views::Side::Read(labels())];
    let state = views::series::label_state(&views::series::state(race.reads[0].dataset, &held), &views::Beside::new(race.beside(), &sides));
    let options = race.options([("top".to_owned(), OptionValue::Count(Some(2)))]).unwrap();
    let model = widget_bars::project_population(&bind(&options), &state.table, &widget_bars::Population::default(), 10).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["KAA#3", "KBB#5"], "{}: the two highest countries at the playhead, keyed by their labels", race.kind);
    let (value, name) = (model.rows.column(widget_bars::col::VALUE).unwrap(), model.rows.column(widget_bars::col::NAME).unwrap());
    assert_eq!(model.rows.cell(0, value).value().and_then(widget_core::Value::measured), Some(Fixed::new(30, decimals).unwrap()), "{}: the stored number is read at the dataset's scale", race.kind);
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
            Some(widget_time_chart::Answer::At { value, .. }) => value.measured(),
            other => panic!("{}: no reading at the playhead: {other:?}", view.kind),
        };
        assert_eq!(at, Some(Fixed::new(30, decimals).unwrap()), "{}: the stored number is read at the dataset's scale", view.kind);
    }
}

#[test]
fn nuclear_arsenal_race_projects_from_baked_series_and_countries_labels() {
    use dataset::level::{Held, RECORDED};
    let view = &crate::nuclear::RACE;
    assert_eq!((view.kind, view.view, view.group), ("nuclear-arsenal", "race", "Research"));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Bars(bind_fn) = view.program else { panic!("nuclear-arsenal/race is a bars view") };

    let ordinary = campaign(12, 120, ORDINARY);
    let nukes_reg = Registration::Stream(&crate::nuclear::DATASET);
    let nukes_inst = defaults(nukes_reg);
    let countries_reg = Registration::Chain(&dataset::countries::DATASET);
    let countries_inst = defaults(countries_reg);
    let baked_series = bake::testing::series(&ordinary, nukes_reg, &nukes_inst);
    let baked_countries = bake::testing::states(&ordinary, countries_reg, &countries_inst);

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

    let options = view.options([("top".to_owned(), OptionValue::Count(Some(12)))]).unwrap();
    let bind = bind_fn(&options);
    let project = |hour: i32| {
        let s = state_at(hour);
        let pop = dataset::rows::population(&s);
        let bars_pop = widget_bars::Population { refused: pop.refused, unplaced: pop.unplaced, breakdown: pop.breakdown };
        (s.clone(), widget_bars::project_population(&bind, &s.table, &bars_pop, hour))
    };

    let (s10, m10) = project(10);
    assert_eq!(s10.missing, None);
    let m10 = m10.unwrap();
    let val_col = m10.rows.column(widget_bars::col::VALUE).unwrap();
    let k06 = m10.rows.position(&RowKey::from("K06#6")).expect("slot 6 present with its tag#slot key");
    assert_eq!(m10.rows.cell(k06, val_col).value(), Some(&widget_core::Value::known(Fixed::integer(2))));
    assert!(m10.rows.position(&RowKey::from("K07#7")).is_none(), "slot 7 has no row at hour 10");
    assert!(m10.rows.rows().iter().all(|r| !r.key.as_str().ends_with(&format!("#{STRAY}"))), "stray id is withheld");

    let (_, m15) = project(15);
    let m15 = m15.unwrap();
    let k00 = m15.rows.position(&RowKey::from("K00#0")).expect("slot 0 present at hour 15");
    assert!(matches!(m15.rows.cell(k00, val_col).value(), Some(widget_core::Value::NotRecorded(why)) if why.as_str().contains("not recorded")), "missing count keeps its reason");

    let (_, m35) = project(35);
    let m35 = m35.unwrap();
    assert!(m35.rows.position(&RowKey::from("K03#3")).is_none(), "slot 3 absent while unheld in TagHolders");

    let s47 = state_at(47);
    assert!(s47.missing.is_some(), "gap hour 47 is refused with the darkness reason");
    assert!(s47.table.is_empty());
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
    cell.value().and_then(widget_core::Value::exact).map(Fixed::units)
}

#[test]
fn territory_share_is_the_world_whole_and_each_countrys_part_a_function_of_the_recording_and_pinned() {
    let registration = Registration::Chain(&crate::territory_share::DATASET);
    let instance = defaults(registration);
    let states = bake::testing::states(&campaign(12, 120, ORDINARY), registration, &instance);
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
    let worldless = bake::testing::states(&campaign(12, 120, Variant { world: false, ..ORDINARY }), registration, &instance);
    let (_, _, whole) = part_of(&worldless[&10], None).expect("the whole stays without a world row");
    assert!(not_recorded(&whole).is_some_and(|why| why.contains("whole-world row")), "no world row leaves the whole not recorded, never a sum: {whole:?}");
    let fixed = bake::testing::fixed_campaign();
    let blind = bake::testing::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Territory totals are not known at this hour")), "missing TerritoryTotals refuses the hour by name: {:?}", recorded.missing);
    rekeyed_by_holder_slot(registration);
    pinned(registration, 1, "12046 bytes ac332351113d12b21329dac4f94a6328ca8c4d19b1c7053dbae6fa238384a323");
}

fn share_state(rows: &[(Option<&str>, &str, Option<i64>)]) -> State {
    use dataset::parts::Row;
    let mut state = dataset::Fold::shown(&crate::territory_share::TerritoryShare::new()).clone();
    for &(part, name, value) in rows {
        let value = value.map_or_else(|| widget_core::Value::NotRecorded(Reason::new("not read").unwrap()), |v| widget_core::Value::known(Fixed::integer(i128::from(v))));
        let paint = part.map(|_| Paint::Series(1));
        let row = Row { owner: "world", parent: None, part, name: TextValue::from_option(Some(name), Reason::new("no name").unwrap()), paint, art: None, value, composition: None };
        state.table.push(row.key(), row.cells()).unwrap();
    }
    state
}

fn shares(state: &State) -> (Option<i128>, Vec<(String, Option<i128>)>) {
    let model = crate::territory_share::share(state, 9).unwrap();
    let value = model.rows.column(widget_breakdown::col::VALUE).unwrap();
    let parts = model.rows.rows().iter().map(|row| (row.key.as_str().to_owned(), row.cells[value].value().and_then(widget_core::Value::exact).map(Fixed::units))).collect();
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
    assert_eq!((model.spec.0.form, &*model.spec.0.label), (widget_breakdown::Form::Parts, "Controlled"), "the share is drawn in the parts form");
    let view = &crate::territory_share::SHARE;
    assert_eq!((view.kind, view.view, view.title, view.label), ("territory", "share", "Territory", "Share"), "the old app's kind, view, title and label");
    assert_eq!(view.hosted(), Ok(()));
}

#[test]
fn the_baked_territory_share_counts_the_land_no_country_holds_against_the_world() {
    let registration = Registration::Chain(&crate::territory_share::DATASET);
    let states = bake::testing::states(&campaign(12, 120, ORDINARY), registration, &defaults(registration));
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
            "zq_skiff" => Some(dataset::definitions::SubUnit { group: None, order: 0, naval: Ok(true), naval_order: Some(0), requirements: Vec::new() }),
            "zq_dreadhull" => Some(dataset::definitions::SubUnit { group: None, order: 1, naval: Ok(true), naval_order: Some(1), requirements: Vec::new() }),
            _ => None,
        })
    }

    fn digest(&self, _: &mut dataset::definitions::Hasher) {}
}

fn mix_names() -> dataset::Names {
    let mut names = dataset::Names::default();
    names.insert("zq_skyblade", "Skyblade");
    names.insert("zq_cloudram", "Cloudram");
    names.insert("zq_skiff", "Skiff");
    names.insert("zq_dreadhull", "Dreadhull");
    names.insert("zq_flash_core", "Flash core");
    names.insert("zq_sun_core", "Sun core");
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
            air.push(AirForceTotalRow { slot, roster_planes: total, ..Default::default() });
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
    let states = bake::testing::states(&ordinary, registration, &instance);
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
    assert_eq!(&*at10.table.columns()[col("part:zq_glider")].label, crate::air_force_parts::UNAVAILABLE);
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
    let no_parts = bake::testing::states(&air_mix_campaign(12, 24, ORDINARY, false), registration, &instance);
    let unsplit = &no_parts[&10];
    assert_eq!(unsplit.missing, None, "missing AirForceParts keeps the country totals");
    assert!(unsplit.population.breakdown.as_ref().is_some_and(|why| why.as_str().contains("Air force parts not recorded")), "missing AirForceParts refuses the breakdown by name: {:?}", unsplit.population.breakdown);
    assert!(unsplit.table.columns().iter().all(|c| !c.key.starts_with(dataset::catalogue::PART)), "refused breakdown emits no part columns");
    let fixed = bake::testing::fixed_campaign();
    let blind = bake::testing::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Air force totals are not known at this hour")));
    let rekeyed = bake::testing::stored_digest(&air_mix_campaign(12, 120, Variant { ids: 7000, ..ORDINARY }, true), registration, &instance, &[33, 70]);
    assert_eq!(rekeyed, bake::testing::stored_digest(&ordinary, registration, &instance, &[33, 70]), "air.force-parts is keyed by holder slot");
    bake::testing::check_dataset(&ordinary, registration, &instance, &[33, 70]).unwrap();
    bake::testing::check_dataset(&fixed, registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &[33, 70], 2, "17941 bytes a8ed0c64d2e52afd392e895372cf4469c0b49ec83edcd5e562991dd1bb1ed1d3");
}

#[test]
fn air_force_size_mix_projects_shares_from_baked_parts_and_matches_its_widget() {
    let view = &crate::air_force_parts::MIX;
    let lines = &crate::lines::AIR_FORCE_LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group, view.family), (lines.kind, "mix", lines.title, "Mix", "Air", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Bars(bind_fn) = view.program else { panic!("air-force-size/mix is a bars view") };
    let registration = Registration::Chain(&crate::air_force_parts::DATASET);
    let states = bake::testing::states(&air_mix_campaign(12, 120, ORDINARY, true), registration, &defaults(registration));
    let at10 = &states[&10];
    let pop = dataset::rows::population(at10);
    let bars_pop = widget_bars::Population { refused: pop.refused, unplaced: pop.unplaced, breakdown: pop.breakdown };
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(12)))]).unwrap();
    let model = widget_bars::project_population(&bind_fn(&options), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.spec.0.form, widget_bars::Form::Shares);
    let skyblade = model.rows.columns().iter().position(|c| &*c.label == "Skyblade").expect("Skyblade part column");
    let cloudram = model.rows.columns().iter().position(|c| &*c.label == "Cloudram").expect("Cloudram part column");
    let whole = model.rows.column(widget_bars::col::WHOLE).unwrap();
    let k00 = model.rows.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(model.rows.cell(k00, whole)), Some(30));
    assert_eq!(integer(model.rows.cell(k00, skyblade)), Some(20));
    assert_eq!(integer(model.rows.cell(k00, cloudram)), Some(10));
    let k05 = model.rows.position(&RowKey::from("K05#5")).unwrap();
    assert_eq!(integer(model.rows.cell(k05, whole)), Some(40));
    assert!(not_recorded(model.rows.cell(k05, skyblade)).is_some_and(|why| why.contains("reconcile")));
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K06")]))]).unwrap();
    let model = widget_bars::project_population(&bind_fn(&only), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.rows.len(), 1);
    assert_eq!(model.rows.rows()[0].key.as_str(), "K06#6");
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
            navy.push(NavyTotalRow { slot, roster_ships: total, ..Default::default() });
            match slot {
                0 => {
                    classes.push(NavyClassRow { slot, ownership: 0, class: 20, ships: i64::from(12 + step), strength_raw: Recorded::NotRecorded });
                    classes.push(NavyClassRow { slot, ownership: 0, class: 21, ships: i64::from(6 + step), strength_raw: Recorded::NotRecorded });
                    classes.push(NavyClassRow { slot, ownership: 1, class: 21, ships: 55, strength_raw: Recorded::NotRecorded });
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
    let states = bake::testing::states(&ordinary, registration, &instance);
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
    assert_eq!(&*at10.table.columns()[col("part:class:zq_ironbarge")].label, crate::navy_classes::UNAVAILABLE);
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
    let at15 = &states[&15];
    let k02 = at15.table.position(&RowKey::from("K02#2")).unwrap();
    assert!(not_recorded(at15.table.cell(k02, at15.table.column("ships").unwrap())).is_some());
    assert!(states[&35].table.position(&RowKey::from("K03#3")).is_none());
    assert_eq!(states[&35].population.unplaced, 1);
    assert!(states[&47].missing.is_some());
    assert!(states[&65].table.position(&RowKey::from("K12#5")).is_some());
    let no_classes = bake::testing::states(&navy_mix_campaign(12, 24, ORDINARY, false), registration, &instance);
    let unsplit = &no_classes[&10];
    assert_eq!(unsplit.missing, None);
    assert!(unsplit.population.breakdown.as_ref().is_some_and(|why| why.as_str().contains("Navy classes not recorded")), "{:?}", unsplit.population.breakdown);
    assert!(unsplit.table.columns().iter().all(|c| !c.key.starts_with(dataset::catalogue::PART)));
    let fixed = bake::testing::fixed_campaign();
    let blind = bake::testing::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Navy totals are not known at this hour")));
    let rekeyed = bake::testing::stored_digest(&navy_mix_campaign(12, 120, Variant { ids: 7000, ..ORDINARY }, true), registration, &instance, &[33, 70]);
    assert_eq!(rekeyed, bake::testing::stored_digest(&ordinary, registration, &instance, &[33, 70]), "naval.navy-classes is keyed by holder slot");
    bake::testing::check_dataset(&ordinary, registration, &instance, &[33, 70]).unwrap();
    bake::testing::check_dataset(&fixed, registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &[33, 70], 2, "16116 bytes da3d80a0065c94c5d022a356180aedd0e31113541a3eccf8bb0e6d516bc06198");
}

#[test]
fn navy_size_mix_projects_shares_from_baked_classes_and_matches_its_widget() {
    let view = &crate::navy_classes::MIX;
    let lines = &crate::lines::NAVY_LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group, view.family), (lines.kind, "mix", lines.title, "Mix", "Navy", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Bars(bind_fn) = view.program else { panic!("navy-size/mix is a bars view") };
    let registration = Registration::Chain(&crate::navy_classes::DATASET);
    let states = bake::testing::states(&navy_mix_campaign(12, 120, ORDINARY, true), registration, &defaults(registration));
    let at10 = &states[&10];
    let pop = dataset::rows::population(at10);
    let bars_pop = widget_bars::Population { refused: pop.refused, unplaced: pop.unplaced, breakdown: pop.breakdown };
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(12)))]).unwrap();
    let model = widget_bars::project_population(&bind_fn(&options), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.spec.0.form, widget_bars::Form::Shares);
    let skiff = model.rows.columns().iter().position(|c| &*c.label == "Skiff").expect("Skiff part column");
    let dreadhull = model.rows.columns().iter().position(|c| &*c.label == "Dreadhull").expect("Dreadhull part column");
    let whole = model.rows.column(widget_bars::col::WHOLE).unwrap();
    let k00 = model.rows.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(model.rows.cell(k00, whole)), Some(18));
    assert_eq!(integer(model.rows.cell(k00, skiff)), Some(12));
    assert_eq!(integer(model.rows.cell(k00, dreadhull)), Some(6));
    let k05 = model.rows.position(&RowKey::from("K05#5")).unwrap();
    assert!(not_recorded(model.rows.cell(k05, skiff)).is_some_and(|why| why.contains("reconcile")));
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K06")]))]).unwrap();
    let model = widget_bars::project_population(&bind_fn(&only), &at10.table, &bars_pop, 10).unwrap();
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
                LexicalTokenRow { token: game_model::nukes::NUCLEAR_BOMB_TOKEN, literal: b"zq_flash_core".to_vec() },
                LexicalTokenRow { token: game_model::nukes::THERMONUCLEAR_BOMB_TOKEN, literal: b"zq_sun_core".to_vec() },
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
    let states = bake::testing::states(&ordinary, registration, &instance);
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
    let no_tokens = bake::testing::states(&nuclear_mix_campaign(12, 24, ORDINARY, false), registration, &instance);
    let unsplit = &no_tokens[&10];
    assert_eq!(unsplit.missing, None);
    assert!(unsplit.population.breakdown.as_ref().is_some_and(|why| why.as_str().contains("Lexical tokens not recorded")), "{:?}", unsplit.population.breakdown);
    assert!(unsplit.table.columns().iter().all(|c| !c.key.starts_with(dataset::catalogue::PART)));
    let fixed = bake::testing::fixed_campaign();
    let blind = bake::testing::states(&fixed, registration, &instance);
    let recorded = &blind[&fixed.stretches[0].1];
    assert!(recorded.missing.as_deref().is_some_and(|why| why.starts_with("Nuclear stockpiles are not known at this hour")));
    let rekeyed = bake::testing::stored_digest(&nuclear_mix_campaign(12, 120, Variant { ids: 7000, ..ORDINARY }, true), registration, &instance, &[33, 70]);
    let base = bake::testing::stored_digest(&ordinary, registration, &instance, &[33, 70]);
    assert_eq!(rekeyed, base, "world.nuclear-types is keyed by holder slot");
    let no_stray = bake::testing::stored_digest(&nuclear_mix_campaign(12, 120, Variant { stray: false, ..ORDINARY }, true), registration, &instance, &[33, 70]);
    assert_ne!(no_stray, base, "a stray country id changes Population.unplaced");
    bake::testing::check_dataset(&ordinary, registration, &instance, &[33, 70]).unwrap();
    bake::testing::check_dataset(&fixed, registration, &instance, &[50, 120]).unwrap();
    bake::testing::assert_pin(&ordinary, registration, &instance, &[33, 70], 1, "12310 bytes f44420a0df5c0384b0ab0bf710e06a4717aa03717299e17a229200241224c4fa");
}

#[test]
fn nuclear_arsenal_mix_projects_shares_from_baked_types_and_matches_its_widget() {
    let view = &crate::nuclear_types::MIX;
    let lines = &crate::lines::NUCLEAR_LINES;
    assert_eq!((view.kind, view.view, view.title, view.label, view.group, view.family), (lines.kind, "mix", lines.title, "Mix", "Research", views::Family::Bars));
    assert_eq!(view.hosted(), Ok(()));
    let Program::Bars(bind_fn) = view.program else { panic!("nuclear-arsenal/mix is a bars view") };
    let registration = Registration::Chain(&crate::nuclear_types::DATASET);
    let states = bake::testing::states(&nuclear_mix_campaign(12, 120, ORDINARY, true), registration, &defaults(registration));
    let at10 = &states[&10];
    let pop = dataset::rows::population(at10);
    let bars_pop = widget_bars::Population { refused: pop.refused, unplaced: pop.unplaced, breakdown: pop.breakdown };
    let options = view.options([("top".to_owned(), OptionValue::Count(Some(12)))]).unwrap();
    let model = widget_bars::project_population(&bind_fn(&options), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.spec.0.form, widget_bars::Form::Shares);
    let flash = model.rows.columns().iter().position(|c| &*c.label == "Flash core").expect("Flash core part column");
    let sun = model.rows.columns().iter().position(|c| &*c.label == "Sun core").expect("Sun core part column");
    let whole = model.rows.column(widget_bars::col::WHOLE).unwrap();
    let k00 = model.rows.position(&RowKey::from("K00#0")).unwrap();
    assert_eq!(integer(model.rows.cell(k00, whole)), Some(5));
    assert_eq!(integer(model.rows.cell(k00, flash)), Some(3));
    assert_eq!(integer(model.rows.cell(k00, sun)), Some(2));
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("K06")]))]).unwrap();
    let model = widget_bars::project_population(&bind_fn(&only), &at10.table, &bars_pop, 10).unwrap();
    assert_eq!(model.rows.len(), 1);
    assert_eq!(model.rows.rows()[0].key.as_str(), "K06#6");
}

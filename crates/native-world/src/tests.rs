use std::collections::BTreeMap;
use std::sync::Arc;

use dataset::stream::Reading;
use dataset::testing::{Campaign, holder, recording, snapshot};
use dataset::{Registration, State};
use replay_data::rows::{AirForceTotalRow, CountryGameScoreRow, CountryNukeTotalRow, CountryRow, NavyTotalRow, Recorded, TableId, TagHolderRow, TagNameRow, TerritoryTotalRow};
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

const LINE_VIEWS: &[(&View, u8)] = &[(&crate::lines::AIR_FORCE_LINES, 0), (&crate::lines::NAVY_LINES, 0), (&crate::lines::NUCLEAR_LINES, 0), (&crate::lines::TERRITORY_LINES, 0), (&crate::lines::POLITICAL_POWER_LINES, 5)];

#[test]
fn every_country_line_view_names_its_lines_from_the_labels_and_shows_the_top_countries() {
    let mut source = three_countries(10);
    let slice = slice(&mut source, 10);
    let sides = [views::Side::Read(Arc::new(dataset::testing::holders_of(&labels(), 0)))];
    for &(view, decimals) in LINE_VIEWS {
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

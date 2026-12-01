use std::sync::Arc;

use dataset::State;
use widget_core::model::{Cell, Column, Paint, RowKey, Table};
use widget_core::{Fixed, Reason, TextValue, Value};

use crate::{OptionValue, Program, VIEWS, View, ViewError};

fn all() -> impl Iterator<Item = &'static View> {
    VIEWS.iter().copied()
}

fn find(kind: &str, view: &str) -> Option<&'static View> {
    all().find(|v| v.kind == kind && v.view == view)
}

#[test]
fn registration_enumerates_every_declared_view_and_each_reads_a_registered_dataset() {
    let ids: Vec<String> = all().map(|v| v.id()).collect();
    assert_eq!(ids, ["army-size/race", "army-size/mix", "army-size/table", "factories/race", "factories/mix", "factories/country"]);
    for view in all() {
        let options = view.options(Vec::new()).unwrap();
        let sources = view.sources(&options).unwrap();
        assert_eq!(sources.len(), 1, "{}", view.id());
        assert!(std::ptr::eq(find(view.kind, view.view).unwrap(), view));
    }
}

#[test]
fn an_option_feeds_the_dataset_key_and_bad_values_are_refused_by_name() {
    let race = find("army-size", "race").unwrap();
    let host = race.options([("countFor".to_owned(), OptionValue::Choice(Arc::from("host")))]).unwrap();
    assert_eq!(race.sources(&host).unwrap()[0].to_string(), "land.army?count=host");
    let owner = race.options(Vec::new()).unwrap();
    assert_eq!(race.sources(&owner).unwrap()[0].to_string(), "land.army?count=owner");
    assert!(matches!(race.options([("countFor".to_owned(), OptionValue::Choice(Arc::from("both")))]), Err(ViewError::Option(_))));
    assert!(matches!(race.options([("top".to_owned(), OptionValue::Count(Some(0)))]), Err(ViewError::Option(_))));
    assert!(matches!(race.options([("colour".to_owned(), OptionValue::Toggle(true))]), Err(ViewError::Option(_))));
}

fn factories() -> State {
    let mut columns = vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art")];
    for g in ["military", "naval", "civilian", "all"] {
        for m in ["built", "available", "top-bar"] {
            columns.push(Column::new(format!("{g}.{m}"), g));
        }
    }
    let mut t = Table::new(columns);
    let n = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
    for (tag, base) in [("AAA", 10), ("BBB", 30), ("CCC", 20)] {
        let mut cells = vec![Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap())), Cell::Paint(Paint::Series(0)), Cell::Empty];
        for g in 1..=4 {
            for m in 1..=3 {
                cells.push(n(base * g + m));
            }
        }
        t.push(RowKey::from(tag), cells).unwrap();
    }
    State::new(t)
}

#[test]
fn a_bars_view_is_its_dataset_bound_by_options_with_no_per_hour_code() {
    let race = find("factories", "race").unwrap();
    let Program::Bars(program) = race.program else { panic!("race is a plain binding") };
    let options = race.options([("top".to_owned(), OptionValue::Count(Some(2))), ("mode".to_owned(), OptionValue::Choice(Arc::from("built")))]).unwrap();
    let model = widget_bars::project(&program(&options), &factories().table, 5).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["BBB", "CCC"]);
    let value = model.rows.column(widget_bars::col::VALUE).unwrap();
    assert_eq!(model.rows.cell(0, value).value().and_then(Value::measured), Some(Fixed::integer(121)));
}

#[test]
fn the_one_country_view_transposes_the_chosen_row_and_names_what_is_missing() {
    let view = find("factories", "country").unwrap();
    let Program::BarsAt(program) = view.program else { panic!("the one-country view is per hour") };
    let none = view.options(Vec::new()).unwrap();
    assert!(program(&none, &factories(), &crate::Population::default(), 0).unwrap_err().contains("Choose a country"));
    let ccc = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("CCC"))))]).unwrap();
    let model = program(&ccc, &factories(), &crate::Population::default(), 7).unwrap();
    let keys: Vec<&str> = model.rows.rows().iter().map(|r| r.key.as_str()).collect();
    assert_eq!(keys, ["civilian", "naval", "military"]);
    let gone = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert!(program(&gone, &factories(), &crate::Population::default(), 0).unwrap_err().contains("ZZZ"));
}

fn bound(kind: &str, view: &str, options: Vec<(String, OptionValue)>, state: &State) -> widget_core::model::Valid<widget_bars::BarsModel> {
    let view = find(kind, view).unwrap();
    let Program::Bars(program) = view.program else { panic!("a plain binding") };
    widget_bars::project(&program(&view.options(options).unwrap()), &state.table, 5).unwrap()
}

fn cell_of<'a>(model: &'a widget_bars::BarsModel, row: &str, column: &str) -> &'a Value {
    let r = model.rows.position(&RowKey::from(row)).unwrap();
    model.rows.cell(r, model.rows.column(column).unwrap()).value().unwrap()
}

fn parts_of(model: &widget_bars::BarsModel) -> Vec<String> {
    model.rows.columns().iter().filter(|c| c.key.starts_with(widget_bars::col::PART)).map(|c| c.key.to_string()).collect()
}

#[test]
fn split_bars_by_type_keep_the_factory_count_as_bar_length_and_keep_ranks() {
    let split = bound("factories", "race", vec![("split".to_owned(), OptionValue::Toggle(true))], &factories());
    assert_eq!(split.spec.0.form, widget_bars::Form::Race, "split bars are a race with parts, not a percentage chart");
    assert_eq!(cell_of(&split, "BBB", widget_bars::col::VALUE).measured(), Some(Fixed::integer(122)), "the bar is the country's factory count");
    let rank = split.rows.column(widget_bars::col::RANK).unwrap();
    let ranks: Vec<_> = (0..split.rows.len()).map(|i| split.rows.cell(i, rank).int()).collect();
    assert_eq!(ranks, [Some(1), Some(2), Some(3)]);
    let parts = parts_of(&split);
    assert_eq!(parts.len(), 3);
    assert_eq!(cell_of(&split, "BBB", &parts[0]).measured(), Some(Fixed::integer(32)), "each part is sized by its own amount");
}

#[test]
fn one_negative_factory_count_withholds_only_that_countrys_breakdown() {
    let mut state = factories();
    let naval = state.table.column("naval.available").unwrap();
    let bbb = state.table.position(&RowKey::from("BBB")).unwrap();
    state.table.set(bbb, naval, Cell::Value(Value::known(Fixed::integer(-2))));
    let mix = bound("factories", "mix", Vec::new(), &state);
    let parts = parts_of(&mix);
    assert_eq!(cell_of(&mix, "AAA", &parts[1]).measured(), Some(Fixed::integer(22)), "other countries keep their breakdown");
    assert_eq!(cell_of(&mix, "CCC", &parts[0]).measured(), Some(Fixed::integer(22)));
    assert_eq!(cell_of(&mix, "BBB", widget_bars::col::WHOLE).measured(), Some(Fixed::integer(122)), "the country's own total stays as recorded");
    for p in &parts {
        let v = cell_of(&mix, "BBB", p);
        assert!(v.is_absent() && v.measured().is_none(), "{p}: {v:?}");
    }
    let split = bound("factories", "race", vec![("split".to_owned(), OptionValue::Toggle(true))], &state);
    let parts = parts_of(&split);
    assert_eq!(cell_of(&split, "BBB", widget_bars::col::VALUE).measured(), Some(Fixed::integer(122)));
    assert!(parts.iter().all(|p| cell_of(&split, "BBB", p).measured().is_none()), "the split race withholds the same breakdown");
}

#[test]
fn item_r3_17_an_unbound_country_is_its_own_outcome_not_a_missing_reading() {
    let view = find("factories", "country").unwrap();
    let none = view.options(Vec::new()).unwrap();
    assert_eq!(view.unbound(&none), Some(crate::Choose { option: "country", prompt: "Choose a country to see its factories" }), "no country chosen is a choice to make");
    let ccc = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("CCC"))))]).unwrap();
    assert_eq!(view.unbound(&ccc), None);
    let gone = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("ZZZ"))))]).unwrap();
    assert_eq!(view.unbound(&gone), None, "a chosen country with no reading is not unbound");
    for other in all().filter(|v| v.id() != "factories/country") {
        assert_eq!(other.unbound(&other.options(Vec::new()).unwrap()), None, "{}", other.id());
    }
}

#[test]
fn item_r3_13_the_one_country_view_refuses_a_tag_with_two_holders_by_name() {
    let view = find("factories", "country").unwrap();
    let Program::BarsAt(program) = view.program else { panic!("the one-country view is per hour") };
    let mut state = factories();
    let width = state.table.columns().len();
    for key in ["DDD#3", "DDD#7"] {
        let mut cells = vec![Cell::Value(Value::known(Fixed::integer(4))); width];
        cells[0] = Cell::Text(TextValue::from_option(Some(key), Reason::new("no name").unwrap()));
        cells[1] = Cell::Paint(Paint::Series(0));
        cells[2] = Cell::Empty;
        state.table.push(RowKey::from(key), cells).unwrap();
    }
    let ddd = view.options([("country".to_owned(), OptionValue::Country(Some(Arc::from("DDD"))))]).unwrap();
    let refused = program(&ddd, &state, &crate::Population::default(), 0).unwrap_err();
    assert!(refused.contains("DDD#3") && refused.contains("DDD#7"), "{refused}");
}

fn army() -> State {
    let mut t = Table::new(vec![Column::new("name", "name"), Column::new("paint", "paint"), Column::new("art", "art"), Column::new("battalions", "Battalions"), Column::new("part:infantry", "Infantry"), Column::new("part:armour", "Armour")]);
    let n = |v: i64| Cell::Value(Value::known(Fixed::integer(i128::from(v))));
    for (tag, (infantry, armour)) in [("AAA", (10, 2)), ("BBB", (30, 5)), ("CCC#2", (20, 1))] {
        let name = Cell::Text(TextValue::from_option(Some(tag), Reason::new("no name").unwrap()));
        let armour = if tag == "AAA" { Cell::Empty } else { n(armour) };
        t.push(RowKey::from(tag), vec![name, Cell::Paint(Paint::Series(0)), Cell::Empty, n(infantry + 3), n(infantry), armour]).unwrap();
    }
    State::new(t)
}

#[test]
fn the_army_table_is_one_row_per_country_with_its_total_and_parts_sorted_by_the_total() {
    let view = find("army-size", "table").unwrap();
    assert_eq!(view.family, crate::Family::Table);
    let Program::Table(program) = view.program else { panic!("the army table is a table program") };
    let model = program(&view.options(Vec::new()).unwrap(), &army(), &crate::Population::default(), 9).unwrap();
    assert_eq!(model.hour(), 9);
    let keys: Vec<&str> = model.columns().iter().map(|c| &*c.key).collect();
    assert_eq!(keys[1..], ["country", "battalions", "part:infantry", "part:armour"]);
    let (total, armour) = (model.column("battalions").unwrap(), model.column("part:armour").unwrap());
    assert_eq!(model.spec().sort, Some((u16::try_from(total).unwrap(), widget_core::Direction::Descending)), "sorted by the total, and sortable by any column");
    let row = |tag: &str| model.rows().position(&RowKey::from(tag)).unwrap();
    assert_eq!(model.rows().cell(row("BBB"), total).value().and_then(Value::measured), Some(Fixed::integer(33)));
    assert!(model.rows().cell(row("AAA"), armour).value().is_some_and(|v| v.measured().is_none()), "a part the recording lacks is not recorded, never zero");
    assert_eq!(model.len(), 3);
    let only = view.options([("countries".to_owned(), OptionValue::Countries(vec![Arc::from("CCC")]))]).unwrap();
    let model = program(&only, &army(), &crate::Population::default(), 9).unwrap();
    assert_eq!(model.rows().key(0).as_str(), "CCC#2", "a chosen country keeps its holder rows");
    assert_eq!(model.len(), 1);
    let mut bare = army();
    bare.table = Table::new(vec![Column::new("name", "name")]);
    assert!(program(&view.options(Vec::new()).unwrap(), &bare, &crate::Population::default(), 9).unwrap_err().contains("no battalion totals"));
}

struct Hours {
    chunks: Vec<timeline::Span>,
    hours: Vec<(i32, Vec<u8>)>,
    levels: [Vec<(i32, Vec<u8>)>; dataset::level::LEVELS.len()],
}

impl dataset::chart_read::Source for Hours {
    fn chunks(&self) -> &[timeline::Span] {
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

#[test]
fn a_gone_row_has_no_line_from_that_hour_and_a_missing_one_with_the_absence_text_stays_missing() {
    use dataset::stream::Reading as Stored;
    use widget_core::model::series::{GapKind, Reading};
    const ABSENT: &str = "no row for this country at this hour";
    let mut out = dataset::stream_out::SeriesOut::new(ABSENT);
    let hours: Vec<(i32, Vec<u8>)> = (0..48)
        .map(|hour| {
            out.begin(hour);
            out.lit();
            match hour {
                0 => {
                    out.set(7, Stored::Value(3));
                    out.set(8, Stored::Value(4));
                }
                20 | 36 => {
                    out.gone(7);
                    out.set(8, Stored::Missing(Arc::from(ABSENT)));
                }
                30 => {
                    out.set(7, Stored::Value(5));
                    out.set(8, Stored::Value(6));
                }
                _ => {}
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
    let chunk = timeline::Span::new(0, 47).unwrap();
    let levels = dataset::level::build(chunk, &hours).unwrap();
    let mut source = Hours { chunks: vec![chunk], hours, levels };
    let look = crate::series::Look { measure: "made-up count", format: widget_core::Format::default(), decimals: 0, step: true, absent: ABSENT, name: |key| format!("country {key}") };
    let chart = |source: &mut Hours, last: i32| {
        let read = dataset::chart_read::read(source, None, 0, last, 4).unwrap();
        let gains: Vec<(i32, crate::window::Gain)> = read.gains.iter().map(|g| (0, crate::window::Gain::Series(g.clone()))).collect();
        let edge = read.edge.clone();
        let window = crate::window::Window::new(crate::window::Base::Series(read), 0, last, gains);
        (crate::series::chart(&look, &crate::window::Slice { window, through: last }, last).unwrap(), edge)
    };
    let (read_whole, _) = chart(&mut source, 40);
    let (mut stepped, mut edge) = chart(&mut source, 33);
    let appended = edge.append(&mut source, 40);
    assert_eq!(appended.failed, None);
    let gains: Vec<(i32, crate::window::Gain)> = appended.gains.into_iter().map(|g| (0, crate::window::Gain::Series(g))).collect();
    crate::series::step(&look, &mut stepped, &gains, 40).unwrap();
    for (how, model) in [("read", &read_whole), ("stepped", &stepped)] {
        let at = |key: &str, hour: i32| model.series.line(&RowKey::new(key)).and_then(|line| line.history.at(u64::try_from(hour - model.series.origin()).ok()?)).map(|p| p.reading);
        assert!(matches!(at("7", 33), Some(Reading::Value { .. })), "{how}: key 7 has its value at 33: {:?}", at("7", 33));
        for hour in [36, 40] {
            assert!(matches!(at("7", hour), Some(Reading::Gap { kind: GapKind::NotApplicable, .. })), "{how}: a gone row draws no line from hour 36: {:?}", at("7", hour));
            assert!(matches!(at("8", hour), Some(Reading::Gap { kind: GapKind::NotRecorded, .. })), "{how}: a present row whose reason reads like the absence text is not recorded, not absent: {:?}", at("8", hour));
        }
    }
}

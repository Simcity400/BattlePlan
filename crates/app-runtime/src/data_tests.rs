use std::path::PathBuf;

use serde_json::{Value as Json, json};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let root = std::env::temp_dir().join(format!("bake-data-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    Dir(root)
}

#[test]
fn every_refusal_is_named_with_its_code() {
    let unknown = super::instance("world.factorys", &[]).unwrap_err();
    assert_eq!((unknown.code.as_str(), unknown.class), ("dataset.unknown", app_agent::Class::Usage));
    assert!(unknown.hint.as_deref().unwrap_or_default().contains("world.factories"), "an unknown dataset names the nearest: {unknown:?}");
    assert!(super::instance("production.produced-models", &[]).is_ok(), "a detail window's dataset is read as the window reads it");
    let param = super::instance("land.army", &[("colour".into(), "red".into())]).unwrap_err();
    assert_eq!(param.code, "param.unknown");
    assert!(param.message.contains(super::NOT_A_PARAMETER) && param.message.contains("count="), "{}", param.message);
    let choice = super::instance("land.army", &[("count".into(), "nobody".into())]).unwrap_err();
    assert_eq!(choice.code, "param.choice");
    assert!(choice.message.contains("owner"), "{}", choice.message);
    assert_eq!(super::joins(&["4=3".into()]).unwrap_err().code, "join.invalid");

    let root = dir("refusals");
    let garbage = root.0.join("not-a-recording.battleplan");
    std::fs::write(&garbage, b"these bytes are not a recording").unwrap();
    let why = super::reader::open(&garbage, None, &Default::default(), false).err().expect("garbage doesn't open");
    let unreadable = super::open_failure(&garbage, &why);
    assert_eq!((unreadable.code.as_str(), unreadable.class.exit()), ("recording.unreadable", 1));
    assert!(unreadable.message.contains("not-a-recording"), "the reader's own reason: {}", unreadable.message);
    std::fs::write(&garbage, [b"H4COLUMN".as_slice(), &19u32.to_le_bytes()].concat()).unwrap();
    let why = super::reader::open(&garbage, None, &Default::default(), false).err().expect("a development build's recording doesn't open");
    assert!(why.contains(recording_format::refused::DEVELOPMENT_BUILD), "{why}");
    assert_eq!(super::open_failure(&garbage, &why).code, "recording.olderFormat");
    assert_eq!(super::recording_path(root.0.join("absent.battleplan")).unwrap_err().code, "recording.notFound");
}

#[test]
fn hours_are_the_recordings_game_hours_or_game_dates() {
    assert_eq!(super::when("1234").unwrap(), 1234);
    let hour = super::when("1936.1.1").unwrap();
    assert_eq!(super::date(hour).as_deref(), Some("1936.1.1.1"), "a date without an hour is its first hour");
    assert_eq!(super::when("1936.1.1.13").unwrap(), hour + 12);
    assert_eq!(super::when(&super::date(hour + 500).unwrap()).unwrap(), hour + 500, "the date printed beside an hour reads back as that hour");
    for bad in ["1936.2.30", "1936.1.1.25", "1936.1", "soon"] {
        assert_eq!(super::when(bad).unwrap_err().code, "args.invalid", "{bad}");
    }
    let ask = super::Ask { from: 10, to: 60, every: Some(24), ..Default::default() };
    assert_eq!(ask.hours(), [10, 34, 58, 60], "sampling always reads the last hour asked");
}

#[test]
fn the_datasets_list_names_every_registered_descriptor_and_describe_gives_one() {
    let listed = super::datasets(None, None);
    let listed = listed["datasets"].as_array().unwrap();
    assert_eq!(listed.len(), catalogue::datasets().count());
    assert!(listed.iter().all(|d| d.get("columns").is_none()), "the list stays small: columns are for describe");
    let army = super::describe("land.army").unwrap();
    assert_eq!(army["kind"], "table");
    assert!(army["parameters"].as_array().unwrap().iter().any(|p| p["name"] == "count" && p["default"].is_string()), "{army}");
    assert!(army["columns"].as_array().unwrap().iter().all(|c| c["meaning"].as_str().is_some_and(|m| !m.is_empty())), "{army}");
    assert!(super::datasets(Some("army"), Some("table"))["datasets"].as_array().unwrap().iter().all(|d| d["kind"] == "table"));
}

struct Store(Vec<(&'static str, std::sync::Arc<dataset::State>)>, Vec<i32>);

impl super::Reads for Store {
    fn ask(&mut self, instance: &dataset::Instance, request: &dashboard_engine::Request) -> dashboard_engine::Found {
        if self.1.contains(&request.hour) {
            return dashboard_engine::Found::Nothing;
        }
        match self.0.iter().find(|(name, _)| *name == instance.name()) {
            Some((_, state)) => dashboard_engine::Found::Reading { shows: request.hour, quality: timeline::Quality::Exact, content: dashboard_engine::Content::Table(std::sync::Arc::clone(state)) },
            None => dashboard_engine::Found::Nothing,
        }
    }
}

fn head() -> super::Header {
    super::Header { recording: "invented.battleplan".to_owned(), branch: 1 }
}

fn read(store: &mut dyn super::Reads, dataset: &str, ask: &super::Ask) -> Json {
    let instance = super::instance(dataset, &[]).unwrap();
    super::read(store, &instance, ask, &head(), &|_, _| {}).unwrap()
}

fn at(hour: i32) -> super::Ask {
    super::Ask { from: hour, to: hour, ..Default::default() }
}

#[test]
fn a_series_reading_puts_each_part_under_its_own_measure_in_fixed_columns() {
    let instance = super::instance("land.experience", &[]).unwrap();
    let held: std::collections::BTreeMap<u64, dataset::level::Held> = (0..3u32).map(|part| (views::series::part_key(7, part), dataset::level::Held::Value(i64::from(part + 1) * 100_000))).collect();
    let json = read(&mut Store(vec![("land.experience", views::series::state(instance.descriptor, &held))], vec![]), "land.experience", &at(5));
    let listed: Vec<&str> = json["columns"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap()).collect();
    let rows = json["readings"][0]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{rows:?}");
    for (row, measure) in rows.iter().zip(["army", "navy", "air"]) {
        let row = row.as_array().unwrap();
        assert_eq!(row.len(), listed.len() + 2, "every row is [key, name, ...one cell per column]");
        assert!(row[0].as_str().unwrap().ends_with(measure), "the row key names its measure: {row:?}");
        let held: Vec<&str> = listed.iter().zip(&row[2..]).filter(|(key, cell)| ["army", "navy", "air"].iter().any(|m| key.starts_with(m)) && !cell.is_null()).map(|(key, _)| *key).collect();
        assert_eq!(held.len(), 1, "one measure per part row: {row:?}");
        assert!(held[0].starts_with(measure), "the part is under its own measure: {row:?}");
    }
    assert_eq!(json["note"], json!(super::SERIES_ROW));
}

fn holders(tag: &str, slot: i64, name: &str) -> std::sync::Arc<dataset::State> {
    use widget_core::model::{Cell, Column, RowKey, Table};
    let mut table = Table::new(dataset::holders::HOLDERS.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let number = |v: i64| Cell::Value(widget_core::Value::known(widget_core::Fixed::from(v)));
    let text = |t: &str| Cell::Text(widget_core::TextValue::Known(widget_core::Text::new(t).unwrap()));
    table.push(RowKey::new(format!("{tag}#{slot}@0")), vec![text(name), Cell::Empty, Cell::Empty, text(tag), number(slot), number(0), Cell::Empty]).unwrap();
    std::sync::Arc::new(dataset::State::new(table))
}

#[test]
fn a_table_whose_rows_the_view_names_through_the_holders_is_named_the_same_way() {
    use widget_core::model::{Cell, Column, RowKey, Table};
    let apm = super::instance("players.apm", &[]).unwrap().descriptor;
    let mut table = Table::new(apm.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let mut cells = vec![Cell::Empty; apm.columns.len()];
    cells[apm.columns.iter().position(|c| c.key == views::series::SLOT).unwrap()] = Cell::Int(3);
    table.push(RowKey::new("#3"), cells).unwrap();
    let json = read(&mut Store(vec![("players.apm", std::sync::Arc::new(dataset::State::new(table))), ("world.holders", holders("ZZA", 3, "Zedland"))], vec![]), "players.apm", &at(5));
    let row = &json["readings"][0]["rows"][0];
    assert_eq!((row[0].as_str(), row[1].as_str()), (Some("ZZA#3"), Some("Zedland")), "{row}");
}

fn army_table(rows: &[(&str, widget_core::model::Cell)]) -> std::sync::Arc<dataset::State> {
    use widget_core::model::{Cell, Column, RowKey, Table};
    let army = super::instance("land.army", &[]).unwrap().descriptor;
    let value_column = army.columns.iter().position(|c| c.kind == dataset::CellKind::Value).expect("a value column");
    let mut table = Table::new(army.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    for (key, cell) in rows {
        let mut cells = vec![Cell::Empty; army.columns.len()];
        cells[value_column] = cell.clone();
        table.push(RowKey::new(*key), cells).unwrap();
    }
    std::sync::Arc::new(dataset::State::new(table))
}

#[test]
fn an_hour_that_holds_nothing_is_a_not_recorded_reading_and_the_range_goes_on() {
    use widget_core::model::Cell;
    let state = army_table(&[("AAA", Cell::Value(widget_core::Value::known(widget_core::Fixed::from(5))))]);
    let json = read(&mut Store(vec![("land.army", state)], vec![11]), "land.army", &super::Ask { from: 10, to: 12, ..Default::default() });
    let readings = json["readings"].as_array().unwrap();
    assert_eq!(readings.len(), 3, "the range is read past the hour that holds nothing: {json}");
    let reason = readings[1]["notRecorded"].as_u64().expect("the empty hour names why") as usize;
    assert!(json["reasons"][reason].as_str().unwrap().contains("not recorded"), "{json}");
    assert!(readings[1].get("rows").is_none(), "a not-recorded hour has no rows, never zeros");
    assert_eq!(readings[2]["rows"].as_array().unwrap().len(), 1);
}

#[test]
fn values_not_recorded_sort_last_and_never_read_as_zero() {
    use widget_core::model::Cell;
    let known = |v: i64| Cell::Value(widget_core::Value::known(widget_core::Fixed::from(v)));
    let missing = Cell::Value(widget_core::Value::NotRecorded(widget_core::Reason::new("not read").unwrap()));
    let state = army_table(&[("LOW", known(1)), ("GONE", missing), ("ZERO", Cell::Value(widget_core::Value::Zero)), ("HIGH", known(9))]);
    let army = super::instance("land.army", &[]).unwrap().descriptor;
    let column = army.columns.iter().find(|c| c.kind == dataset::CellKind::Value).unwrap().key.to_owned();
    let sorted = |desc: bool| {
        let ask = super::Ask { from: 5, to: 5, columns: vec![column.clone()], sort: Some(column.clone()), desc, ..Default::default() };
        let json = read(&mut Store(vec![("land.army", state.clone())], vec![]), "land.army", &ask);
        (json["readings"][0]["rows"].as_array().unwrap().iter().map(|row| (row[0].as_str().unwrap().to_owned(), row[2].clone())).collect::<Vec<_>>(), json)
    };
    let (up, json) = sorted(false);
    assert_eq!(up.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(), ["ZERO", "LOW", "HIGH", "GONE"]);
    let (down, _) = sorted(true);
    assert_eq!(down.iter().map(|(key, _)| key.as_str()).collect::<Vec<_>>(), ["HIGH", "LOW", "ZERO", "GONE"], "a missing value sorts last either way");
    let gone = &up[3].1;
    assert_eq!(gone["notRecorded"].as_u64().map(|at| json["reasons"][at as usize].clone()), Some(json!("not read")));
    assert_eq!(up[0].1, json!(0), "a recorded zero is a bare 0");
    let ask = super::Ask { from: 5, to: 5, keys: vec!["HIGH".into()], ..Default::default() };
    assert_eq!(read(&mut Store(vec![("land.army", state.clone())], vec![]), "land.army", &ask)["readings"][0]["rows"].as_array().unwrap().len(), 1);
    let unknown = super::read(&mut Store(vec![], vec![]), &super::instance("land.army", &[]).unwrap(), &super::Ask { from: 5, to: 5, columns: vec!["nope".into()], ..Default::default() }, &head(), &|_, _| {}).unwrap_err();
    assert_eq!(unknown.code, "column.unknown");
}

#[test]
fn a_reply_is_paged_by_rows_across_readings() {
    use widget_core::model::Cell;
    let known = |v: i64| Cell::Value(widget_core::Value::known(widget_core::Fixed::from(v)));
    let state = army_table(&[("A", known(1)), ("B", known(2)), ("C", known(3))]);
    let full = read(&mut Store(vec![("land.army", state)], vec![]), "land.army", &super::Ask { from: 1, to: 2, ..Default::default() });
    assert_eq!(super::rows(&full), 6);
    let mut first = full.clone();
    super::page(&mut first, 4, 0);
    assert_eq!((super::rows(&first), first["truncated"].clone(), first["next"].clone()), (4, json!(true), json!("r4")));
    let mut second = full.clone();
    super::page(&mut second, 4, super::cursor(Some("r4")).unwrap());
    assert_eq!((super::rows(&second), second["truncated"].clone()), (2, json!(false)));
    assert_eq!(second["readings"].as_array().unwrap().len(), 1, "a reading wholly before the page is left out");
    let mut csv = Vec::new();
    super::csv(&full, &mut csv).unwrap();
    assert!(String::from_utf8(csv).unwrap().lines().skip(1).all(|line| line.ends_with(",recorded") || line.ends_with(",empty")));
}

struct Runs(std::sync::Arc<views::Window>);

impl super::Reads for Runs {
    fn ask(&mut self, instance: &dataset::Instance, request: &dashboard_engine::Request) -> dashboard_engine::Found {
        if instance.name() != "diplomacy.pacts" || request.window.is_none() {
            return dashboard_engine::Found::Nothing;
        }
        dashboard_engine::Found::Reading { shows: request.hour, quality: timeline::Quality::Exact, content: dashboard_engine::Content::Window(views::Slice { window: std::sync::Arc::clone(&self.0), through: request.hour }) }
    }
}

#[test]
fn a_history_is_read_as_the_runs_open_at_an_hour_or_over_a_range_with_its_gaps() {
    use dataset::stream::{Dark, Record};
    let sight = || Record::Sight { absent: std::sync::Arc::from("") };
    let open = |key: u64, lane: u64| Record::Open { key, lane, id: 0, known: true };
    let gains = vec![
        (10, views::Gain::History { hour: 10, records: vec![sight(), open(1, 7)] }),
        (12, views::Gain::History { hour: 12, records: vec![sight(), Record::Close { key: 1 }, open(2, 8)] }),
        (14, views::Gain::History { hour: 14, records: vec![Record::Dark(Dark::Gap(std::sync::Arc::from("not recorded here")))] }),
        (16, views::Gain::History { hour: 16, records: vec![sight(), open(2, 8)] }),
    ];
    let mut store = Runs(views::Window::new(views::Base::History { from: 10 }, 10, 20, gains));
    let at = read(&mut store, "diplomacy.pacts", &at(11));
    let runs = at["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "only the run open at the hour: {at}");
    assert_eq!((runs[0][0].as_u64(), runs[0][1].as_u64(), runs[0][3].as_i64()), (Some(1), Some(7), Some(10)));
    assert!(runs[0][4].is_null(), "a run still open at the hour has no end: {at}");
    let over = read(&mut store, "diplomacy.pacts", &super::Ask { from: 10, to: 20, ..Default::default() });
    let keys: Vec<(u64, i64, Option<i64>)> = over["runs"].as_array().unwrap().iter().map(|r| (r[0].as_u64().unwrap(), r[3].as_i64().unwrap(), r[4].as_i64())).collect();
    assert_eq!(keys, [(1, 10, Some(11)), (2, 12, Some(13)), (2, 16, None)], "every run the range touches, an open one without an end: {over}");
    assert_eq!(over["runDates"].as_array().unwrap().len(), 3, "dates run beside the runs");
    let gaps = over["gaps"].as_array().unwrap();
    assert_eq!((gaps.len(), gaps[0]["first"]["hour"].as_i64(), gaps[0]["last"]["hour"].as_i64()), (1, Some(14), Some(15)), "{over}");
    let mut csv = Vec::new();
    super::csv(&over, &mut csv).unwrap();
    assert_eq!(String::from_utf8(csv).unwrap().lines().filter(|line| line.starts_with("run,")).count(), 3);
}

use std::path::PathBuf;
use serde_json::Value as Json;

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

fn refused(args: &[&str]) -> super::Refused {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match super::command(&args, &mut Vec::new()) {
        Ok(()) => panic!("{args:?} was refused"),
        Err(refused) => refused,
    }
}

#[test]
fn every_refusal_is_named_and_exits_non_zero() {
    let unknown = refused(&["read", "invented.battleplan", "world.factorys", "--hour", "5"]);
    assert_eq!(unknown.code, 2);
    assert!(unknown.why.contains(super::UNKNOWN_DATASET) && unknown.why.contains("world.factories"), "an unknown dataset names the nearest: {}", unknown.why);
    let detail = refused(&["read", "invented.battleplan", "production.produced-models", "--hour", "5"]);
    assert!(!detail.why.contains(super::UNKNOWN_DATASET), "a detail window's dataset is read as the window reads it: {}", detail.why);

    let param = refused(&["read", "invented.battleplan", "land.army", "--param", "colour=red", "--hour", "5"]);
    assert_eq!(param.code, 2);
    assert!(param.why.contains(super::NOT_A_PARAMETER) && param.why.contains("count="), "a parameter that is not the dataset's names the ones it has: {}", param.why);
    let choice = refused(&["read", "invented.battleplan", "land.army", "--param", "count=nobody", "--hour", "5"]);
    assert!(choice.why.contains(super::NOT_A_CHOICE) && choice.why.contains("owner"), "{}", choice.why);

    assert_eq!(refused(&[]).code, 2);
    assert_eq!(refused(&["read", "invented.battleplan", "world.factories"]).code, 2, "an hour is asked for");
    assert_eq!(refused(&["read", "invented.battleplan", "world.factories", "--from", "9", "--to", "3"]).code, 2);
    assert_eq!(refused(&["read", "invented.battleplan", "world.factories", "--hour", "Smarch 3"]).code, 2);

    let root = dir("refusals");
    let garbage = root.0.join("not-a-recording.battleplan");
    std::fs::write(&garbage, b"these bytes are not a recording").unwrap();
    let unreadable = refused(&["read", &garbage.display().to_string(), "world.factories", "--hour", "5"]);
    assert_eq!(unreadable.code, 1);
    assert!(unreadable.why.contains(super::UNREADABLE) && unreadable.why.contains("not-a-recording"), "the reader's own reason: {}", unreadable.why);
    std::fs::write(&garbage, [b"H4COLUMN".as_slice(), &12u32.to_le_bytes()].concat()).unwrap();
    let old = refused(&["read", &garbage.display().to_string(), "world.factories", "--hour", "5"]);
    assert_eq!(old.code, 1);
    assert!(old.why.contains("BattlePlan recording format 12 is no longer supported."));
}

#[test]
fn hours_are_the_recordings_game_hours_or_game_dates() {
    assert_eq!(super::when("1234").unwrap(), 1234);
    let hour = super::when("1936.1.1").unwrap();
    assert_eq!(super::date(hour).as_deref(), Some("1936.1.1.1"), "a date without an hour is its first hour");
    assert_eq!(super::when("1936.1.1.13").unwrap(), hour + 12);
    assert_eq!(super::when(&super::date(hour + 500).unwrap()).unwrap(), hour + 500, "the date printed beside an hour reads back as that hour");
    for bad in ["1936.2.30", "1936.1.1.25", "1936.1", "soon"] {
        assert_eq!(super::when(bad).unwrap_err().code, 2, "{bad}");
    }
}

#[test]
fn the_datasets_list_gives_every_registered_descriptor() {
    let mut out = Vec::new();
    super::datasets(true, &mut out).unwrap();
    let json: Json = serde_json::from_slice(&out).unwrap();
    let listed = json.as_array().unwrap();
    assert_eq!(listed.len(), catalogue::datasets().count());
    let army = listed.iter().find(|d| d["name"] == "land.army").expect("land.army is listed");
    assert_eq!(army["kind"], "table");
    assert!(army["parameters"].as_array().unwrap().iter().any(|p| p["name"] == "count" && p["default"].is_string()), "{army}");
    assert!(army["columns"].as_array().unwrap().iter().all(|c| c["meaning"].as_str().is_some_and(|m| !m.is_empty())), "{army}");
    let mut text = Vec::new();
    super::datasets(false, &mut text).unwrap();
    let text = String::from_utf8(text).unwrap();
    assert!(catalogue::datasets().all(|d| text.contains(d.name())), "the plain list names every dataset");
}

struct Store(Vec<(&'static str, std::sync::Arc<dataset::State>)>);

impl super::Reads for Store {
    fn ask(&mut self, instance: &dataset::Instance, _request: &dashboard_engine::Request) -> dashboard_engine::Found {
        match self.0.iter().find(|(name, _)| *name == instance.name()) {
            Some((_, state)) => dashboard_engine::Found::Reading { shows: 5, quality: timeline::Quality::Exact, content: dashboard_engine::Content::Table(std::sync::Arc::clone(state)) },
            None => dashboard_engine::Found::Nothing,
        }
    }
}

fn written(store: &mut Store, dataset: &str) -> Json {
    let instance = super::instance(dataset, &[]).unwrap();
    let header = super::Header { recording: "invented.battleplan".to_owned(), branch: 1 };
    let mut out = Vec::new();
    super::write(store, &instance, 5, 5, super::Format::Json, &header, &mut out).unwrap();
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn a_series_reading_puts_each_part_under_its_own_measure_and_lists_every_cell_it_writes() {
    let instance = super::instance("land.experience", &[]).unwrap();
    let held: std::collections::BTreeMap<u64, dataset::level::Held> = (0..3u32).map(|part| (views::series::part_key(7, part), dataset::level::Held::Value(i64::from(part + 1) * 100_000))).collect();
    let json = written(&mut Store(vec![("land.experience", views::series::state(instance.descriptor, &held))]), "land.experience");
    let listed: Vec<&str> = json["columns"].as_array().unwrap().iter().map(|c| c["key"].as_str().unwrap()).collect();
    let rows = json["readings"][0]["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{rows:?}");
    for (row, measure) in rows.iter().zip(["army", "navy", "air"]) {
        let cells = row["cells"].as_object().unwrap();
        let measures: Vec<&String> = cells.keys().filter(|key| key.starts_with("army") || key.starts_with("navy") || key.starts_with("air")).collect();
        assert_eq!(measures.len(), 1, "one measure per part row: {row}");
        assert!(measures[0].starts_with(measure), "the part is under its own measure: {row}");
        assert!(row["key"].as_str().unwrap().ends_with(measures[0].as_str()), "the row key names its measure: {row}");
        assert!(cells.keys().all(|key| listed.contains(&key.as_str())), "every cell written is a listed column {listed:?}: {row}");
    }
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
    let json = written(&mut Store(vec![("players.apm", std::sync::Arc::new(dataset::State::new(table))), ("world.holders", holders("ZZA", 3, "Zedland"))]), "players.apm");
    let row = &json["readings"][0]["rows"][0];
    assert_eq!(row["name"]["value"], "Zedland", "{row}");
    assert_eq!(row["key"], "ZZA#3", "{row}");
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
    let instance = super::instance("diplomacy.pacts", &[]).unwrap();
    let header = super::Header { recording: "invented.battleplan".to_owned(), branch: 1 };
    let read = |store: &mut Runs, from: i32, to: i32| {
        let mut out = Vec::new();
        super::write(store, &instance, from, to, super::Format::Json, &header, &mut out).unwrap();
        serde_json::from_slice::<Json>(&out).unwrap()
    };
    let at = read(&mut store, 11, 11);
    let runs = at["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 1, "only the run open at the hour: {at}");
    assert_eq!((runs[0]["key"].as_u64(), runs[0]["lane"].as_u64(), runs[0]["start"].as_i64()), (Some(1), Some(7), Some(10)));
    assert!(runs[0]["end"].is_null(), "a run still open at the hour has no end: {at}");
    let over = read(&mut store, 10, 20);
    let keys: Vec<(u64, i64, Option<i64>)> = over["runs"].as_array().unwrap().iter().map(|r| (r["key"].as_u64().unwrap(), r["start"].as_i64().unwrap(), r["end"].as_i64())).collect();
    assert_eq!(keys, [(1, 10, Some(11)), (2, 12, Some(13)), (2, 16, None)], "every run the range touches, an open one without an end: {over}");
    let gaps = over["gaps"].as_array().unwrap();
    assert_eq!((gaps.len(), gaps[0]["first"].as_i64(), gaps[0]["last"].as_i64()), (1, Some(14), Some(15)), "{over}");
    let mut csv = Vec::new();
    super::write(&mut store, &instance, 10, 20, super::Format::Csv, &header, &mut csv).unwrap();
    assert_eq!(String::from_utf8(csv).unwrap().lines().filter(|line| line.starts_with("run,")).count(), 3);
}

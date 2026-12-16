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
    let refused = |path: &std::path::Path| {
        let unread = super::reader::open(path, None, &Default::default(), false).err().expect("the file doesn't open");
        let super::reader::Cause::Recording(unopened) = unread.cause else { panic!("{unread:?} is the recording's own refusal") };
        super::open_failure(path, &unread.why, unopened)
    };
    let unreadable = refused(&garbage);
    assert_eq!((unreadable.code.as_str(), unreadable.class.exit()), ("recording.unreadable", 1));
    assert!(unreadable.message.contains("not-a-recording"), "the reader's own reason: {}", unreadable.message);
    std::fs::write(&garbage, [b"H4COLUMN".as_slice(), &19u32.to_le_bytes()].concat()).unwrap();
    let older = refused(&garbage);
    assert!(older.message.contains(recording_format::refused::DEVELOPMENT_BUILD), "{}", older.message);
    assert_eq!(older.code, "recording.olderFormat");
    std::fs::write(&garbage, recording_format::header::MAGIC.iter().copied().chain((recording_format::header::FORMAT + 1).to_le_bytes()).collect::<Vec<_>>()).unwrap();
    assert_eq!(refused(&garbage).code, "recording.newerFormat");
    assert_eq!(super::open_failure(&garbage, "it was there a moment ago", super::Unopened::of_file(&garbage)).code, "recording.newerFormat", "a refusal that arrives only as a sentence is named by the file it refused");
    let newer = root.0.join("newer campaigns").join("gone.battleplan");
    let gone = super::open_failure(&newer, &format!("The recording {} isn’t there any more.", newer.display()), super::Unopened::of_file(&newer));
    assert_eq!(gone.code, "recording.unreadable", "a path that says newer is not a newer recording: {}", gone.message);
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

struct ByHour(Vec<Option<std::sync::Arc<dataset::State>>>);

impl super::Reads for ByHour {
    fn ask(&mut self, _: &dataset::Instance, request: &dashboard_engine::Request) -> dashboard_engine::Found {
        let hour = request.hour;
        let Some(reading) = self.0.get(hour as usize) else { return dashboard_engine::Found::Outside };
        match reading {
            Some(state) => dashboard_engine::Found::Reading { shows: hour, quality: timeline::Quality::Exact, content: dashboard_engine::Content::Table(state.clone()) },
            None => dashboard_engine::Found::Gap(dataset::live::Gap { first: hour, last: hour, reason: "campaign reloaded".into() }),
        }
    }
}

fn assert_streams(store: &mut dyn super::Reads, instance: &dataset::Instance, ask: &super::Ask, page: super::PageAsk, result: &Json) {
    let mut streamed = Vec::new();
    super::stream_json(store, instance, ask, &head(), page, None, false, &mut streamed, &|_, _| {}).unwrap();
    assert_eq!(serde_json::from_slice::<Json>(&streamed).unwrap(), *result);
    let mut csv = Vec::new();
    super::stream_csv(store, instance, ask, page, &mut csv, &|_, _| {}).unwrap();
    let mut expected_csv = Vec::new();
    super::csv(result, &mut expected_csv).unwrap();
    assert_eq!(csv, expected_csv);
}

fn assert_session_and_mcp_read(result: Json) {
    use app_agent::{Reply, channel, mcp, registry};
    let envelope = Reply::ok(result).into_envelope("data read");
    let mut frame = Vec::new();
    channel::write_frame(&mut frame, &envelope).unwrap();
    let received = channel::read_frame(&mut frame.as_slice()).unwrap().unwrap();
    let tool = mcp::result(registry::find("data read").unwrap(), &Reply::from_envelope(&received).unwrap());
    let answer: Json = serde_json::from_str(tool["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(answer, envelope);
}

fn head() -> super::Header {
    super::Header { recording: "invented.battleplan".to_owned(), branch: 1, warnings: Vec::new() }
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
    let ask = super::Ask { columns: vec!["part".into()], sort: Some("air".into()), desc: true, ..at(5) };
    let sorted = read(&mut Store(vec![("land.experience", views::series::state(instance.descriptor, &held))], vec![]), "land.experience", &ask);
    assert_eq!(sorted["readings"][0]["rows"][0][2], 2, "sorting by air puts the air measure before rows with no air cell");
}

#[test]
fn faction_strength_keeps_recorded_ids_and_names_in_json_and_csv() {
    use dataset::level::Held;
    use widget_core::model::{Cell, Column, RowKey, Table};

    let strength = super::instance("wars.faction-strength", &[]).unwrap();
    let names = &dataset::factions::FACTION_NAMES;
    let mut table = Table::new(names.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let text = |t: &str| Cell::Text(widget_core::TextValue::Known(widget_core::Text::new(t).unwrap()));
    for (key, name) in [("faction#42", "Grey Accord"), ("faction#7000000001", "Ember Pact")] {
        table.push(RowKey::new(key), vec![text(name), text(key), Cell::Empty]).unwrap();
    }
    let held = std::collections::BTreeMap::from([(42, Held::Value(110)), (7_000_000_001, Held::Value(60))]);
    let mut store = Store(vec![
        (strength.name(), views::series::state(strength.descriptor, &held)),
        (names.name, std::sync::Arc::new(dataset::State::new(table))),
        ("world.holders", holders("ZZA", 1, "Zedland")),
    ], vec![]);
    let ask = super::Ask { columns: vec!["factories".into(), "slot".into(), "part".into(), "key".into()], ..at(10) };
    let result = read(&mut store, strength.name(), &ask);
    assert_eq!(result["readings"][0]["rows"], json!([
        ["faction#42", "Grey Accord", 110, null, null, 42],
        ["faction#7000000001", "Ember Pact", 60, null, null, 7_000_000_001u64]
    ]));
    let mut csv = Vec::new();
    super::csv(&result, &mut csv).unwrap();
    let csv = String::from_utf8(csv).unwrap();
    assert!(csv.contains(",faction#42,Grey Accord,factories,110,recorded"), "{csv}");
    assert!(csv.contains(",faction#7000000001,Ember Pact,key,7000000001,recorded"), "{csv}");
    assert_streams(&mut store, &strength, &ask, super::PageAsk::default(), &result);
    assert_session_and_mcp_read(result);

    let id = u64::MAX - 1;
    let held = std::collections::BTreeMap::from([(id, Held::Value(0))]);
    let mut store = Store(vec![(strength.name(), views::series::state(strength.descriptor, &held))], vec![]);
    let result = read(&mut store, strength.name(), &ask);
    let row = &result["readings"][0]["rows"][0];
    assert_eq!(row[0], format!("faction#{id}"));
    assert_eq!(row[5], id);
    let why = row[1]["notRecorded"].as_u64().unwrap() as usize;
    assert!(result["reasons"][why].as_str().unwrap().contains(names.name));
    assert_streams(&mut store, &strength, &ask, super::PageAsk::default(), &result);
    assert_session_and_mcp_read(result);
}

#[test]
fn binary_fuel_units_stay_exact_in_json_csv_sessions_and_mcp() {
    use dataset::level::Held;
    use views::series::part_key;

    let instance = super::instance("economy.fuel", &[]).unwrap();
    let held = [
        (part_key(7, 0), Held::Value(50_000 * 32_768 + 1)),
        (part_key(7, 1), Held::AtLeast(i64::MAX, "partial tank".into())),
    ].into();
    let mut store = Store(vec![("economy.fuel", views::series::state(instance.descriptor, &held))], vec![]);
    for sort in [None, Some("fuel".into())] {
        let ask = super::Ask { columns: vec!["fuel".into(), "capacity".into()], sort, ..at(5) };
        let result = read(&mut store, instance.name(), &ask);
        let rows = &result["readings"][0]["rows"];
        assert_eq!(rows[0][2].to_string(), "50000.000030517578125");
        assert_eq!(rows[1][3]["atLeast"].to_string(), "281474976710655.999969482421875");
        let mut csv = Vec::new();
        super::csv(&result, &mut csv).unwrap();
        let text = String::from_utf8(csv).unwrap();
        assert!(text.contains(",fuel,50000.000030517578125,recorded"), "{text}");
        assert!(text.contains(",capacity,281474976710655.999969482421875,atLeast: partial tank"), "{text}");
        assert_streams(&mut store, &instance, &ask, super::PageAsk::default(), &result);

        assert_session_and_mcp_read(result);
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
    let instance = super::instance("players.apm", &[]).unwrap();
    let apm = instance.descriptor;
    let mut table = Table::new(apm.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let mut cells = vec![Cell::Empty; apm.columns.len()];
    cells[apm.columns.iter().position(|c| c.key == views::series::SLOT).unwrap()] = Cell::Int(3);
    table.push(RowKey::new("#3"), cells).unwrap();
    let mut state = dataset::State::new(table);
    state.population.unplaced = 1;
    state.population.refused = Some(widget_core::Reason::new("No slot for one country").unwrap());
    state.population.breakdown = Some(widget_core::Reason::new("Breakdown unavailable").unwrap());
    let mut store = Store(vec![("players.apm", std::sync::Arc::new(state)), ("world.holders", holders("ZZA", 3, "Zedland"))], vec![]);
    let json = read(&mut store, instance.name(), &at(5));
    let row = &json["readings"][0]["rows"][0];
    assert_eq!((row[0].as_str(), row[1].as_str()), (Some("ZZA#3"), Some("Zedland")), "{row}");
    let notes = &json["readings"][0]["notes"];
    assert_eq!(notes["unplaced"], 1);
    for (key, why) in [("refused", "No slot for one country"), ("breakdown", "Breakdown unavailable")] {
        let reason = notes[key]["notRecorded"].as_u64().unwrap() as usize;
        assert_eq!(json["reasons"][reason], why);
    }
    let mut csv = Vec::new();
    super::csv(&json, &mut csv).unwrap();
    let text = String::from_utf8(csv).unwrap();
    assert!(text.contains(",*,*,unplaced,1,recorded"), "{text}");
    assert!(text.contains(",*,*,refused,notRecorded,notRecorded: No slot for one country"), "{text}");
    assert_streams(&mut store, &instance, &at(5), super::PageAsk::default(), &json);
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
fn a_table_read_in_part_says_so_in_json_and_csv_with_no_value() {
    use widget_core::model::Cell;
    let mut state = (*army_table(&[("AAA", Cell::Value(widget_core::Value::known(widget_core::Fixed::from(5))))])).clone();
    state.missing = Some(widget_core::missing::Missing::part("Divisions were read in part at this hour"));
    let instance = super::instance("land.army", &[]).unwrap();
    let mut store = Store(vec![("land.army", std::sync::Arc::new(state))], vec![]);
    let json = read(&mut store, "land.army", &at(5));
    let missing = &json["readings"][0]["notes"]["missing"];
    assert!(missing["partial"].is_null(), "a part read has no value: {missing}");
    assert_eq!(json["reasons"][missing["reason"].as_u64().unwrap() as usize], "Divisions were read in part at this hour");
    let mut csv = Vec::new();
    super::csv(&json, &mut csv).unwrap();
    let text = String::from_utf8(csv).unwrap();
    assert!(text.contains(",*,*,missing,,partial: Divisions were read in part at this hour"), "the reason stays out of the value column: {text}");
    assert_streams(&mut store, &instance, &at(5), super::PageAsk::default(), &json);
}

#[test]
fn a_list_cell_reads_the_same_in_csv_sorted_or_not() {
    use widget_core::model::{Cell, Column, RowKey, Table};
    let instance = super::instance("air.aces", &[]).unwrap();
    let aces = instance.descriptor;
    let mut table = Table::new(aces.columns.iter().map(|c| Column::new(c.key, c.label)).collect());
    let mut cells = vec![Cell::Empty; aces.columns.len()];
    let planes = vec![widget_core::TextValue::Known(widget_core::Text::new("Bf 109 E").unwrap()), widget_core::TextValue::NotRecorded(widget_core::Reason::new("The second design was not read").unwrap())];
    cells[aces.columns.iter().position(|c| c.key == "aircraft").unwrap()] = Cell::List(planes.into());
    table.push(RowKey::new("ace#1"), cells).unwrap();
    let mut store = Store(vec![("air.aces", std::sync::Arc::new(dataset::State::new(table)))], vec![]);
    for ask in [at(5), super::Ask { sort: Some("aircraft".to_owned()), ..at(5) }] {
        let json = read(&mut store, instance.name(), &ask);
        let mut csv = Vec::new();
        super::csv(&json, &mut csv).unwrap();
        let text = String::from_utf8(csv).unwrap();
        assert!(text.contains(",aircraft,Bf 109 E; notRecorded,notRecorded: The second design was not read"), "a list is its items joined, in the state of the first item not recorded: {text}");
        assert_streams(&mut store, &instance, &ask, super::PageAsk::default(), &json);
    }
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
    let instance = super::instance("land.army", &[]).unwrap();
    let ask = super::Ask { from: 5, to: 6, columns: vec!["divisions".into()], sort: Some(column), desc: true, ..Default::default() };
    let mut store = Store(vec![("land.army", state.clone())], vec![]);
    let page = super::PageAsk { after: 2, limit: 3 };
    let result = super::read_paged(&mut store, &instance, &ask, &head(), page, &|_, _| {}).unwrap();
    assert_eq!(result["columns"].as_array().unwrap().len(), 1);
    assert_eq!(result["columns"][0]["key"], "divisions");
    assert_eq!(result["readings"][0]["rows"], json!([["ZERO", null, null], ["GONE", null, null]]));
    assert_eq!(result["readings"][1]["rows"], json!([["HIGH", null, null]]));
    assert_eq!(result["next"], "r5");
    assert_streams(&mut store, &instance, &ask, page, &result);
    let ask = super::Ask { from: 5, to: 5, keys: vec!["HIGH".into()], ..Default::default() };
    assert_eq!(read(&mut Store(vec![("land.army", state.clone())], vec![]), "land.army", &ask)["readings"][0]["rows"].as_array().unwrap().len(), 1);
    let unknown = super::read(&mut Store(vec![], vec![]), &super::instance("land.army", &[]).unwrap(), &super::Ask { from: 5, to: 5, columns: vec!["nope".into()], ..Default::default() }, &head(), &|_, _| {}).unwrap_err();
    assert_eq!(unknown.code, "column.unknown");
}

#[test]
fn column_families_return_the_requested_members_and_keep_their_reasons() {
    use widget_core::model::{Cell, Column, RowKey, Table};
    let instance = super::instance("economy.trade", &[]).unwrap();
    let mut first = Table::new(vec![Column::new("part:1", "First")]);
    first.push(RowKey::new("2>7"), vec![Cell::Int(5)]).unwrap();
    first.push(RowKey::new("2>8"), vec![Cell::Int(4)]).unwrap();
    let first = std::sync::Arc::new(dataset::State::new(first));
    let mut table = Table::new(vec![Column::new("part:1", "First"), Column::new("part:12", "Twelfth"), Column::new("ic:12", "Twelfth")]);
    let missing = Cell::Value(widget_core::Value::NotRecorded(widget_core::Reason::new("delivery unavailable").unwrap()));
    table.push(RowKey::new("2>7"), vec![Cell::Int(8), missing, Cell::Int(6)]).unwrap();
    let mut store = ByHour(vec![Some(first.clone()), Some(std::sync::Arc::new(dataset::State::new(table))), Some(first)]);
    for (selection, expected) in [("part:", vec!["part:1", "part:12"]), ("part:12", vec!["part:12"])] {
        let ask = super::Ask { from: 0, to: 2, columns: vec![selection.into()], ..Default::default() };
        let result = read(&mut store, instance.name(), &ask);
        let columns = result["columns"].as_array().unwrap();
        assert_eq!(columns.iter().map(|c| c["key"].as_str().unwrap()).collect::<Vec<_>>(), expected);
        let last = columns.last().unwrap();
        assert_eq!(last["label"], "Twelfth");
        assert_eq!(last["unit"], "Units Per Day");
        for hour in [0, 2] {
            let row = result["readings"][hour]["rows"][0].as_array().unwrap();
            assert_eq!(row.len(), 2 + columns.len(), "each hour has a cell for every selected family member");
            assert_eq!(row.last(), Some(&Json::Null));
        }
        let row = result["readings"][1]["rows"][0].as_array().unwrap();
        let reason = row.last().unwrap()["notRecorded"].as_u64().unwrap() as usize;
        assert_eq!(result["reasons"][reason], "delivery unavailable");
        assert_streams(&mut store, &instance, &ask, super::PageAsk::default(), &result);
    }

    let ask = super::Ask { from: 0, to: 1000, columns: vec!["part:".into()], keys: vec!["2>7".into()], sort: Some("part:12".into()), ..Default::default() };
    let page = super::PageAsk { after: 0, limit: 2 };
    let result = super::read_paged(&mut store, &instance, &ask, &head(), page, &|_, _| {}).unwrap();
    assert_eq!(result["columns"][1]["key"], "part:12", "discovery counts only the rows matching the filter");
    assert_eq!(result["next"], "r2");
    assert_streams(&mut store, &instance, &ask, page, &result);

    let mut output = Vec::new();
    let error = super::stream_csv(&mut store, &instance, &ask, super::PageAsk::default(), &mut output, &|_, _| {}).unwrap_err();
    assert!(matches!(error, super::StreamError::BeforeOutput(failure) if failure.code == "hour.outside"));
    assert!(output.is_empty(), "a failed schema scan must stop before publishing any rows");
    let fixed = super::Ask { columns: vec!["delivered".into()], ..ask };
    let error = super::stream_csv(&mut store, &instance, &fixed, super::PageAsk::default(), &mut output, &|_, _| {}).unwrap_err();
    assert!(matches!(error, super::StreamError::MidStream(failure) if failure.code == "hour.outside"), "fixed columns stream in one pass");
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

    let state = army_table(&[("A", known(1))]);
    let mut store = ByHour(vec![None, Some(state.clone()), None, Some(state)]);
    let instance = super::instance("land.army", &[]).unwrap();
    let ask = super::Ask { from: 0, to: 3, ..Default::default() };
    let mut full = read(&mut store, instance.name(), &ask);
    let first = super::read_paged(&mut store, &instance, &ask, &head(), super::PageAsk { after: 0, limit: 1 }, &|_, _| {}).unwrap();
    let hours = |value: &Json| value["readings"].as_array().unwrap().iter().map(|reading| reading["hour"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!(hours(&first), [0, 1]);
    let page = super::PageAsk { after: super::cursor(first["next"].as_str()).unwrap(), limit: 1 };
    let next = super::read_paged(&mut store, &instance, &ask, &head(), page, &|_, _| {}).unwrap();
    assert_eq!(hours(&next), [2, 3], "only the gap at the cursor belongs to this page");
    super::page(&mut full, page.limit, page.after);
    assert_eq!(hours(&full), [2, 3]);
    assert_streams(&mut store, &instance, &ask, page, &next);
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

struct CountingStore {
    state: std::sync::Arc<dataset::State>,
    asks: usize,
}

impl super::Reads for CountingStore {
    fn ask(&mut self, instance: &dataset::Instance, request: &dashboard_engine::Request) -> dashboard_engine::Found {
        if instance.name() != "land.army" {
            return dashboard_engine::Found::Nothing;
        }
        self.asks += 1;
        dashboard_engine::Found::Reading {
            shows: request.hour,
            quality: timeline::Quality::Exact,
            content: dashboard_engine::Content::Table(std::sync::Arc::clone(&self.state)),
        }
    }
}

#[test]
fn paged_range_read_stops_once_the_page_is_filled_without_reading_the_whole_range() {
    use widget_core::model::Cell;
    let known = |v: i64| Cell::Value(widget_core::Value::known(widget_core::Fixed::from(v)));
    let state = army_table(&[("A", known(1)), ("B", known(2)), ("C", known(3))]);
    let mut store = CountingStore { state: std::sync::Arc::clone(&state), asks: 0 };
    let instance = super::instance("land.army", &[]).unwrap();
    let ask = super::Ask { from: 1, to: 1000, ..Default::default() };
    let value = super::read_paged(&mut store, &instance, &ask, &head(), super::PageAsk { limit: 4, after: 0 }, &|_, _| {}).unwrap();
    assert_eq!(super::rows(&value), 4);
    assert_eq!((value["truncated"].clone(), value["next"].clone()), (json!(true), json!("r4")));
    assert!(store.asks <= 3, "a 4-row page over 1,000 hours must not read all {} hours", store.asks);

    let mut streamed = Vec::new();
    let mut store2 = CountingStore { state, asks: 0 };
    let summary = super::stream_json(&mut store2, &instance, &ask, &head(), super::PageAsk { limit: 4, after: 0 }, Some("data read"), false, &mut streamed, &|_, _| {}).unwrap();
    assert_eq!((summary.readings, summary.rows), (2, 4));
    assert!(store2.asks <= 3, "streamed page also stops once filled");
    let parsed: Json = serde_json::from_slice(&streamed).unwrap();
    assert_eq!(parsed["ok"], json!(true));
    assert_eq!(parsed["command"], json!("data read"));
    assert_eq!(parsed["result"], value);
}

#[test]
fn csv_keeps_partial_and_unavailable_research_names_beside_the_recorded_values() {
    use widget_core::model::{Cell, Column, RowKey, Table};
    use widget_core::{Bound, Reason, Text, TextValue};

    let instance = super::instance("research.slots", &[]).unwrap();
    let mut table = Table::new(vec![Column::new("name", "Technology"), Column::new("slot", "Slot")]);
    let names = [
        TextValue::Partial { text: Text::new("tech_key").unwrap(), reason: Reason::new("Missing, untranslated").unwrap(), bound: Bound::Partial },
        TextValue::NotRecorded(Reason::new("Unreadable technology").unwrap()),
        TextValue::Known(Text::new("Idle").unwrap()),
    ];
    for (slot, name) in names.into_iter().enumerate() {
        table.push(RowKey::new(format!("AAA#1/s/{slot}")), vec![Cell::Text(name), Cell::Int(slot as i64)]).unwrap();
    }
    let mut store = Store(vec![("research.slots", std::sync::Arc::new(dataset::State::new(table)))], vec![]);
    for sort in [None, Some("slot".into())] {
        let ask = super::Ask { columns: vec!["slot".into()], sort, ..at(5) };
        let result = read(&mut store, instance.name(), &ask);
        let mut csv = Vec::new();
        super::csv(&result, &mut csv).unwrap();
        let text = String::from_utf8(csv).unwrap();
        assert!(text.contains(",AAA#1/s/0,tech_key,name,tech_key,\"partial: Missing, untranslated\""), "{text}");
        assert!(text.contains(",AAA#1/s/1,notRecorded,name,notRecorded,notRecorded: Unreadable technology"), "{text}");
        assert!(text.contains(",AAA#1/s/0,tech_key,slot,0,recorded"), "{text}");
        assert_eq!(text.lines().count(), 6, "one header, three slots and two name states: {text}");
        assert_streams(&mut store, &instance, &ask, super::PageAsk::default(), &result);
    }
}

#[test]
fn stream_json_and_csv_match_buffered_reads_and_stream_long_ranges_without_cap() {
    use widget_core::model::Cell;
    let known = |v: i64| Cell::Value(widget_core::Value::known(widget_core::Fixed::from(v)));
    let missing = Cell::Value(widget_core::Value::NotRecorded(widget_core::Reason::new("not read").unwrap()));
    let state = army_table(&[("A", known(1)), ("B", missing), ("C", Cell::Value(widget_core::Value::Zero))]);
    let instance = super::instance("land.army", &[]).unwrap();
    let ask = super::Ask { from: 1, to: 3, ..Default::default() };
    let buffered = super::read_paged(&mut Store(vec![("land.army", std::sync::Arc::clone(&state))], vec![2]), &instance, &ask, &head(), super::PageAsk::default(), &|_, _| {}).unwrap();
    let mut streamed_json = Vec::new();
    super::stream_json(&mut Store(vec![("land.army", std::sync::Arc::clone(&state))], vec![2]), &instance, &ask, &head(), super::PageAsk::default(), None, false, &mut streamed_json, &|_, _| {}).unwrap();
    let parsed: Json = serde_json::from_slice(&streamed_json).unwrap();
    assert_eq!(parsed, buffered);

    let mut expected_csv = Vec::new();
    super::csv(&buffered, &mut expected_csv).unwrap();
    let mut streamed_csv = Vec::new();
    super::stream_csv(&mut Store(vec![("land.army", std::sync::Arc::clone(&state))], vec![2]), &instance, &ask, super::PageAsk::default(), &mut streamed_csv, &|_, _| {}).unwrap();
    assert_eq!(String::from_utf8(streamed_csv).unwrap(), String::from_utf8(expected_csv).unwrap());

    let long_hours = 10_000usize;
    let huge_ask = super::Ask { from: 1, to: long_hours as i32, ..Default::default() };
    let mut sink = std::io::sink();
    let streamed_ok = super::stream_json(&mut CountingStore { state, asks: 0 }, &instance, &huge_ask, &head(), super::PageAsk::default(), Some("data read"), false, &mut sink, &|_, _| {}).unwrap();
    assert_eq!(streamed_ok.readings, long_hours);
    assert_eq!(streamed_ok.rows, long_hours * 3);
}

struct FakeLog {
    rows: Vec<dataset::log_read::Row>,
    gaps: Vec<dataset::log::Run>,
    deep_asks: usize,
}

impl super::Reads for FakeLog {
    fn ask(&mut self, _instance: &dataset::Instance, request: &dashboard_engine::Request) -> dashboard_engine::Found {
        let log_ask = request.window.as_ref().and_then(|s| s.log.as_ref()).expect("log ask");
        if !log_ask.shallow {
            self.deep_asks += 1;
        }
        let matching: Vec<&dataset::log_read::Row> = self.rows.iter().filter(|r| r.occurrence.born <= request.hour).collect();
        let total = matching.len() as u64;
        let hi = total.saturating_sub(u64::from(log_ask.offset));
        let lo = hi.saturating_sub(u64::from(log_ask.limit));
        let rows: Vec<dataset::log_read::Row> = matching
            .into_iter()
            .filter(|r| r.position >= lo && r.position < hi)
            .rev()
            .cloned()
            .collect();
        let gaps = if lo == 0 { self.gaps.clone() } else { Vec::new() };
        let page = dataset::log_read::Page {
            hour: request.hour,
            ask: log_ask.ask(),
            total,
            bounded: !gaps.is_empty(),
            rows,
            gaps,
            light: None,
            cost: dataset::log_read::Cost::default(),
        };
        let window = views::Window::new(views::Base::Log(Box::new(page)), 1, request.hour, Vec::new());
        dashboard_engine::Found::Reading {
            shows: request.hour,
            quality: timeline::Quality::Exact,
            content: dashboard_engine::Content::Window(views::Slice { window, through: request.hour }),
        }
    }
}

#[test]
fn log_paged_and_streamed_reads_keep_exact_gaps_children_and_csv_without_fetching_whole_log() {
    use widget_core::model::Cell;
    let instance = super::instance("land.battles-log", &[]).unwrap();
    let cols = instance.descriptor.columns.len();
    let make_cells = |label: &str| {
        let mut cells = vec![Cell::Empty; cols];
        cells[0] = Cell::Text(widget_core::TextValue::Known(widget_core::Text::new(label).unwrap()));
        cells
    };
    let rows: Vec<dataset::log_read::Row> = (0..10u64)
        .map(|i| dataset::log_read::Row {
            position: i,
            occurrence: dataset::log::Occurrence {
                born: 10 + i as i32,
                id: 100 + i,
                index: Vec::new(),
                cells: make_cells(&format!("battle-{i}")),
                children: vec![dataset::log::Child { hour: 10 + i as i32, cells: make_cells(&format!("child-{i}")), named: None }],
                amended: None,
            },
        })
        .collect();
    let gaps = vec![dataset::log::Run { first: 12, last: 13, dark: dataset::stream::Dark::Gap(std::sync::Arc::from("gap")), load: false }];
    let ask = super::Ask { from: 12, to: 19, ..Default::default() };

    let mut full_store = FakeLog { rows: rows.clone(), gaps: gaps.clone(), deep_asks: 0 };
    let keyed = super::Ask { keys: vec!["no-such-key".into()], ..ask.clone() };
    let sorted = super::Ask { sort: Some("date".into()), ..ask.clone() };
    let descending = super::Ask { desc: true, ..ask.clone() };
    let page = super::PageAsk { limit: 2, after: 1 };
    let failure = super::read_paged(&mut full_store, &instance, &keyed, &head(), page, &|_, _| {}).unwrap_err();
    assert_eq!(failure.code, "args.invalid");
    assert!(failure.message.contains("--keys"));
    let mut out = Vec::new();
    let failure = super::stream_json(&mut full_store, &instance, &sorted, &head(), page, None, false, &mut out, &|_, _| {}).unwrap_err();
    assert!(matches!(failure, super::StreamError::BeforeOutput(why) if why.code == "args.invalid" && why.message.contains("--sort")));
    let failure = super::stream_csv(&mut full_store, &instance, &descending, page, &mut out, &|_, _| {}).unwrap_err();
    assert!(matches!(failure, super::StreamError::BeforeOutput(why) if why.code == "args.invalid" && why.message.contains("--desc")));
    assert!(out.is_empty());
    assert_eq!(full_store.deep_asks, 0);
    let full = super::read_paged(&mut full_store, &instance, &ask, &head(), super::PageAsk::default(), &|_, _| {}).unwrap();
    assert_eq!(full["occurrences"].as_array().unwrap().len(), 8);
    assert_eq!(full["gaps"].as_array().unwrap().len(), 1);

    let mut paged_store = FakeLog { rows: rows.clone(), gaps: gaps.clone(), deep_asks: 0 };
    let paged = super::read_paged(&mut paged_store, &instance, &ask, &head(), super::PageAsk { limit: 2, after: 1 }, &|_, _| {}).unwrap();
    assert_eq!(paged_store.deep_asks, 1);
    let mut expected_paged = full.clone();
    super::page(&mut expected_paged, 2, 1);
    assert_eq!(paged, expected_paged);

    let mut streamed_json = Vec::new();
    let mut stream_store = FakeLog { rows: rows.clone(), gaps: gaps.clone(), deep_asks: 0 };
    super::stream_json(&mut stream_store, &instance, &ask, &head(), super::PageAsk::default(), None, false, &mut streamed_json, &|_, _| {}).unwrap();
    let parsed: Json = serde_json::from_slice(&streamed_json).unwrap();
    assert_eq!(parsed, full);

    let mut expected_csv = Vec::new();
    super::csv(&full, &mut expected_csv).unwrap();
    let mut streamed_csv = Vec::new();
    let mut csv_store = FakeLog { rows, gaps, deep_asks: 0 };
    super::stream_csv(&mut csv_store, &instance, &ask, super::PageAsk::default(), &mut streamed_csv, &|_, _| {}).unwrap();
    assert_eq!(String::from_utf8(streamed_csv).unwrap(), String::from_utf8(expected_csv).unwrap());
}

use std::path::PathBuf;
use std::sync::Arc;

use dashboard_engine::{Content, Found, Read, Request, Store};
use dataset::{Instance, Registration};
use replay_data::rows::TableId;
use serde_json::Value as Json;
use widget_core::model::Cell;
use widget_core::{Bound, Fixed, TextValue, Value};

use super::{Format, Header};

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

fn registered(name: &str) -> (Registration, Instance) {
    let registration = catalogue::dataset(name).unwrap_or_else(|| panic!("{name} is registered"));
    (registration, registration.descriptor().instance(registration.descriptor().defaults()))
}

fn header() -> Header {
    Header { recording: "invented.battleplan".to_owned(), branch: 1 }
}

fn printed(store: &mut Store, instance: &Instance, from: i32, to: i32, format: Format) -> String {
    let mut out = Vec::new();
    super::write(store, instance, from, to, format, &header(), &mut out).unwrap_or_else(|refused| panic!("{instance} {from}..{to}: {}", refused.why));
    String::from_utf8(out).unwrap()
}

#[derive(Debug, PartialEq)]
struct Expected {
    value: Option<String>,
    state: String,
    reason: Option<String>,
}

fn expected(cell: &Cell) -> Expected {
    let (value, state, reason): (Option<String>, &str, Option<&str>) = match cell {
        Cell::Empty => (None, "empty", None),
        Cell::Value(Value::Known(n)) => (Some(n.get().to_string()), "recorded", None),
        Cell::Value(Value::Zero) => (Some("0".to_owned()), "recorded", None),
        Cell::Value(Value::Partial { value, reason, bound: Bound::Partial }) => (Some(value.to_string()), "partial", Some(reason.as_str())),
        Cell::Value(Value::Partial { value, reason, bound: Bound::AtLeast }) => (Some(value.to_string()), "at least", Some(reason.as_str())),
        Cell::Value(Value::NotRecorded(r)) | Cell::Text(TextValue::NotRecorded(r)) => (None, "not recorded", Some(r.as_str())),
        Cell::Value(Value::NotApplicable(r)) | Cell::Text(TextValue::NotApplicable(r)) => (None, "not applicable", Some(r.as_str())),
        Cell::Value(Value::Pending(r)) | Cell::Text(TextValue::Pending(r)) => (None, "pending", Some(r.as_str())),
        Cell::Text(TextValue::Known(t)) => (Some(t.as_str().to_owned()), "recorded", None),
        Cell::Text(TextValue::Partial { text, reason, bound: Bound::Partial }) => (Some(text.as_str().to_owned()), "partial", Some(reason.as_str())),
        Cell::Text(TextValue::Partial { text, reason, bound: Bound::AtLeast }) => (Some(text.as_str().to_owned()), "at least", Some(reason.as_str())),
        Cell::Art(art) => (Some(art.handle.to_string()), "recorded", None),
        Cell::Key(key) => (Some(key.as_str().to_owned()), "recorded", None),
        Cell::Int(n) => (Some(n.to_string()), "recorded", None),
        Cell::Paint(_) => (None, "paint", None),
    };
    Expected { value, state: state.to_owned(), reason: reason.map(str::to_owned) }
}

fn same_json(json: &Json, cell: &Cell, raw: &str, at: &str) {
    let want = expected(cell);
    if want.state == "paint" {
        assert!(json["value"].as_str().is_some_and(|p| !p.is_empty()), "{at}: a paint is written as text: {json}");
        return;
    }
    assert_eq!(json["state"].as_str(), Some(want.state.as_str()), "{at}: {json}");
    assert_eq!(json["reason"].as_str(), want.reason.as_deref(), "{at}: {json}");
    match (&want.value, &json["value"]) {
        (None, value) => assert!(value.is_null(), "{at}: a cell without a value is null beside its state, never zero or blank: {json}"),
        (Some(text), Json::String(got)) => assert_eq!(got, text, "{at}"),
        (Some(text), Json::Number(got)) => {
            assert_eq!(got.as_f64(), text.parse::<f64>().ok(), "{at}: {json}");
            assert!(raw.contains(&format!("\"value\":{text},")), "{at}: the number is written with its recorded digits {text}");
        }
        (Some(text), other) => panic!("{at}: want {text}, got {other}"),
    }
}

fn fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, quoted) {
            ('"', true) if chars.peek() == Some(&'"') => {
                field.push('"');
                chars.next();
            }
            ('"', _) => quoted = !quoted,
            (',', false) => out.push(std::mem::take(&mut field)),
            (c, _) => field.push(c),
        }
    }
    out.push(field);
    out
}

fn csv_value(want: &Expected) -> (String, String) {
    let value = want.value.clone().unwrap_or_else(|| want.state.clone());
    let state = match &want.reason {
        Some(reason) => format!("{}: {reason}", want.state),
        None => want.state.clone(),
    };
    (value, state)
}

fn request(hour: i32) -> Request {
    Request { source: 0, hour, generation: 0, serial: 0, window: None }
}

fn reading(store: &mut Store, instance: &Instance, hour: i32) -> (i32, Arc<dataset::State>) {
    match store.read(instance, &request(hour)).found {
        Found::Reading { shows, content: Content::Table(state), .. } => (shows, state),
        other => panic!("{instance} at {hour}: {other:?}"),
    }
}

fn labelled(store: &mut Store, instance: &Instance, hour: i32) -> (i32, Arc<dataset::State>) {
    let (shows, state) = reading(store, instance, hour);
    if instance.descriptor.shape != dataset::Shape::Series {
        return (shows, state);
    }
    let (_, held) = reading(store, &super::holders(), hour);
    let reads = [views::Read { dataset: &dataset::holders::HOLDERS, params: &[] }];
    let sides = [views::Side::Read(held)];
    (shows, views::series::label_every_row(&state, &views::Beside::new(&reads, &sides)))
}

fn check_tables(store: &mut Store, instance: &Instance, from: i32, to: i32, seen: &mut Vec<String>) {
    let raw = printed(store, instance, from, to, Format::Json);
    let json: Json = serde_json::from_str(&raw).unwrap_or_else(|e| panic!("{instance}: the JSON parses: {e}\n{raw}"));
    assert_eq!(json["dataset"].as_str(), Some(instance.name()));
    assert_eq!(json["kind"].as_str(), Some(super::kind(instance.descriptor.shape)));
    let readings = json["readings"].as_array().unwrap();
    assert_eq!(readings.len(), usize::try_from(to - from + 1).unwrap(), "one reading per hour asked");
    let csv = printed(store, instance, from, to, Format::Csv);
    let mut lines = csv.lines();
    assert_eq!(lines.next(), Some("hour,date,shows,key,name,column,value,state"));
    let lines: Vec<Vec<String>> = lines.map(fields).collect();
    let mut line = 0;
    for (hour, printed) in (from..=to).zip(readings) {
        let (shows, state) = labelled(store, instance, hour);
        assert_eq!(printed["hour"].as_i64(), Some(i64::from(hour)));
        assert_eq!(printed["shows"].as_i64(), Some(i64::from(shows)));
        let table = &state.table;
        let rows = printed["rows"].as_array().unwrap();
        assert_eq!(rows.len(), table.len(), "{instance} at {hour}: every row of the store's reading");
        match &state.missing {
            Some(why) => {
                assert_eq!(printed["notes"]["missing"]["reason"].as_str(), Some(&**why), "{instance} at {hour}: a refused hour says why");
                let note = &lines[line];
                assert_eq!((note[3].as_str(), note[5].as_str(), note[6].as_str(), note[7].clone()), ("*", "missing", "not recorded", format!("not recorded: {why}")));
                seen.push("not recorded".to_owned());
            }
            None => assert!(printed["notes"].get("missing").is_none(), "{instance} at {hour}"),
        }
        line += super::notes(&state).len();
        for (at, (row, got)) in table.rows().iter().zip(rows).enumerate() {
            assert_eq!(got["key"].as_str(), Some(row.key.as_str()), "{instance} at {hour}: rows in the store's order, by the recording's key");
            let name = table.column(dataset::NAME.key).map(|c| expected(table.cell(at, c)));
            if let Some(name) = &name {
                assert_eq!(got["name"]["state"].as_str(), Some(name.state.as_str()), "{instance} at {hour}: the name beside the key is the recording's");
                assert_eq!(got["name"]["value"].as_str(), name.value.as_deref());
            }
            for (column, cell) in table.columns().iter().zip(&row.cells) {
                let at = format!("{instance} at {hour}, {} {}", row.key.as_str(), column.key);
                same_json(&got["cells"][&*column.key], cell, &raw, &at);
                let want = expected(cell);
                seen.push(want.state.clone());
                let fields = &lines[line];
                line += 1;
                assert_eq!(fields.len(), 8, "{at}: {fields:?}");
                assert_eq!((fields[0].as_str(), fields[2].as_str(), fields[3].as_str(), fields[5].as_str()), (hour.to_string().as_str(), shows.to_string().as_str(), row.key.as_str(), &*column.key), "{at}");
                if let Some(name) = &name {
                    assert_eq!(fields[4], csv_value(name).0, "{at}: the name beside the key");
                }
                if want.state != "paint" {
                    let (value, state) = csv_value(&want);
                    assert_eq!((&fields[6], &fields[7]), (&value, &state), "{at}: a value, or its state word, never blank; the state with its reason beside it");
                    assert!(!fields[6].is_empty(), "{at}");
                }
            }
        }
    }
    assert_eq!(line, lines.len(), "{instance}: one CSV line per cell and per hour note");
}

#[test]
fn a_table_read_prints_the_stores_reading_hour_by_hour_in_json_and_csv() {
    let campaign = bake::testing::fixed_campaign();
    let units = [registered("world.holders"), registered("world.countries"), registered("world.factories")];
    let baked = bake::testing::bake_campaign(&campaign, &units).unwrap();
    let mut store = Store::new(baked.cache.clone(), baked.recording.clone(), baked.span, catalogue::dataset);
    let mut seen = Vec::new();
    for (_, instance) in &units[1..] {
        check_tables(&mut store, instance, campaign.span.first(), campaign.span.last(), &mut seen);
        check_tables(&mut store, instance, campaign.span.first() + 40, campaign.span.first() + 40, &mut seen);
    }
    for state in ["recorded", "not recorded", "partial"] {
        assert!(seen.iter().any(|s| s == state), "the campaign's tables hold a {state} value, and it was compared: {:?}", seen.iter().collect::<std::collections::BTreeSet<_>>());
    }
}

#[test]
fn a_series_read_prints_each_hour_s_values_named_by_who_held_each_slot() {
    let campaign = bake::testing::fixed_campaign();
    let units = [registered("world.holders"), registered("world.score")];
    let baked = bake::testing::bake_campaign(&campaign, &units).unwrap();
    let mut store = Store::new(baked.cache.clone(), baked.recording.clone(), baked.span, catalogue::dataset);
    let mut seen = Vec::new();
    let score = &units[1].1;
    check_tables(&mut store, score, campaign.span.first(), campaign.span.last(), &mut seen);
    for state in ["recorded", "not recorded"] {
        assert!(seen.iter().any(|s| s == state), "the campaign's scores hold a {state} value: {:?}", seen.iter().collect::<std::collections::BTreeSet<_>>());
    }
}

static DIARY: dataset::Descriptor = dataset::Descriptor {
    name: "test.data-diary",
    version: 1,
    title: "Invented diary",
    shape: dataset::Shape::Log,
    key: "One occurrence for each slot's first military count of the stretch, amended by every later count",
    columns: &[dataset::ColumnSpec::new("military", dataset::CellKind::Value, "The slot's military count"), dataset::ColumnSpec::new("seen", dataset::CellKind::Value, "Hours since the diary first saw the slot, at least")],
    cadence: dataset::Cadence::Hourly,
    content: false,
    params: &[],
    missing: "Dark while factories are not complete or no session recorded",
};

static DIARY_SET: dataset::StreamDataset = dataset::StreamDataset {
    descriptor: &DIARY,
    inputs: &[dataset::fold::Input { table: TableId::CountryFactories, columns: &["military_total_raw"], keyed: false }],
    kind: dataset::Kind::Log,
    seed: dataset::Seed::RunStart,
    open: |_, _| Box::new(Diary { out: dataset::log::LogOut::new(&DIARY), born: std::collections::BTreeMap::new() }),
};

fn with_diary(name: &str) -> Option<Registration> {
    if name == DIARY.name { Some(Registration::Stream(&DIARY_SET)) } else { catalogue::dataset(name) }
}

struct Diary {
    out: dataset::log::LogOut,
    born: std::collections::BTreeMap<u64, i32>,
}

impl dataset::Stream for Diary {
    fn hour(&mut self, at: &dataset::Hour<'_>) {
        self.out.begin(at.hour);
        if at.fresh {
            self.born.clear();
        }
        let factories = at.input(0);
        if !factories.complete() {
            self.out.dark(dataset::stream::Dark::Blind(Arc::from(factories.refusal(TableId::CountryFactories))));
            return;
        }
        self.out.lit();
        let column = dataset::fold::column(TableId::CountryFactories, "military_total_raw");
        let rows = if factories.whole { factories.rows() } else { factories.touched() };
        for (slot, key) in rows {
            let id = u64::try_from(key).unwrap_or(u64::MAX);
            let military = match factories.number(column, slot).filter(|_| id % 3 != 0) {
                Some(n) => Cell::Value(Value::known(Fixed::from(n))),
                None => Cell::Value(Value::NotRecorded(dataset::rows::reason("The invented diary keeps no military count for this slot"))),
            };
            let first = *self.born.get(&id).unwrap_or(&at.hour);
            let seen = Cell::Value(Value::partial(Fixed::from(at.hour - first), dataset::rows::reason("Counted from the first hour the diary saw the slot in this stretch"), Bound::AtLeast));
            let cells = vec![military, seen];
            match self.born.get(&id) {
                Some(&born) => self.out.amend(dataset::log::Amendment { index: Vec::new(), born, id, cells: cells.clone(), children: vec![dataset::log::Child { hour: at.hour, cells, named: None }] }),
                None => {
                    self.born.insert(id, at.hour);
                    self.out.born(dataset::log::Birth { id, index: Vec::new(), cells, children: Vec::new() });
                }
            }
        }
    }

    fn gap(&mut self, hour: i32, reason: &str) {
        self.out.begin(hour);
        self.born.clear();
        self.out.dark(dataset::stream::Dark::Gap(Arc::from(reason)));
    }

    fn take(&mut self, out: &mut Vec<u8>) -> bool {
        self.out.take(out)
    }

    fn seed(&mut self, out: &mut Vec<u8>) {
        self.out.seed(out);
    }
}

fn check_log(store: &mut Store, stored: &mut bake::testing::LogBaked, instance: &Instance, from: i32, to: i32, first_hour: i32, seen: &mut Vec<String>) {
    let all = || dataset::log_read::Ask { offset: 0, limit: u32::MAX, filter: None };
    let before = if from > first_hour { stored.page(from - 1, all()).total } else { 0 };
    let page = stored.page(to, all());
    let mut want: Vec<&dataset::log_read::Row> = page.rows.iter().filter(|row| row.position >= before).collect();
    want.sort_by_key(|row| row.position);
    let gaps: Vec<&dataset::log::Run> = page.gaps.iter().filter(|gap| gap.last >= from && gap.first <= to).collect();

    let raw = printed(store, instance, from, to, Format::Json);
    let json: Json = serde_json::from_str(&raw).unwrap_or_else(|e| panic!("the log's JSON parses: {e}\n{raw}"));
    let got = json["occurrences"].as_array().unwrap();
    assert_eq!(got.len(), want.len(), "{from}..{to}: every occurrence born in the hours asked, and no other");
    for (row, got) in want.iter().zip(got) {
        let o = &row.occurrence;
        let at = format!("occurrence {} born {}", row.position, o.born);
        assert_eq!((got["position"].as_u64(), got["born"].as_i64(), got["id"].as_u64()), (Some(row.position), Some(i64::from(o.born)), Some(o.id)), "{at}");
        assert!((from..=to).contains(&o.born), "{at}: born in the hours asked");
        for (column, cell) in DIARY.columns.iter().zip(&o.cells) {
            same_json(&got["cells"][column.key], cell, &raw, &at);
            seen.push(expected(cell).state);
        }
        let children = got["children"].as_array().unwrap();
        assert_eq!(children.len(), o.children.len(), "{at}: amendments up to the last hour asked");
        for (child, got) in o.children.iter().zip(children) {
            assert_eq!(got["hour"].as_i64(), Some(i64::from(child.hour)));
            for (column, cell) in DIARY.columns.iter().zip(&child.cells) {
                same_json(&got["cells"][column.key], cell, &raw, &at);
            }
        }
    }
    let printed_gaps = json["gaps"].as_array().unwrap();
    assert_eq!(printed_gaps.len(), gaps.len(), "{from}..{to}: every dark run in the hours asked: {printed_gaps:?} against {gaps:?}");
    for (gap, got) in gaps.iter().zip(printed_gaps) {
        assert_eq!((got["first"].as_i64(), got["last"].as_i64(), got["reason"].as_str()), (Some(i64::from(gap.first)), Some(i64::from(gap.last)), Some(&**gap.dark.reason())));
    }
    let count = u64::try_from(want.len()).unwrap();
    assert_eq!(json["count"]["value"].as_u64(), Some(count));
    assert_eq!(json["count"]["state"].as_str(), Some(if gaps.is_empty() { "recorded" } else { "at least" }), "a count over dark hours is a lower bound");

    let csv = printed(store, instance, from, to, Format::Csv);
    let mut lines = csv.lines();
    assert_eq!(lines.next(), Some("record,position,born,id,hour,date,column,value,state"));
    let lines: Vec<Vec<String>> = lines.map(fields).collect();
    let mut line = 0;
    for row in &want {
        let o = &row.occurrence;
        for (record, hour, cells) in std::iter::once(("occurrence", o.born, &o.cells)).chain(o.children.iter().map(|c| ("child", c.hour, &c.cells))) {
            for (column, cell) in DIARY.columns.iter().zip(cells) {
                let f = &lines[line];
                line += 1;
                let (value, state) = csv_value(&expected(cell));
                assert_eq!(
                    (f[0].as_str(), f[1].clone(), f[2].clone(), f[3].clone(), f[4].clone(), f[6].as_str(), &f[7], &f[8]),
                    (record, row.position.to_string(), o.born.to_string(), o.id.to_string(), hour.to_string(), column.key, &value, &state)
                );
            }
        }
    }
    for gap in &gaps {
        let f = &lines[line];
        line += 1;
        assert_eq!((f[4].clone(), f[6].as_str(), f[7].clone(), f[8].clone()), (gap.first.to_string(), "until", gap.last.to_string(), format!("not recorded: {}", gap.dark.reason())));
    }
    assert_eq!((lines[line][0].as_str(), lines[line][7].clone()), ("count", count.to_string()));
    assert_eq!(line + 1, lines.len(), "one CSV line per cell, per dark run and the count");
}

#[test]
fn a_log_read_prints_the_occurrences_born_in_the_hours_asked_as_known_at_the_last() {
    let campaign = bake::testing::fixed_campaign();
    let diary = DIARY.instance(DIARY.defaults());
    let baked = bake::testing::bake_campaign(&campaign, &[(Registration::Stream(&DIARY_SET), diary.clone())]).unwrap();
    let mut store = Store::new(baked.cache.clone(), baked.recording.clone(), baked.span, with_diary);
    let mut stored = bake::testing::log(&campaign, Registration::Stream(&DIARY_SET), &diary);
    let (first, last) = (campaign.span.first(), campaign.span.last());
    let mut seen = Vec::new();
    for (from, to) in [(first, last), (first + 30, first + 120), (first + 60, first + 60), (last, last)] {
        check_log(&mut store, &mut stored, &diary, from, to, first, &mut seen);
    }
    for state in ["recorded", "not recorded", "at least"] {
        assert!(seen.iter().any(|s| s == state), "the diary holds a {state} cell and it was compared: {:?}", seen.iter().collect::<std::collections::BTreeSet<_>>());
    }
}

fn refused(args: &[&str]) -> super::Refused {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    match super::command(&args, &mut Vec::new(), &mut Vec::new()) {
        Ok(()) => panic!("{args:?} was refused"),
        Err(refused) => refused,
    }
}

#[test]
fn every_refusal_is_named_and_exits_non_zero() {
    let unknown = refused(&["read", "invented.battleplan", "world.factorys", "--hour", "5"]);
    assert_eq!(unknown.code, 2);
    assert!(unknown.why.contains(super::UNKNOWN_DATASET) && unknown.why.contains("world.factories"), "an unknown dataset names the nearest: {}", unknown.why);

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
    let data = root.0.join("data").display().to_string();
    let unreadable = refused(&["read", &garbage.display().to_string(), "world.factories", "--hour", "5", "--data", &data]);
    assert_eq!(unreadable.code, 1);
    assert!(unreadable.why.contains(super::UNREADABLE) && unreadable.why.contains("not-a-recording"), "the reader's own reason: {}", unreadable.why);

    dashboard_base::test_fixtures::game::enter();
    let country = |hour: i32| dashboard_base::test_fixtures::NamedCountry { slot: 7, id: 701, tag: "ZZA", name_tag: "", colour: [0.25, 0.5, 0.75], group: "zeal", military: i64::from(hour % 5) };
    let frames = (100..148).map(|hour| dashboard_base::test_fixtures::named_frame(hour, &[country(hour)])).collect();
    let names = ("localisation/english/zz_l_english.yml", "\u{feff}l_english:\n ZZA:0 \"Zedland\"\n");
    let (path, _) = dashboard_base::test_fixtures::recording_with_facts_frames(&root.0, &[names], frames, true);
    let outside = refused(&["read", &path.display().to_string(), "world.factories", "--hour", "5000", "--data", &data]);
    assert_eq!(outside.code, 2);
    assert!(outside.why.contains(super::OUTSIDE) && outside.why.contains("100") && outside.why.contains("147"), "an hour outside the recording names the hours it holds: {}", outside.why);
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

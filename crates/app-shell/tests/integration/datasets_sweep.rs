use crate::common;

use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

const NOT_FAILURES: [&str; 1] = ["data.notRecorded"];
const DROPPED_WARNINGS: [&str; 1] = ["recording.refreshed"];
const HELPER_COLUMNS: [&str; 3] = ["slot", "part", "key"];
const SHOWN_DIFFERENCES: usize = 5;

type Section = ((String, String, i32), Value);

struct Read {
    dataset: String,
    kind: String,
    params: Vec<String>,
}

#[test]
fn pauses_and_speed_keep_earlier_changes_and_coverage_when_playback_resumes() {
    use dataset::commands::{ClockChange, ClockControl, Commands, Span, TimelineInput};
    use dataset::{Facts, Hour, Registration};

    app_shell::install();
    let Registration::Chain(log) = catalogue::dataset("players.clock-changes").unwrap() else { panic!("expected the pause and speed table") };
    let instance = log.descriptor.instance(log.descriptor.params([]).unwrap());
    let spans = (0..=200).filter(|&hour| hour != 2 && hour != 180).map(|hour| {
        let from_qpc = hour as u64 * 10;
        Span { from_qpc, to_qpc: from_qpc + 10, hour, paused: false, speed: Some(2), complete: true }
    }).collect();
    let pause = ClockChange { qpc: 11, hour: 1, control: ClockControl::Pause, paused: true, speed: Some(2), complete: true, by: None };
    let resume = ClockChange { qpc: 14, paused: false, ..pause.clone() };
    let speed = ClockChange { hour: 200, qpc: 2001, control: ClockControl::Speed, speed: Some(3), ..resume.clone() };
    let timeline = TimelineInput {
        hours: (0, 200), load_from_qpc: None, session: 1, capture: 1, world: 1, frequency: 10, spans, actors: vec![],
        unknown_hours: vec![], paused_unknown_hours: vec![], clock: vec![pause, resume, speed],
    };
    let restart = TimelineInput {
        hours: (200, 200), session: 2, frequency: 2,
        spans: vec![Span { hour: 200, from_qpc: 0, to_qpc: 10, paused: false, speed: Some(3), complete: true }],
        clock: vec![ClockChange { hour: 200, qpc: 4, paused: true, ..timeline.clock[0].clone() }],
        ..timeline.clone()
    };
    let facts = Facts { commands: Commands::new(true, vec![timeline, restart], vec![]).into(), ..Facts::default() };
    let mut before = (log.open)(&instance, &facts);
    for hour in 0..=100 {
        before.step_into(&Hour::without_tables(hour, hour == 0));
    }
    before.finish_steps();
    before.settle();
    assert_eq!(before.shown().table.len(), 2);
    let mut checkpoint = Vec::new();
    assert!(before.export(&mut |key, bytes| checkpoint.push((key, bytes.to_vec()))));
    let mut after = (log.open)(&instance, &facts);
    after.import(&checkpoint).unwrap();
    for hour in 101..=200 {
        after.hour(&Hour::without_tables(hour, false));
        after.settle();
    }
    let state = after.shown();
    let keys: Vec<_> = state.table.rows().iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["2-4-pause", "1-2001-speed", "1-14-pause", "1-11-pause"]);
    let time = state.table.column("time").unwrap();
    let seconds = |row| state.table.cell(row, time).value().unwrap().measured().unwrap().trunc();
    assert_eq!(seconds(1), 198, "the earlier session excludes both missing hours and the later session");
    assert_eq!(seconds(0), 201, "the restart resumes after all 199 recorded seconds");
    assert!(state.population.refused.as_ref().unwrap().as_str().contains("in some hours from"));
    after.hour(&Hour::without_tables(0, true));
    after.settle();
    assert!(after.shown().table.is_empty());
    assert!(after.shown().population.refused.is_none());
}

#[test]
fn every_dataset_answers_and_answers_the_same_as_last_time() {
    let root = sweep_root();
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("the sweep's temp folder is created");
    let recording = root.join("rich.battleplan");
    let (first, hours) = common::rich::recording(&recording, b"datasets-sweep-campaign");
    let at = [first, first + (hours - 1) / 2, first + hours - 1];
    let hide = hidden(&[&recording, &root, &std::env::temp_dir()]);

    let reads = reads_of(&envelope(&cli(["data", "datasets"])));
    let sections = sweep(&reads, &recording.display().to_string(), at, &hide);
    let document: String = sections.iter().map(|(title, body)| format!("== {}\n{}\n\n", title_of(title), serde_json::to_string_pretty(body).expect("a reply prints as JSON"))).collect();
    let written = root.join("datasets.txt");
    std::fs::write(&written, &document).expect("the new document is written beside the recording");

    let names: BTreeSet<&str> = reads.iter().map(|read| read.dataset.as_str()).collect();
    let unread: Vec<&str> = names.iter().copied().filter(|name| !at.iter().all(|&hour| sections.contains_key(&((*name).to_owned(), String::new(), hour)))).collect();
    assert!(unread.is_empty(), "listed datasets not read at hours {at:?}: {unread:?}");
    let failed: Vec<String> = sections.iter().filter_map(|(title, body)| failure(body).map(|why| format!("{}: {why}", title_of(title)))).collect();
    assert!(failed.is_empty(), "{} reads failed; the document is at {}:\n{}", failed.len(), written.display(), failed.join("\n"));
    let unsaid: Vec<String> = sections.iter().filter_map(|(title, body)| {
        let log = &body["result"];
        let returned = log["occurrences"].as_array()?.len() as u64;
        let counted = log["count"].as_u64().or_else(|| log["count"]["atLeast"].as_u64())?;
        let hidden = log["hidden"]["count"].as_u64().unwrap_or(0);
        (log["truncated"] == false && counted != returned + hidden).then(|| format!("{}: counts {counted}, returns {returned} and says {hidden} are hidden", title_of(title)))
    }).collect();
    assert!(unsaid.is_empty(), "a log leaves out occurrences without saying so:\n{}", unsaid.join("\n"));
    let valued: BTreeSet<&str> = sections.iter().filter(|(_, body)| holds_value(body)).map(|((name, _, _), _)| name.as_str()).collect();
    println!("{} of {} datasets returned at least one row with a recorded value", valued.len(), names.len());

    let golden = common::manifest_dir().join("tests/integration/golden/datasets.txt");
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        std::fs::create_dir_all(golden.parent().expect("the golden file has a folder")).expect("the golden folder is created");
        std::fs::write(&golden, &document).expect("the golden file is written");
    } else {
        let Ok(expected) = std::fs::read_to_string(&golden) else {
            panic!("no golden file at {}; run this test once with BATTLEPLAN_BLESS=1 to create it from the document at {}", golden.display(), written.display());
        };
        let differences = differences(&expected.replace("\r\n", "\n"), &document);
        assert!(differences.is_empty(), "{differences}\nThe new document is at {}; diff it against {} and run with BATTLEPLAN_BLESS=1 if the change is right.", written.display(), golden.display());
    }
    let _ = std::fs::remove_dir_all(&root);
}

fn reads_of(listed: &Value) -> Vec<Read> {
    let mut reads = Vec::new();
    for entry in listed["result"]["datasets"].as_array().expect("`data datasets` lists datasets") {
        let dataset = entry["name"].as_str().expect("a listed dataset has a name").to_owned();
        let kind = entry["kind"].as_str().expect("a listed dataset has a kind").to_owned();
        if entry["parameters"].as_u64().is_some_and(|count| count > 0) {
            let described = envelope(&cli(["data", "describe", dataset.as_str()]));
            for param in described["result"]["parameters"].as_array().expect("`data describe` lists the parameters") {
                let default = &param["default"];
                let other = param["choices"].as_array().and_then(|choices| choices.iter().find(|choice| *choice != default)).and_then(Value::as_str);
                if let (Some(name), Some(choice)) = (param["name"].as_str(), other) {
                    reads.push(Read { dataset: dataset.clone(), kind: kind.clone(), params: vec![format!("{name}={choice}")] });
                }
            }
        }
        reads.push(Read { dataset, kind, params: Vec::new() });
    }
    reads
}

fn sweep(reads: &[Read], recording: &str, at: [i32; 3], hide: &[String]) -> BTreeMap<(String, String, i32), Value> {
    let next = AtomicUsize::new(0);
    let sections = Mutex::new(BTreeMap::new());
    let workers = std::thread::available_parallelism().map_or(4, |count| count.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(read) = reads.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let answered = answers(read, recording, at, hide);
                    sections.lock().unwrap_or_else(PoisonError::into_inner).extend(answered);
                }
            });
        }
    });
    sections.into_inner().unwrap_or_else(PoisonError::into_inner)
}

fn answers(read: &Read, recording: &str, at: [i32; 3], hide: &[String]) -> Vec<Section> {
    let mut args = vec!["data".to_owned(), "read".to_owned(), recording.to_owned(), read.dataset.clone(), "--limit".to_owned(), "0".to_owned()];
    for param in &read.params {
        args.extend(["--param".to_owned(), param.clone()]);
    }
    let key = |hour: i32| (read.dataset.clone(), read.params.join(","), hour);
    if read.kind == "log" || read.kind == "history" {
        return at.iter().map(|&hour| (key(hour), reply(&cli(args.iter().cloned().chain(["--hour".to_owned(), hour.to_string()])), hide))).collect();
    }
    let [first, middle, last] = at;
    args.extend(["--from".to_owned(), first.to_string(), "--to".to_owned(), last.to_string(), "--every".to_owned(), (middle - first).max(1).to_string()]);
    let body = reply(&cli(&args), hide);
    at.iter()
        .map(|&hour| {
            let mut one = body.clone();
            if let Some(readings) = body["result"]["readings"].as_array() {
                one["result"]["readings"] = Value::Array(readings.iter().filter(|reading| reading["hour"] == hour).cloned().collect());
            }
            (key(hour), one)
        })
        .collect()
}

fn reply(output: &Output, hide: &[String]) -> Value {
    let mut value = serde_json::from_slice(&output.stdout).unwrap_or_else(|_| json!({ "unparsed": { "exit": output.status.code(), "stdout": text(&output.stdout), "stderr": text(&output.stderr) } }));
    if let Some(fields) = value.as_object_mut() {
        let emptied = match fields.get_mut("warnings") {
            Some(Value::Array(warnings)) => {
                warnings.retain(|warning| !DROPPED_WARNINGS.contains(&warning["code"].as_str().unwrap_or_default()));
                warnings.is_empty()
            }
            _ => false,
        };
        if emptied {
            fields.remove("warnings");
        }
    }
    clean(value, hide)
}

fn clean(value: Value, hide: &[String]) -> Value {
    match value {
        Value::String(text) => Value::String(scrub(&text, hide)),
        Value::Array(items) => Value::Array(items.into_iter().map(|item| clean(item, hide)).collect()),
        Value::Object(fields) => {
            let sorted: BTreeMap<String, Value> = fields.into_iter().filter(|(key, _)| key != "recording").map(|(key, value)| (key, clean(value, hide))).collect();
            Value::Object(sorted.into_iter().collect::<Map<String, Value>>())
        }
        other => other,
    }
}

fn hidden(paths: &[&Path]) -> Vec<String> {
    paths
        .iter()
        .map(|path| path.display().to_string().trim_end_matches(['\\', '/']).to_owned())
        .filter(|text| !text.is_empty())
        .flat_map(|text| [text.replace('\\', "/"), text])
        .collect()
}

fn scrub(text: &str, hide: &[String]) -> String {
    let text = hide.iter().fold(text.to_owned(), |text, hidden| text.replace(hidden.as_str(), "<temp>"));
    let mut parts = text.split("battleplan-synth-");
    let mut out = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        out.push_str("battleplan-synth-<id>");
        out.push_str(part.get(36..).unwrap_or_default());
    }
    out
}

fn failure(body: &Value) -> Option<String> {
    if let Some(unparsed) = body.get("unparsed") {
        return Some(format!("no JSON reply: {unparsed}"));
    }
    let error = &body["error"];
    (error["class"] == "failed" && !NOT_FAILURES.contains(&error["code"].as_str().unwrap_or_default())).then(|| error.to_string())
}

fn holds_value(body: &Value) -> bool {
    let result = &body["result"];
    let measured: Vec<bool> = result["columns"].as_array().map(|columns| columns.iter().map(|column| column["kind"] == "value" && !HELPER_COLUMNS.contains(&column["key"].as_str().unwrap_or_default())).collect()).unwrap_or_default();
    let recorded = |cells: &[Value]| cells.iter().zip(&measured).any(|(cell, measure)| *measure && cell.is_number());
    let mut rows = result["readings"].as_array().into_iter().flatten().filter_map(|reading| reading["rows"].as_array()).flatten().filter_map(Value::as_array);
    let mut occurrences = result["occurrences"].as_array().into_iter().flatten().filter_map(|occurrence| occurrence["cells"].as_array());
    rows.any(|cells| recorded(cells.get(2..).unwrap_or_default())) || occurrences.any(|cells| recorded(cells.as_slice())) || result["runs"].as_array().is_some_and(|runs| !runs.is_empty())
}

fn title_of((name, params, hour): &(String, String, i32)) -> String {
    if params.is_empty() { format!("{name} @ {hour}") } else { format!("{name} {params} @ {hour}") }
}

fn sections_of(document: &str) -> BTreeMap<&str, Vec<&str>> {
    let mut sections: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut title = "";
    for line in document.lines() {
        if line.starts_with("== ") {
            title = line;
            sections.entry(title).or_default();
        } else {
            sections.entry(title).or_default().push(line);
        }
    }
    sections
}

fn differences(expected: &str, actual: &str) -> String {
    let (golden, now) = (sections_of(expected), sections_of(actual));
    let mut changed: BTreeMap<&str, String> = BTreeMap::new();
    for title in golden.keys().chain(now.keys()) {
        let (was, is) = (golden.get(title), now.get(title));
        if was == is {
            continue;
        }
        let (was, is) = (was.map_or(&[][..], Vec::as_slice), is.map_or(&[][..], Vec::as_slice));
        let line = (0..=was.len().max(is.len())).find(|&line| was.get(line) != is.get(line)).unwrap_or(0);
        let dataset = title.split_whitespace().nth(1).unwrap_or("");
        changed.entry(dataset).or_insert_with(|| format!("{title}\n  golden: {}\n  now:    {}", was.get(line).unwrap_or(&"(nothing)"), is.get(line).unwrap_or(&"(nothing)")));
    }
    if changed.is_empty() {
        return String::new();
    }
    let names: Vec<&str> = changed.keys().copied().collect();
    let shown: Vec<&str> = changed.values().take(SHOWN_DIFFERENCES).map(String::as_str).collect();
    format!("{} datasets differ from the golden: {}\n{}", names.len(), names.join(", "), shown.join("\n"))
}

fn sweep_root() -> PathBuf {
    std::env::temp_dir().join(format!("battleplan-datasets-sweep-{}", std::process::id()))
}

fn cli<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(common::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1").env(recorder_forms::local_cache::FORM_CACHE_ENV, sweep_root().join("form-cache"));
    command.args(args).output().expect("the program starts")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn envelope(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("the reply is one JSON envelope: {e}\n{}", text(&output.stdout)))
}

fn form_declarations() -> String {
    recorder_forms::decl::written()
        .map(|(decl, _)| {
            let mut line = format!("{} {:?}, carry {:?}, serves {:?}", decl.name, decl.shape, decl.carry, decl.served);
            if !decl.display.is_empty() {
                line.push_str(&format!(", display {}", decl.display.join(" ")));
            }
            if let Some(why) = decl.not_live {
                line.push_str(&format!(", walked: {why}"));
            }
            line.push('\n');
            line
        })
        .collect()
}

fn form_groups() -> String {
    let mut groups: Vec<_> = recorder_forms::cache::expected_groups().iter().collect();
    groups.sort_by(|a, b| a.name.cmp(&b.name));
    let mut text = String::new();
    for group in groups {
        text.push_str(&format!("{} version {}{}\n", group.name, group.version, if group.branch_carried { ", carried across a branch" } else { "" }));
        for form in &group.mandatory {
            text.push_str(&format!("  {form}\n"));
        }
        for form in &group.optional {
            text.push_str(&format!("  {form} (optional)\n"));
        }
    }
    text
}

fn kept_as_before(file: &str, now: &str) {
    let golden = common::manifest_dir().join("tests/integration/golden").join(file);
    if std::env::var_os("BATTLEPLAN_BLESS").is_some() {
        std::fs::write(&golden, now).expect("the golden file is written");
        return;
    }
    let expected = std::fs::read_to_string(&golden).unwrap_or_else(|e| panic!("{} could not be read ({e}); run this test once with BATTLEPLAN_BLESS=1 to write it", golden.display())).replace("\r\n", "\n");
    let (was, is): (BTreeSet<&str>, BTreeSet<&str>) = (expected.lines().collect(), now.lines().collect());
    let gone: Vec<&str> = was.difference(&is).copied().collect();
    let new: Vec<&str> = is.difference(&was).copied().collect();
    assert!(
        expected == now,
        "The dataset forms differ from {}.\nNo longer there:\n  {}\nNew:\n  {}\nWhen both lists are empty, the same lines stand in another order or under another group.\nEvery user's form cache is keyed by form name, group and version. A new group or version rebuilds the analytics of every recording they open; a form that now holds something else under the same name and version is read from their old cache as if nothing changed, so raise its dataset's version. If the change is meant, run with BATTLEPLAN_BLESS=1 and commit the file.",
        golden.display(),
        gone.join("\n  "),
        new.join("\n  ")
    );
}

#[test]
fn every_dataset_form_is_declared_as_last_time() {
    kept_as_before("form-declarations.txt", &form_declarations());
}

#[test]
fn every_form_group_and_version_is_the_same_as_last_time() {
    kept_as_before("form-groups.txt", &form_groups());
}

fn spelled_out(value: &Value, reasons: &Value) -> Value {
    match value {
        Value::Object(state) => state.iter().map(|(name, said)| (name.clone(), said.as_u64().and_then(|at| reasons.get(usize::try_from(at).ok()?)).unwrap_or(said).clone())).collect::<Map<_, _>>().into(),
        Value::Array(cells) => cells.iter().map(|cell| spelled_out(cell, reasons)).collect(),
        plain => plain.clone(),
    }
}

#[test]
fn a_range_reads_what_each_hour_alone_reads_when_only_the_stats_of_a_design_changed() {
    use replay_data::rows::{Recorded, TableId, TableRows, VariantDefinitionRow, VariantDesignState, VariantStatEntry, VariantStatsRow};
    use replay_frame::frame::TableView;

    const DESIGNS: u64 = 200;
    const CAPITAL_SHIP: u64 = 0x40;
    const SPEEDS: [i64; 2] = [20, 25];
    const SHIP: &str = "ZZA#7/1";

    let _readers = common::recording_readers();
    let folder = std::env::temp_dir().join(format!("battleplan-design-stats-{}", std::process::id()));
    std::fs::create_dir_all(&folder).expect("the test folder is made");
    let path = folder.join("designs.battleplan");
    dashboard_base::test_fixtures::fixture_loads_with(&path, dashboard_base::test_fixtures::CAMPAIGN, &[(0..6, 0)], &|hour, frame| {
        let speed = SPEEDS[usize::from(hour >= 3)];
        let stat_cache: Vec<_> = VariantStatsRow::cache_stats_for(VariantStatsRow::BASE_STAT_COUNT).map(|index| VariantStatEntry { index, value: if index == 33 { speed * 100_000 } else { 100_000 } }).collect();
        let still = std::sync::Arc::new(VariantDesignState::default());
        let designs = (1..=DESIGNS).map(|id| VariantDefinitionRow {
            id,
            equipment_token: 10,
            creator_link: 701,
            origin_link: 701,
            classifier_flags: if id == 1 { CAPITAL_SHIP } else { 0 },
            display_name: b"Striders".to_vec(),
            design: Recorded::Value(if id == 1 { std::sync::Arc::new(VariantDesignState { stat_cache: stat_cache.clone(), ..Default::default() }) } else { std::sync::Arc::clone(&still) }),
            ..Default::default()
        });
        for (table, rows) in [
            (TableId::VariantDefinitions, TableRows::VariantDefinitions(designs.collect())),
            (TableId::VariantStats, TableRows::VariantStats((1..=DESIGNS).map(|variant| VariantStatsRow { variant, ..Default::default() }).collect())),
        ] {
            frame.tables[table.index()] = TableView::Complete(rows).into();
            frame.metrics.table_ns[table.index()] = 1;
        }
    });
    let read = |dataset: &str, asked: &[&str]| -> Vec<Value> {
        let reply = envelope(&cli(["data", "read"].map(OsStr::new).into_iter().chain([path.as_os_str(), OsStr::new(dataset)]).chain(asked.iter().map(OsStr::new)).chain(["--limit", "0"].map(OsStr::new))));
        assert_eq!(reply["ok"], true, "{dataset} is read with {asked:?}: {reply}");
        let result = &reply["result"];
        result["readings"].as_array().expect("a table's readings").iter().map(|reading| spelled_out(&reading["rows"], &result["reasons"])).collect()
    };
    let every_design = read("production.designs", &["--hour", "1", "--columns", "speed"]).remove(0);
    assert_eq!(every_design.as_array().map(Vec::len), usize::try_from(DESIGNS).ok(), "every design is shown");
    let speeds = ["1", "4"].map(|hour| read("production.designs", &["--hour", hour, "--keys", SHIP, "--columns", "speed"])[0][0][2].clone());
    assert_eq!(speeds, SPEEDS.map(Value::from), "the ship's speed at each hour alone");
    for dataset in ["production.designs", "production.design-stats"] {
        let alone = ["1", "2", "3", "4"].map(|hour| read(dataset, &["--hour", hour, "--keys", SHIP]).remove(0));
        assert_ne!(alone[0], alone[3], "{dataset} shows the stats that changed");
        assert_eq!(read(dataset, &["--from", "1", "--to", "4", "--keys", SHIP]), alone, "{dataset} over a range");
    }
    let _ = std::fs::remove_dir_all(&folder);
}

#[test]
fn an_answer_kept_from_hour_to_hour_is_a_new_answer_whichever_column_changed() {
    let _readers = common::recording_readers();
    let folder = sweep_root().join("columns");
    std::fs::create_dir_all(&folder).expect("the test folder is made");
    let found = common::columns::check(&folder);
    let _ = std::fs::remove_dir_all(&folder);
    println!("{} columns changed, {} answers asked for, {} columns of a dataset changed its answer, {} did not", found.columns.len(), found.asked, found.moved.len(), found.still.len());
    let first = |said: Vec<&String>| said.into_iter().take(SHOWN_DIFFERENCES).cloned().collect::<Vec<_>>().join("\n");
    assert!(found.stopped.is_empty(), "{} answers stopped:\n{}", found.stopped.len(), first(found.stopped.iter().collect()));
    assert!(found.wrong.is_empty(), "{} kept answers are not what a new reading gives:\n{}", found.wrong.len(), first(found.wrong.iter().collect()));
    for dataset in ["production.designs", "production.design-stats"] {
        assert!(found.moved.contains(&(dataset, "VariantDefinitions.design".to_owned())), "{dataset} shows the stats of a design that changed");
    }
}

#[test]
fn a_war_led_by_the_players_subject_is_named_as_an_allys_war_at_every_hour_it_is_a_subject() {
    use dashboard_base::test_fixtures::{NamedCountry, fixture_loads_with_files, named_frame};
    use dashboard_engine::live::{Ask, Generation};
    use recorder_forms::recorded::OpenControl;
    use replay_data::rows::{LocalPlayerRow, StateRow, TableId, TableRows, WarNameRuleRow, WarOverviewCountryRow, WarOwnedRelationRow, WarRelationGoalRow, WarRelationRow};
    use replay_frame::frame::TableView;

    const PLAYER: u32 = 701;
    const SUBJECT: u32 = 801;
    const ENEMY: u32 = 901;
    const HOURS: i32 = 8;
    const FREED: std::ops::Range<i32> = 5..7;
    let _readers = common::recording_readers();
    let root = std::env::temp_dir().join(format!("battleplan-subject-war-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("war.battleplan");
    let country = |slot, id, tag| NamedCountry { slot, id, tag, name_tag: "", colour: [0.2, 0.4, 0.6], group: "zeal", military: 5 };
    let countries = [country(7, PLAYER, "ZZA"), country(8, SUBJECT, "ZZB"), country(9, ENEMY, "ZZC")];
    let names = "\u{feff}l_english:\n ZZA:0 \"Alpha\"\n ZZB:0 \"Bravo\"\n ZZC:0 \"Charlie\"\n ZZA_ADJ:0 \"Alphan\"\n ZZB_ADJ:0 \"Bravan\"\n ZZC_ADJ:0 \"Charlish\"\n ZWAR:0 \"A war\"\n ZWAR_ZZB_ZZC:0 \"A war of others\"\n ZWAR_ZZB_ZZC_ZZC:0 \"A war of ours\"\n";
    let relation = |first_country, start_hour| WarRelationRow { first_country, second_country: ENEMY, start_hour, end_hour: -1, first_was_instigator: 1, ..Default::default() };
    let owned = |owner, ordinal, first_country| WarOwnedRelationRow { owner, ordinal, first_country, second_country: ENEMY, ..Default::default() };
    fixture_loads_with_files(&path, b"subject-war-campaign", &[(0..HOURS, 0)], &[("localisation/english/zz_l_english.yml", names)], &|hour, frame| {
        let named = named_frame(hour, &countries);
        for table in [TableId::Countries, TableId::CountryLinks, TableId::CountryAppearance, TableId::Politics, TableId::PoliticalParties, TableId::Autonomy] {
            frame.tables[table.index()] = named.tables[table.index()].clone();
        }
        let score = |country, view_subject| WarOverviewCountryRow { country, major: 1, divisions: 10 + (hour - 2).max(0), factories: 5, view_subject, score_available: 1 };
        for rows in [
            TableRows::LocalPlayer(vec![LocalPlayerRow { country: PLAYER, observer_country: 0 }]),
            TableRows::WarRelations(vec![relation(PLAYER, -10), relation(SUBJECT, -20)]),
            TableRows::WarOwnedRelations(vec![owned(PLAYER, 0, PLAYER), owned(SUBJECT, 0, SUBJECT), owned(ENEMY, 0, PLAYER), owned(ENEMY, 1, SUBJECT)]),
            TableRows::WarOverviewCountries(vec![score(PLAYER, 0), score(SUBJECT, u8::from(!FREED.contains(&hour))), score(ENEMY, 0)]),
            TableRows::WarNameRules(vec![WarNameRuleRow { index: 0, prefix: b"ZWAR".to_vec(), viewpoint: PLAYER }]),
            TableRows::FactionMembers(Vec::new()),
            TableRows::WarRelationGoals(Vec::<WarRelationGoalRow>::new()),
            TableRows::Capitulation(Vec::new()),
            TableRows::States(Vec::<StateRow>::new()),
        ] {
            let at = rows.table().index();
            frame.tables[at] = TableView::Complete(rows).into();
        }
    });
    let control = OpenControl { cache_root: Some(root.join("cache")), ..OpenControl::default() };
    let (opened, _) = app_shell::native::Native::open_with(&path, app_shell::native::campaign(&path).unwrap(), &app_state::session::Joins::new(), &control).unwrap();
    let live = opened.native.live(opened.recording.branches[0].id).unwrap();
    let labels = catalogue::dataset("wars.war-labels").unwrap().descriptor();
    let named: Vec<String> = (0..HOURS)
        .map(|hour| {
            let state = live.answer(&[Ask { instance: labels.instance(labels.defaults()), at: live.at(hour) }], &Generation::new(0)).remove(0).unwrap().state;
            let label = state.table.column("label").unwrap();
            state.table.rows().iter().map(|row| row.cells[label].text().map_or_else(|| format!("{:?}", row.cells[label]), |text| text.text().map_or_else(|| format!("{text:?}"), |text| text.as_str().to_owned()))).collect::<Vec<_>>().join(", ")
        })
        .collect();
    let wanted: Vec<&str> = (0..HOURS).map(|hour| if FREED.contains(&hour) { "A war of others" } else { "A war of ours" }).collect();
    assert_eq!(named, wanted, "the one war's name at every hour, while scores move from hour 3 and the subject is free at hours {FREED:?}");
    drop((live, opened));
    let _ = std::fs::remove_dir_all(&root);
}

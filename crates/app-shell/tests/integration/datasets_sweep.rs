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
fn every_dataset_answers_and_answers_the_same_as_last_time() {
    let root = std::env::temp_dir().join(format!("battleplan-datasets-sweep-{}", std::process::id()));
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
    let valued: BTreeSet<&str> = sections.iter().filter(|(_, body)| holds_value(body)).map(|((name, _, _), _)| name.as_str()).collect();
    println!("{} of {} datasets returned at least one row with a recorded value", valued.len(), names.len());

    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/integration/golden/datasets.txt");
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

fn cli<I, S>(args: I) -> Output
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut command = Command::new(common::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1");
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
    let mut groups = recorder_forms::cache::expected_groups();
    groups.sort_by(|a, b| a.name.cmp(&b.name));
    let mut text = String::new();
    for group in groups {
        text.push_str(&format!("{} version {}{}\n", group.name, group.version, if group.branch_carried { ", carried across a branch" } else { "" }));
        for form in group.mandatory {
            text.push_str(&format!("  {form}\n"));
        }
        for form in group.optional {
            text.push_str(&format!("  {form} (optional)\n"));
        }
    }
    text
}

fn kept_as_before(file: &str, now: &str) {
    let golden = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/integration/golden").join(file);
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

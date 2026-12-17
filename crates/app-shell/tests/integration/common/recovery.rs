use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};

use serde_json::{Value, json};

use super::recorder::{CAMPAIGN, command, envelope, read};

const DROPPED_FIELDS: [&str; 3] = ["path", "bytes", "revision"];
const SHOWN: usize = 6;

pub fn journal_segment(session: &Path, segment: u32) -> PathBuf {
    session.join(CAMPAIGN).join(format!("columnar.0.{segment}.h4j"))
}

pub fn finalize(root: &Path, session: &Path, output: &Path) -> Value {
    let ran = command(root).args([OsStr::new("dev"), OsStr::new("finalize"), session.as_os_str(), OsStr::new("--out"), output.as_os_str()]).output().expect("the program starts");
    let reply = envelope(&ran);
    assert!(reply["ok"] == true, "dev finalize did not finish the session: {reply}\n{}\n{}", String::from_utf8_lossy(&ran.stdout), String::from_utf8_lossy(&ran.stderr));
    reply
}

pub fn published(output: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(output)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file() && path.extension().is_some_and(|extension| extension == "battleplan"))
        .collect();
    found.sort();
    found
}

pub fn datasets(root: &Path) -> Vec<(String, String)> {
    let listed = read(root, ["data", "datasets"]);
    listed["result"]["datasets"]
        .as_array()
        .expect("`data datasets` lists datasets")
        .iter()
        .map(|entry| (entry["name"].as_str().expect("a dataset has a name").to_owned(), entry["kind"].as_str().expect("a dataset has a kind").to_owned()))
        .collect()
}

pub fn answers(root: &Path, recording: &Path, datasets: &[(String, String)], (first, last): (i32, i32)) -> BTreeMap<String, Value> {
    let hide = hidden(recording);
    let shown = recording.display().to_string();
    let next = AtomicUsize::new(0);
    let found = Mutex::new(BTreeMap::new());
    let workers = std::thread::available_parallelism().map_or(4, |count| count.get().min(8));
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some((name, kind)) = datasets.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut args = vec!["data".to_owned(), "read".to_owned(), shown.clone(), name.clone(), "--limit".to_owned(), "0".to_owned()];
                    if kind == "log" || kind == "history" {
                        args.extend(["--hour".to_owned(), last.to_string()]);
                    } else {
                        args.extend(["--from".to_owned(), first.to_string(), "--to".to_owned(), last.to_string(), "--every".to_owned(), "1".to_owned()]);
                    }
                    let ran = command(root).args(&args).output().expect("the program starts");
                    let answer = match serde_json::from_slice::<Value>(&ran.stdout) {
                        Ok(reply) => clean(json!({ "result": reply["result"], "error": reply["error"] }), &hide),
                        Err(_) => clean(json!({ "unparsed": { "exit": ran.status.code(), "stderr": String::from_utf8_lossy(&ran.stderr), "stdout": String::from_utf8_lossy(&ran.stdout) } }), &hide),
                    };
                    found.lock().unwrap_or_else(PoisonError::into_inner).insert(name.clone(), answer);
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    let mut described = read(root, [OsStr::new("recording"), OsStr::new("info"), recording.as_os_str()]);
    if let Some(fields) = described["result"].as_object_mut() {
        fields.retain(|key, _| !DROPPED_FIELDS.contains(&key.as_str()));
    }
    found.insert("(recording info)".to_owned(), clean(json!({ "result": described["result"], "error": described["error"] }), &hide));
    let branches = read(root, [OsStr::new("recording"), OsStr::new("branches"), recording.as_os_str()]);
    found.insert("(recording branches)".to_owned(), clean(json!({ "result": branches["result"], "error": branches["error"] }), &hide));
    found
}

fn hidden(recording: &Path) -> Vec<String> {
    let mut hide = Vec::new();
    for path in [Some(recording), recording.parent()].into_iter().flatten() {
        let text = path.display().to_string();
        hide.push(text.replace('\\', "/"));
        hide.push(text.replace('\\', "\\\\"));
        hide.push(text);
    }
    hide
}

fn clean(value: Value, hide: &[String]) -> Value {
    match value {
        Value::String(text) => Value::String(hide.iter().fold(text, |text, hidden| text.replace(hidden.as_str(), "<here>"))),
        Value::Array(items) => Value::Array(items.into_iter().map(|item| clean(item, hide)).collect()),
        Value::Object(fields) => Value::Object(fields.into_iter().filter(|(key, _)| key != "recording").map(|(key, value)| (key, clean(value, hide))).collect()),
        other => other,
    }
}

pub fn valued(answers: &BTreeMap<String, Value>) -> usize {
    let number = |cell: &Value| cell.is_number();
    answers
        .values()
        .filter(|answer| {
            let result = &answer["result"];
            let mut rows = result["readings"].as_array().into_iter().flatten().filter_map(|reading| reading["rows"].as_array()).flatten().filter_map(Value::as_array);
            let mut occurrences = result["occurrences"].as_array().into_iter().flatten().filter_map(|occurrence| occurrence["cells"].as_array());
            rows.any(|cells| cells.iter().skip(2).any(number)) || occurrences.any(|cells| cells.iter().any(number)) || result["runs"].as_array().is_some_and(|runs| !runs.is_empty())
        })
        .count()
}

pub fn differences(expected: &BTreeMap<String, Value>, actual: &BTreeMap<String, Value>, written: &Path) -> String {
    let names: Vec<&String> = expected.keys().chain(actual.keys()).collect::<BTreeSet<_>>().into_iter().filter(|name| expected.get(*name) != actual.get(*name)).collect();
    if names.is_empty() {
        return String::new();
    }
    let document = |answers: &BTreeMap<String, Value>| answers.iter().map(|(name, answer)| format!("== {name}\n{}\n", serde_json::to_string_pretty(answer).unwrap())).collect::<String>();
    std::fs::create_dir_all(written).unwrap();
    std::fs::write(written.join("uninterrupted.txt"), document(expected)).unwrap();
    std::fs::write(written.join("recovered.txt"), document(actual)).unwrap();
    let pretty = |answer: Option<&Value>| answer.map_or_else(|| "(nothing)".to_owned(), |answer| serde_json::to_string_pretty(answer).unwrap());
    let shown: Vec<String> = names
        .iter()
        .take(SHOWN)
        .map(|name| {
            let (was, is) = (pretty(expected.get(*name)), pretty(actual.get(*name)));
            let (was, is): (Vec<&str>, Vec<&str>) = (was.lines().collect(), is.lines().collect());
            let line = (0..was.len().max(is.len())).find(|&at| was.get(at) != is.get(at)).unwrap_or(0);
            format!("{name}, line {}:\n    uninterrupted: {}\n    recovered:     {}", line + 1, was.get(line).unwrap_or(&"(nothing)"), is.get(line).unwrap_or(&"(nothing)"))
        })
        .collect();
    format!("{} answers differ: {}\n  {}\nBoth documents are in {}", names.len(), names.iter().map(|name| name.as_str()).collect::<Vec<_>>().join(", "), shown.join("\n  "), written.display())
}

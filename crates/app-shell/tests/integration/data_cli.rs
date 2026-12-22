use crate::common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str]) -> Output {
    program().args(args).output().expect("the program starts")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn envelope(output: &Output) -> serde_json::Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("the reply is one JSON envelope: {e}\n{}", text(&output.stdout)))
}

#[test]
fn the_program_reads_a_recorded_table_as_json_and_csv() {
    let root = Dir(std::env::temp_dir().join(format!("battleplan-data-cli-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("invented.battleplan");
    common::cached_fixture_recording(&recording, b"data-cli-campaign", 48);
    let recording = recording.display().to_string();

    let first = cli(&["data", "read", &recording, "world.factories", "--hour", "30"]);
    assert!(first.status.success(), "{:?}: {}", first.status, text(&first.stdout));
    let json = envelope(&first);
    assert_eq!((json["schemaVersion"].as_u64(), json["ok"].as_bool(), json["command"].as_str()), (Some(u64::from(app_agent::SCHEMA_VERSION)), Some(true), Some("data read")));
    let result = &json["result"];
    let built = result["columns"].as_array().unwrap().iter().position(|column| column["key"] == "military.built").expect("military.built is a column") + 2;
    let rows = result["readings"][0]["rows"].as_array().expect("a reading at the hour asked");
    let zedland = rows.iter().find(|row| row[0].as_str().is_some_and(|key| key.starts_with("ZZA"))).unwrap_or_else(|| panic!("a row keyed by the recording's tag: {rows:?}"));
    assert_eq!(zedland[1], "Zedland", "the recording's own name beside the key");
    assert_eq!(zedland[built], serde_json::json!(6), "a recorded value is a bare number");

    let again = cli(&["data", "read", &recording, "world.factories", "--hour", "30", "--format", "csv"]);
    assert!(again.status.success(), "{}", text(&again.stdout));
    let csv = envelope(&again)["result"]["csv"].as_str().unwrap_or_default().to_owned();
    assert!(csv.lines().any(|line| line.starts_with("30,") && line.contains(",Zedland,military.built,6,recorded")), "{csv}");

    let unknown = cli(&["data", "read", &recording, "world.factorys", "--hour", "30"]);
    assert_eq!(unknown.status.code(), Some(2));
    let refused = envelope(&unknown);
    assert_eq!((refused["ok"].as_bool(), refused["error"]["code"].as_str(), refused["error"]["class"].as_str()), (Some(false), Some("dataset.unknown"), Some("usage")));
    assert!(refused["error"]["hint"].as_str().unwrap_or_default().contains("world.factories"), "{refused}");

    let listed = envelope(&cli(&["data", "datasets"]));
    assert!(listed["result"]["datasets"].as_array().unwrap().iter().any(|d| d["name"] == "world.factories"));
}

fn program() -> Command {
    let mut command = Command::new(common::battleplan());
    command.env("BATTLEPLAN_CLI_SHIM", "1");
    command
}

#[test]
fn recordings_read_in_turn_from_one_data_folder_keep_their_own_names() {
    let root = Dir(std::env::temp_dir().join(format!("battleplan-data-cli-names-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let data = root.0.join("data").display().to_string();
    let recordings = [("zedland", 701, "Zedland"), ("alpha", 801, "Alpha")].map(|(file, country, name)| {
        let path = root.0.join(format!("{file}.battleplan"));
        let hour = common::player_campaign(&path, b"data-cli-names", "1936.1.1", country);
        (path.display().to_string(), hour.to_string(), name)
    });
    for (recording, hour, name) in recordings.iter().chain(&recordings) {
        let read = envelope(&cli(&["data", "read", recording, "world.countries", "--hour", hour, "--data", &data]));
        let rows = read["result"]["readings"][0]["rows"].as_array().unwrap_or_else(|| panic!("a reading at the hour asked: {read}"));
        let shown = rows.iter().find(|row| row[0].as_str().is_some_and(|key| key.starts_with("ZZA"))).map(|row| &row[1]);
        assert_eq!(shown, Some(&serde_json::json!(name)), "{recording}: {rows:?}");
    }
    let kept = files_in(Path::new(&data));
    assert!(kept.iter().any(|file| file.ends_with("localisation/packed.bin")), "the text is kept for the next read: {kept:?}");
    assert!(!kept.iter().any(|file| file.to_string_lossy().contains(".tmp.")), "nothing half written is left: {kept:?}");
}

fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    entries.flat_map(|path| if path.is_dir() { files_in(&path) } else { vec![path] }).collect()
}

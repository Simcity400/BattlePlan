use std::path::PathBuf;
use std::process::{Command, Output};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn cli(args: &[&str]) -> Output {
    Command::new(program()).args(args).output().expect("the program starts")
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
    dashboard_base::test_fixtures::fixture_recording(&recording, b"data-cli-campaign", 48);
    let recording = recording.display().to_string();

    let first = cli(&["data", "read", &recording, "world.factories", "--hour", "30"]);
    assert!(first.status.success(), "{:?}: {}", first.status, text(&first.stdout));
    let json = envelope(&first);
    assert_eq!((json["schemaVersion"].as_u64(), json["ok"].as_bool(), json["command"].as_str()), (Some(1), Some(true), Some("data read")));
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

fn program() -> String {
    if let Some(path) = std::env::var_os("NEXTEST_BIN_EXE_battleplan-cli").or_else(|| std::env::var_os("CARGO_BIN_EXE_battleplan-cli")) {
        return path.to_string_lossy().into_owned();
    }
    let test = std::env::current_exe().expect("the test knows its own path");
    let profile = test.parent().and_then(std::path::Path::parent).expect("a test runs from target/<profile>/deps");
    profile.join(format!("battleplan-cli{}", std::env::consts::EXE_SUFFIX)).to_string_lossy().into_owned()
}

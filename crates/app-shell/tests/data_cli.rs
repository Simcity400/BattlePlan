use std::path::PathBuf;
use std::process::{Command, Output};

struct Dir(PathBuf);

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn battleplan(args: &[&str]) -> Output {
    Command::new(program()).args(args).output().expect("the program starts")
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn the_program_in_data_mode_bakes_a_table_once_then_reads_it_as_json_and_csv() {
    let root = Dir(std::env::temp_dir().join(format!("battleplan-data-cli-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let recording = root.0.join("invented.battleplan");
    dashboard_base::test_fixtures::bakeable_recording(&recording, b"data-cli-campaign", 48);
    let (recording, data) = (recording.display().to_string(), root.0.join("data").display().to_string());

    let first = battleplan(&["data", "read", &recording, "world.factories", "--hour", "30", "--data", &data]);
    assert!(first.status.success(), "{:?}: {}", first.status, text(&first.stderr));
    assert!(text(&first.stderr).contains(bake_app::data::BAKING), "the first read says on stderr that it bakes: {}", text(&first.stderr));
    let json: serde_json::Value = serde_json::from_slice(&first.stdout).unwrap_or_else(|e| panic!("the output is JSON: {e}\n{}", text(&first.stdout)));
    let rows = json["readings"][0]["rows"].as_array().expect("a reading at the hour asked");
    let zedland = rows.iter().find(|row| row["key"].as_str().is_some_and(|key| key.starts_with("ZZA"))).unwrap_or_else(|| panic!("a row keyed by the recording's tag: {rows:?}"));
    assert_eq!(zedland["name"]["value"], "Zedland", "the recording's own name beside the key");
    assert_eq!(zedland["cells"]["military.built"], serde_json::json!({ "value": 6, "state": "recorded" }));

    let again = battleplan(&["data", "read", &recording, "world.factories", "--hour", "30", "--format", "csv", "--data", &data]);
    assert!(again.status.success(), "{}", text(&again.stderr));
    assert!(!text(&again.stderr).contains(bake_app::data::BAKING), "a baked table is read without baking again: {}", text(&again.stderr));
    let csv = text(&again.stdout);
    assert!(csv.lines().any(|line| line.starts_with("30,") && line.contains(",Zedland,military.built,6,recorded")), "{csv}");

    let unknown = battleplan(&["data", "read", &recording, "world.factorys", "--hour", "30", "--data", &data]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(text(&unknown.stderr).contains(bake_app::data::UNKNOWN_DATASET) && text(&unknown.stderr).contains("world.factories"), "{}", text(&unknown.stderr));
    assert!(unknown.stdout.is_empty());

    let listed = battleplan(&["data", "datasets", "--json"]);
    assert!(listed.status.success());
    let listed: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    assert!(listed.as_array().unwrap().iter().any(|d| d["name"] == "world.factories"));
}

fn program() -> String {
    if let Some(path) = std::env::var_os("NEXTEST_BIN_EXE_battleplan") {
        return path.to_string_lossy().into_owned();
    }
    let test = std::env::current_exe().expect("the test knows its own path");
    let profile = test.parent().and_then(std::path::Path::parent).expect("a test runs from target/<profile>/deps");
    profile.join(format!("battleplan{}", std::env::consts::EXE_SUFFIX)).to_string_lossy().into_owned()
}

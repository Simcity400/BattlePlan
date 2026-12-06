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

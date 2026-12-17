use crate::common::recorder;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde_json::Value;

struct Folder(PathBuf);

impl Drop for Folder {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}

fn names(root: &Path, recording: &Path) -> BTreeMap<String, String> {
    let reply = recorder::read(root, [OsStr::new("data"), OsStr::new("read"), recording.as_os_str(), OsStr::new("world.countries"), OsStr::new("--hour"), OsStr::new("0")]);
    assert!(reply["ok"] == true, "the countries of the modded recording are read: {reply}");
    reply["result"]["readings"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|reading| reading["rows"].as_array())
        .flatten()
        .filter_map(Value::as_array)
        .filter_map(|row| Some((row.first()?.as_str()?.to_owned(), row.get(1)?.as_str()?.to_owned())))
        .collect()
}

#[test]
fn a_recording_made_through_a_mod_names_what_only_the_mod_defines_lists_the_mod_and_needs_no_installation_to_do_so() {
    app_shell::install();
    let root = Folder(std::env::temp_dir().join(format!("bp-mod-stack-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let campaign = recorder::Campaign::modded(&root.0);
    let recording = root.0.join("modded.battleplan");
    campaign.uninterrupted(&recording, 0..2);

    let named = names(&root.0, &recording);
    assert_eq!(named.get("ZZA#7").map(String::as_str), Some("Zedland"), "the base game's name is read through the mod stack: {named:?}");
    assert_eq!(named.get("ZZB#8").map(String::as_str), Some("Bexmark"), "the name only the mod defines is read from the mod: {named:?}");
    let info = recorder::read(&root.0, [OsStr::new("recording"), OsStr::new("info"), recording.as_os_str()]);
    let stack = &info["result"]["modStack"];
    assert!(stack.as_array().is_some_and(|mods| mods.iter().any(|layer| layer["name"] == recorder::MOD)), "the recording lists the mod it was made with: {info}");

    std::fs::remove_dir_all(root.0.join("game")).expect("the synthetic installation and its mod are removed");
    assert_eq!(names(&root.0, &recording), named, "the recording names its countries from the facts it carries, not from the installation");
}

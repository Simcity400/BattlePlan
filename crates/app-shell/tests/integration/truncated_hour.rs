use crate::common;
use crate::common::map::{Session, Variant};

use replay_data::rows::TableId;
use serde_json::Value;

const HOUR: i32 = 5;
const MISSING: u32 = 2;
const UNIT_MODELS_FROM_ANY_HEIGHT: &str = "NDefines.NGraphics.UNITS_DISTANCE_CUTOFF = 100000\n";
const CLOSE: &str = "16,16,20";

fn warnings(report: &Value) -> Vec<&str> {
    report["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

fn draws_the_truncated_hour(name: &'static str, files: &[(&str, &str)], camera: Option<&str>) {
    let session = Session::new(name);
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world_with(&recording, &Variant { files, truncated: Some((TableId::CountryLinks, HOUR, MISSING)), ..Variant::default() });
    session.open(&game, &recording);
    session.loaded(0, &[]);
    if let Some(camera) = camera {
        session.ok(&["app", "map", "--move", camera, "--timeout", "120"]);
        session.loaded(0, &[]);
    }
    let named = format!("CountryLinks is truncated ({MISSING} missing rows)");

    session.ok(&["app", "playback", "--seek", &HOUR.to_string(), "--timeout", "120"]);
    let cut = session.loaded(HOUR, &[]);
    assert!(warnings(&cut).iter().any(|warning| warning.contains(&named)), "The map drew hour {HOUR} without saying that {named}.\nIts warnings are: {:#}", cut["warnings"]);

    session.ok(&["app", "playback", "--step", "1", "--timeout", "120"]);
    let whole = session.loaded(HOUR + 1, &[]);
    assert!(!warnings(&whole).iter().any(|warning| warning.contains(&named)), "The map still says that {named} at hour {}, where the table is whole.\nIts warnings are: {:#}", HOUR + 1, whole["warnings"]);
}

#[test]
fn the_map_draws_an_hour_whose_country_links_are_truncated_and_names_the_table() {
    draws_the_truncated_hour("truncated-hour", &[], None);
}

#[test]
fn the_map_close_enough_for_unit_models_draws_an_hour_whose_country_links_are_truncated() {
    draws_the_truncated_hour("truncated-hour-close", &[("common/defines/zz_unit_models.lua", UNIT_MODELS_FROM_ANY_HEIGHT)], Some(CLOSE));
}

use crate::common;
use crate::common::map::{Session, Variant};

use replay_data::rows::TableId;
use serde_json::Value;

const HOUR: i32 = 5;
const MISSING: u32 = 2;

fn warnings(report: &Value) -> Vec<&str> {
    report["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).collect()
}

#[test]
fn the_map_draws_an_hour_whose_country_links_are_truncated_and_names_the_table() {
    let session = Session::new("truncated-hour");
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world_with(&recording, &Variant { truncated: Some((TableId::CountryLinks, HOUR, MISSING)), ..Variant::default() });
    session.open(&game, &recording);
    session.loaded(0, &[]);
    let named = format!("CountryLinks is truncated ({MISSING} missing rows)");

    session.ok(&["app", "playback", "--seek", &HOUR.to_string(), "--timeout", "120"]);
    let cut = session.loaded(HOUR, &[]);
    assert!(warnings(&cut).iter().any(|warning| warning.contains(&named)), "The map drew hour {HOUR} without saying that {named}.\nIts warnings are: {:#}", cut["warnings"]);

    session.ok(&["app", "playback", "--step", "1", "--timeout", "120"]);
    let whole = session.loaded(HOUR + 1, &[]);
    assert!(!warnings(&whole).iter().any(|warning| warning.contains(&named)), "The map still says that {named} at hour {}, where the table is whole.\nIts warnings are: {:#}", HOUR + 1, whole["warnings"]);
}

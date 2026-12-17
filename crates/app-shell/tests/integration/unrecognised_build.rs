use crate::common;
use crate::common::map::{PANIC, Session, Variant};

use serde_json::Value;
use synthetic_game::Part;

const KEYWORDS: &str = "the keyword table's anchor does not verify on this build";
const REGISTRIES: &str = "the registry anchors do not verify on this build";
const AUXILIARY: &str = "the auxiliary table anchors do not verify on this build";
const VARIABLES: &str = "the built-in variable list does not verify on this build";
const CURSORS: &str = "the cursor registry's anchor does not verify on this build";
const UNRECORDED: &str = "the recorder could not read this build's tables";

const UNRECOGNISED: &str = "Unrecognised game build: ";
const NO_REGISTRIES: &str = "The recording's trigger and effect registries are unavailable, so its scripts are not read";
const UNDRAWN: &str = "The map is not drawn: its settings, counters and map icons are read from the game's files through ";

const STATE: &str = "state = {
\tid = 1
\tprovinces = { 1 2 }
\thistory = {
\t\towner = ZZA
\t\tadd_core_of = ZZA
\t\tvictory_points = { 1 5 }
\t\tbuildings = {
\t\t\tzz_works = 2
\t\t}
\t\t1937.1.1 = {
\t\t\tadd_core_of = ZZB
\t\t}
\t}
\tstate_startup_effect = {
\t\tset_state_flag = x
\t}
}
";
const SCREENING: &str = "screening_bonus = {\n\tnaval_retreat_speed = 0.1\n}\n";

struct Case {
    session: &'static str,
    variant: Variant<'static>,
    refusals: &'static [(&'static str, &'static str)],
    named: Vec<String>,
    unnamed: Vec<String>,
}

fn withheld(part: &str, reason: &str) -> String {
    format!("{part} withheld: {reason}")
}

fn skipped(script: &str, count: usize) -> String {
    format!("state script `{script}` is skipped and what it does is not read: {NO_REGISTRIES}: {} (count: {count})", withheld("trigger and effect registries", REGISTRIES))
}

fn listed(warnings: &[String]) -> String {
    warnings.iter().map(|warning| format!("  {warning}")).collect::<Vec<_>>().join("\n")
}

fn unpanicked(session: &Session) {
    let (path, log) = session.log().unwrap_or_else(|why| panic!("The session's log cannot be read for panics: {why}"));
    let panics: Vec<&str> = log.lines().filter(|line| line.contains(PANIC)).collect();
    assert!(panics.is_empty(), "The app panicked while the map opened; {} says:\n{}\nIt ends:\n{}", path.display(), panics.join("\n"), session.log_tail());
}

fn opened(case: &Case) {
    let session = Session::new(case.session);
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world_with(&recording, &case.variant);
    session.open(&game, &recording);
    let report = session.loaded(0, case.refusals);
    let state = session.ok(&["app", "state", "--fields", "map"]);
    assert!(state["map"]["failed"].is_null(), "The map loaded and then failed: {:#}\nThe session's log ends:\n{}", state["map"], session.log_tail());
    unpanicked(&session);
    let unready: Vec<String> = report["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|layer| layer["ready"] != true && !case.refusals.iter().any(|&(name, _)| layer["name"] == name))
        .map(|layer| format!("  {layer}"))
        .collect();
    assert!(unready.is_empty(), "Layers this case does not concern are not ready at hour 0:\n{}", unready.join("\n"));
    let warnings: Vec<String> = report["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let missing: Vec<&String> = case.named.iter().filter(|named| !warnings.iter().any(|warning| warning.contains(named.as_str()))).collect();
    assert!(missing.is_empty(), "The map's warnings do not name what this case withholds:\n{}\nThe warnings are:\n{}", missing.iter().map(|named| format!("  {named}")).collect::<Vec<_>>().join("\n"), listed(&warnings));
    let stray: Vec<&String> = warnings.iter().filter(|warning| case.unnamed.iter().any(|unnamed| warning.contains(unnamed.as_str()))).collect();
    assert!(stray.is_empty(), "The map's warnings name what this case keeps:\n{}\nThe warnings are:\n{}", stray.iter().map(|warning| format!("  {warning}")).collect::<Vec<_>>().join("\n"), listed(&warnings));
}

fn refused_by_name(name: &'static str, variant: &Variant<'_>, expected: &str) {
    let session = Session::new(name);
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world_with(&recording, variant);
    session.open(&game, &recording);
    let refused = session.refused();
    assert!(refused.contains(expected), "The map refuses to open, but not by the keyword table it lacks.\nIt says: {refused}\nExpected it to say: {expected}");
    let state = session.ok(&["app", "state", "--fields", "map"]);
    assert!(state["map"]["failed"].as_str().is_some_and(|failed| failed.contains(expected)), "After refusing the map, the app no longer holds the refusal: {:#}", state["map"]);
    let read = session.ok(&["data", "read", recording.to_str().unwrap(), "world.factories", "--hour", "0"]);
    let built = read["columns"].as_array().and_then(|columns| columns.iter().position(|column| column["key"] == "military.built")).unwrap_or_else(|| panic!("world.factories has no military.built column: {read:#}")) + 2;
    let rows = read["readings"][0]["rows"].as_array().unwrap_or_else(|| panic!("world.factories has no reading at hour 0: {read:#}"));
    let zedland = rows.iter().find(|row| row[0].as_str().is_some_and(|key| key.starts_with("ZZA"))).unwrap_or_else(|| panic!("world.factories has no row for ZZA: {rows:?}"));
    assert_eq!(zedland[built], serde_json::json!(5), "the recorded military factories of ZZA are read as recorded: {zedland:?}");
    unpanicked(&session);
}

#[test]
fn a_build_whose_registries_and_cursors_do_not_verify_loads_the_map_and_skips_only_the_state_scripts() {
    opened(&Case {
        session: "unrecognised-registries",
        variant: Variant { files: &[("history/states/1-zz_state.txt", STATE)], withheld: &[(Part::Registries, REGISTRIES), (Part::Cursors, CURSORS)], unrecorded: None },
        refusals: &[],
        named: vec![
            UNRECOGNISED.to_owned(),
            withheld("trigger and effect registries", REGISTRIES),
            withheld("map cursor registry", CURSORS),
            format!("Cursor: not shown: normal: {}", withheld("map cursor registry", CURSORS)),
            skipped("add_core_of", 2),
            skipped("state_startup_effect", 1),
        ],
        unnamed: ["owner", "victory_points", "buildings", "zz_works", "1937.1.1"]
            .iter()
            .map(|script| format!("state script `{script}`"))
            .chain(["the state inventory is unavailable".to_owned()])
            .collect(),
    });
}

#[test]
fn a_build_whose_keyword_table_does_not_verify_refuses_the_map_by_that_table() {
    refused_by_name(
        "unrecognised-keywords",
        &Variant { withheld: &[(Part::Keywords, KEYWORDS)], ..Variant::default() },
        &format!("{UNDRAWN}the game's keyword table, which is unavailable: {}", withheld("keyword table", KEYWORDS)),
    );
}

#[test]
fn a_build_whose_auxiliary_tables_do_not_verify_loads_the_map_without_its_equipment_database() {
    opened(&Case {
        session: "unrecognised-auxiliary",
        variant: Variant { withheld: &[(Part::Auxiliary, AUXILIARY)], ..Variant::default() },
        refusals: &[],
        named: vec![
            UNRECOGNISED.to_owned(),
            withheld("equipment, strategy and rule tables", AUXILIARY),
            format!("its start, because it is not read: {}", withheld("equipment, strategy and rule tables", AUXILIARY)),
        ],
        unnamed: Vec::new(),
    });
}

#[test]
fn a_build_whose_variable_names_do_not_verify_loads_the_map() {
    opened(&Case {
        session: "unrecognised-variables",
        variant: Variant { withheld: &[(Part::Variables, VARIABLES)], ..Variant::default() },
        refusals: &[],
        named: vec![UNRECOGNISED.to_owned(), withheld("built-in variable names", VARIABLES)],
        unnamed: Vec::new(),
    });
}

#[test]
fn a_build_that_verifies_every_part_but_pins_no_modifier_list_loads_the_map() {
    opened(&Case {
        session: "unrecognised-baseline",
        variant: Variant { files: &[("common/modifiers/zz_screening.txt", SCREENING)], ..Variant::default() },
        refusals: &[],
        named: vec![UNRECOGNISED.to_owned()],
        unnamed: vec![" withheld: ".to_owned()],
    });
}

#[test]
fn a_recording_without_executable_tables_refuses_the_map_by_the_keyword_table() {
    refused_by_name(
        "unrecognised-unrecorded",
        &Variant { unrecorded: Some(UNRECORDED), ..Variant::default() },
        &format!("{UNDRAWN}the keyword table in the recording's game executable tables, which are unavailable: {UNRECORDED}"),
    );
}

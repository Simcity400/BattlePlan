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
\tname = \"STATE_1\"
\tprovinces = { 1 2 }
\thistory = {
\t\towner = ZZA
\t\tadd_core_of = ZZA
\t\tvictory_points = { 1 5 }
\t\tbuildings = {
\t\t\tzz_works = 2
\t\t\t1 = {
\t\t\t\tzz_works = {
\t\t\t\t\tlevel = 1
\t\t\t\t\tallowed = {
\t\t\t\t\t\tOR = { has_dlc = zz_pack }
\t\t\t\t\t}
\t\t\t\t}
\t\t\t}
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
const STATE_NAMES: &str = "\u{feff}l_english:\n STATE_1:0 \"Zed Uplands\"\n";
const RAID_CATEGORIES: &str = "categories = {
\tzz_raids = {
\t\tintel_source = army
\t\tavailable = {
\t\t\tOR = {
\t\t\t\thas_tech = zz_tech
\t\t\t\thas_dlc = zz_pack
\t\t\t}
\t\t}
\t}
}
";
const RAIDS: &str = "types = {
\tzz_raid = {
\t\tcategory = zz_raids
\t\tsuccess_levels = {
\t\t\tsuccess = {
\t\t\t\tactor_effects = {
\t\t\t\t\tadd_political_power = 1
\t\t\t\t}
\t\t\t}
\t\t}
\t}
}
";
const DEPOT: &str = "buildings = {
\tzz_depot = {
\t\tbase_cost = 1
\t\tdlc_allowed = {
\t\t\tOR = { has_dlc = zz_pack }
\t\t}
\t}
}
";
const DIVISION_NAMES: &str = "ZZA_FOOT_01 = {
\tname = \"Zed Foot\"
\tfor_countries = { ZZA }
\tcan_use = {
\t\tOR = { has_dlc = zz_pack }
\t}
\tdivision_types = { \"zz_walkers\" }
\tfallback_name = \"%d. Zed Foot\"
\tordered = {
\t\t1 = { \"1. Zed Foot\" }
\t}
}
";
const TAG_ALIASES: &str = "ZZX = {
\toriginal_tag = ZZA
\tOR = {
\t\thas_country_flag = zz_flag
\t\thas_dlc = zz_pack
\t}
}
";
const AMBIENT: &str = "type = {
\ttype = zz_entity
\tdlc_allowed = {
\t\tOR = { has_dlc = zz_pack }
\t}
}
";
const LEADER_TRAITS: &str = "leader_traits = {
\tzz_bold = {
\t\ttype = corps_commander
\t\tallowed = {
\t\t\tOR = { has_dlc = zz_pack }
\t\t}
\t\ton_add = {
\t\t\tadd_xp = 1
\t\t}
\t}
}
";

struct Shown {
    mode: &'static str,
    named: Vec<String>,
    unnamed: Vec<String>,
}

struct Case {
    session: &'static str,
    variant: Variant<'static>,
    refusals: &'static [(&'static str, &'static str)],
    named: Vec<String>,
    unnamed: Vec<String>,
    shown: Option<Shown>,
}

fn withheld(part: &str, reason: &str) -> String {
    format!("{part} withheld: {reason}")
}

fn skipped(script: &str, count: usize) -> String {
    format!("state script `{script}` is skipped and what it does is not read: {NO_REGISTRIES}: {} (count: {count})", withheld("trigger and effect registries", REGISTRIES))
}

fn unread_trigger(at: &str) -> String {
    format!(
        "{at}: a trigger is read without its trigger readers, so what it decides is not known: {NO_REGISTRIES}: {}",
        withheld("trigger and effect registries", REGISTRIES)
    )
}

fn listed(warnings: &[String]) -> String {
    warnings.iter().map(|warning| format!("  {warning}")).collect::<Vec<_>>().join("\n")
}

fn unpanicked(session: &Session) {
    let (path, log) = session.log().unwrap_or_else(|why| panic!("The session's log cannot be read for panics: {why}"));
    let panics: Vec<&str> = log.lines().filter(|line| line.contains(PANIC)).collect();
    assert!(panics.is_empty(), "The app panicked while the map opened; {} says:\n{}\nIt ends:\n{}", path.display(), panics.join("\n"), session.log_tail());
}

fn roster() -> Vec<String> {
    let golden = common::manifest_dir().join("tests").join("integration").join("golden").join("map.txt");
    let text = std::fs::read_to_string(&golden).unwrap_or_else(|why| panic!("the map's golden file {} holds the baseline layer roster and cannot be read: {why}", golden.display()));
    let line = text.lines().map(str::trim_end).skip_while(|line| *line != "## layers").nth(1);
    line.unwrap_or_else(|| panic!("the map's golden file {} has no layer roster", golden.display())).split(", ").map(str::to_owned).collect()
}

fn names(report: &Value, named: &[String], unnamed: &[String], what: &str) {
    let warnings: Vec<String> = report["warnings"].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect();
    let missing: Vec<&String> = named.iter().filter(|named| !warnings.iter().any(|warning| warning.contains(named.as_str()))).collect();
    assert!(missing.is_empty(), "The map's warnings {what} do not say:\n{}\nThe warnings are:\n{}", missing.iter().map(|named| format!("  {named}")).collect::<Vec<_>>().join("\n"), listed(&warnings));
    let stray: Vec<&String> = warnings.iter().filter(|warning| unnamed.iter().any(|unnamed| warning.contains(unnamed.as_str()))).collect();
    assert!(stray.is_empty(), "The map's warnings {what} say what this case keeps:\n{}\nThe warnings are:\n{}", stray.iter().map(|warning| format!("  {warning}")).collect::<Vec<_>>().join("\n"), listed(&warnings));
}

fn opened(case: &Case) {
    let session = Session::new(case.session);
    let recording = session.folder.join("map.battleplan");
    let game = common::map::world_with(&recording, &case.variant);
    session.open(&game, &recording);
    let report = session.loaded(0, case.refusals);
    let (_, unknown) = session.cli(&["app", "map", "--mode", "nosuch"]);
    assert_eq!(unknown["error"]["code"], "map.modeUnknown", "{unknown}");
    let camera = || session.ok(&["app", "state", "--fields", "map"])["map"]["camera"].clone();
    let before = camera();
    let (_, off) = session.cli(&["app", "drag", "map:50,50", "--by", "0,99999"]);
    assert_eq!(off["error"]["code"], "ui.offScreen", "{off}");
    assert_eq!(camera(), before, "a drag that is refused leaves the map's camera where it was");
    session.ok(&["app", "map", "--move", "32,32,100"]);
    session.ok(&["app", "scroll", "map:32,32", "--by", "2"]);
    let zoomed = camera();
    let (x, height) = (zoomed["x"].as_f64().unwrap(), zoomed["height"].as_f64().unwrap());
    assert!(height < 100.0 && (x - 32.0).abs() < 0.001, "the pointer is on the map point it was sent to, so zooming there moves the camera to neither side: {zoomed}");
    let state = session.ok(&["app", "state", "--fields", "map"]);
    assert!(state["map"]["failed"].is_null(), "The map loaded and then failed: {:#}\nThe session's log ends:\n{}", state["map"], session.log_tail());
    unpanicked(&session);
    let layers: Vec<String> = report["layers"].as_array().into_iter().flatten().filter_map(|layer| layer["name"].as_str()).map(str::to_owned).collect();
    assert_eq!(layers, roster(), "The map's layers differ from the baseline roster in the map's golden file");
    let unready: Vec<String> = report["layers"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|layer| layer["ready"] != true && !case.refusals.iter().any(|&(name, _)| layer["name"] == name))
        .map(|layer| format!("  {layer}"))
        .collect();
    assert!(unready.is_empty(), "Layers this case does not concern are not ready at hour 0:\n{}", unready.join("\n"));
    names(&report, &case.named, &case.unnamed, "as the map opens");
    if let Some(shown) = &case.shown {
        let switched = session.ok(&["app", "map", "--mode", shown.mode, "--report", "--timeout", "120"]);
        assert!(switched["report"]["loaded"] == true, "The map mode {} settled before the map finished showing it:\n{:#}", shown.mode, switched["report"]["waiting"]);
        names(&switched["report"], &shown.named, &shown.unnamed, &format!("in the map mode {}", shown.mode));
        unpanicked(&session);
    }
    session.ok(&["app", "click", "Pop Out Map"]);
    let (_, popped) = session.cli(&["app", "click", "map:32,32"]);
    assert_eq!(popped["error"]["code"], "map.notOpen", "a map in its own window isn't on the page the pointer reaches: {popped}");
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
fn a_build_whose_registries_and_cursors_do_not_verify_loads_the_map_with_its_state_templates_and_without_scripts_or_raids() {
    opened(&Case {
        session: "unrecognised-registries",
        variant: Variant {
            files: &[
                ("history/states/1-zz_state.txt", STATE),
                ("localisation/english/zz_states_l_english.yml", STATE_NAMES),
                ("common/raids/categories/zz_raid_categories.txt", RAID_CATEGORIES),
                ("common/raids/zz_raids.txt", RAIDS),
                ("common/buildings/zz_depot.txt", DEPOT),
                ("common/units/names_divisions/zz_names_divisions.txt", DIVISION_NAMES),
                ("common/unit_leader/zz_traits.txt", LEADER_TRAITS),
                ("common/country_tag_aliases/zz_aliases.txt", TAG_ALIASES),
                ("map/ambient_object.txt", AMBIENT),
            ],
            withheld: &[(Part::Registries, REGISTRIES), (Part::Cursors, CURSORS)],
            raid_cache: Some("zz_raid"),
            ..Variant::default()
        },
        refusals: &[],
        named: vec![
            UNRECOGNISED.to_owned(),
            withheld("trigger and effect registries", REGISTRIES),
            withheld("map cursor registry", CURSORS),
            format!("Cursor: not shown: normal: {}", withheld("map cursor registry", CURSORS)),
            skipped("add_core_of", 2),
            skipped("state_startup_effect", 1),
            skipped("allowed", 1),
            format!(
                "Raids: no raid category, raid type or raid offer is shown, because the raid categories and raid types are not read: {NO_REGISTRIES}: {}",
                withheld("trigger and effect registries", REGISTRIES)
            ),
            format!("Raids: tag aliases: {}", unread_trigger("common/country_tag_aliases/zz_aliases.txt line 3")),
            unread_trigger("ambient_object.txt line 4"),
        ],
        unnamed: ["owner", "victory_points", "buildings", "zz_works", "1937.1.1", "level"]
            .iter()
            .map(|script| format!("state script `{script}`"))
            .chain(["the state inventory is unavailable".to_owned(), "is not in the content".to_owned()])
            .collect(),
        shown: Some(Shown {
            mode: "states",
            named: vec!["group names are not drawn (state 2: state content name absent)".to_owned()],
            unnamed: vec!["state 1: state content name absent".to_owned(), "the state inventory is unavailable".to_owned()],
        }),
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
        shown: None,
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
        shown: None,
    });
}

#[test]
fn an_unrecognised_build_that_verifies_every_part_loads_the_map_and_withholds_nothing() {
    opened(&Case {
        session: "unrecognised-baseline",
        variant: Variant::default(),
        refusals: &[],
        named: vec![UNRECOGNISED.to_owned()],
        unnamed: vec![" withheld: ".to_owned()],
        shown: None,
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

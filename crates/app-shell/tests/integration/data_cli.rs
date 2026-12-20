use crate::common;

use std::path::PathBuf;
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
fn government_history_keeps_observed_changes_and_marks_only_the_uncovered_interval() {
    use replay_data::rows::{GovernmentChangeRow, LexicalTokenRow, PoliticsCaptureCoverageRow as Coverage, TableId, TableRows};
    use replay_frame::frame::TableView;

    let root = Dir(std::env::temp_dir().join(format!("battleplan-government-coverage-{}", std::process::id())));
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("government.battleplan");
    dashboard_base::test_fixtures::fixture_loads_with(&path, b"government-coverage", &[(10..13, 0)], &|hour, frame| {
        let changes = if hour == 11 {
            vec![GovernmentChangeRow { country: 701, sequence: 1, hour, after_ideology: Some(25), ..Default::default() }]
        } else {
            Vec::new()
        };
        let mut tokens = frame.complete::<replay_data::rows::tables::LexicalTokens>().unwrap().to_vec();
        tokens.push(LexicalTokenRow { token: 25, literal: b"calm".to_vec() });
        let streams = if hour == 11 { Coverage::PP } else { Coverage::GOVERNMENT };
        let coverage = vec![Coverage { country: 701, since_hour: hour - 1, through_hour: hour, streams, ..Default::default() }];
        for (table, rows) in [
            (TableId::GovernmentChanges, TableRows::GovernmentChanges(changes)),
            (TableId::PoliticsCaptureCoverage, TableRows::PoliticsCaptureCoverage(coverage)),
            (TableId::LexicalTokens, TableRows::LexicalTokens(tokens)),
        ] {
            frame.tables[table.index()] = TableView::Complete(rows).into();
            frame.metrics.table_ns[table.index()] = replay_frame::frame::READ_TIME_NOT_RECORDED;
        }
    });
    let reply = cli(&["data", "read", path.to_str().unwrap(), "politics.government-changes", "--from", "10", "--to", "12"]);
    assert!(reply.status.success(), "{}", text(&reply.stdout));
    let result = &envelope(&reply)["result"];
    assert_eq!(result["occurrences"][0]["cells"], serde_json::json!([11, 7, "calm"]), "{result}");
    assert_eq!(result["count"]["atLeast"], 1, "{result}");
    let gaps = result["gaps"].as_array().unwrap();
    assert_eq!(gaps.len(), 1, "{result}");
    assert_eq!(gaps[0]["first"]["hour"], 11, "{result}");
    assert_eq!(gaps[0]["last"]["hour"], 11, "{result}");
}

#[test]
fn equipment_losses_explain_missing_sources_after_a_partial_first_hour() {
    use replay_data::rows::{EQUIPMENT_DESTRUCTION_PARTIAL_REASON, EquipmentDestructionCoverage as Coverage, EquipmentDestructionRow, TableId, TableRows};
    use replay_frame::frame::TableView;

    const MISSING: &str = "Scripted equipment removals could not be observed";
    let root = Dir(std::env::temp_dir().join(format!("battleplan-loss-coverage-{}", std::process::id())));
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("losses.battleplan");
    dashboard_base::test_fixtures::fixture_loads_with(&path, b"loss-coverage", &[(10..13, 0)], &|hour, frame| {
        let (coverage, reason) = if hour == 10 {
            (Coverage::PartialInterval, EQUIPMENT_DESTRUCTION_PARTIAL_REASON)
        } else {
            (Coverage::SupplementalUnavailable, MISSING)
        };
        let mut rows = Vec::new();
        EquipmentDestructionRow::mark_incomplete(&mut rows, coverage, reason).unwrap();
        frame.tables[TableId::EquipmentDestruction.index()] = TableView::Complete(TableRows::EquipmentDestruction(rows)).into();
        frame.metrics.table_ns[TableId::EquipmentDestruction.index()] = replay_frame::frame::READ_TIME_NOT_RECORDED;
    });
    let result = cli(&["data", "read", path.to_str().unwrap(), "production.losses", "--hour", "12"]);
    assert!(result.status.success(), "{}", text(&result.stdout));
    let reasons = envelope(&result)["result"]["reasons"].to_string();
    assert!(reasons.contains("only partly recorded"), "{reasons}");
    assert!(reasons.contains(MISSING), "{reasons}");
}

#[cfg(target_os = "linux")]
#[test]
fn reloading_the_same_save_once_starts_one_initialized_branch_and_keeps_both_command_clocks() {
    let Some(path) = std::env::var_os("BATTLEPLAN_SHELL_RELOAD_RECORDING") else { return };
    let root = Dir(std::env::temp_dir().join(format!("battleplan-reload-{}", std::process::id())));
    let output = common::recorder::command(&root.0).args(["dev", "inspect"]).arg(path).arg("--coverage").output().unwrap();
    assert!(output.status.success(), "{}", common::recorder::envelope(&output));
    let mut lines = output.stdout.split(|&b| b == b'\n').filter(|line| !line.is_empty())
        .map(|line| serde_json::from_slice::<serde_json::Value>(line).unwrap()).peekable();
    let header = lines.next().unwrap();
    let branches = header["branches"].as_array().unwrap();
    assert_eq!(branches.len(), 2, "{branches:?}");
    assert_eq!(branches[0]["first"], branches[1]["first"]);
    assert_eq!(header["problems"], serde_json::json!([]));
    for branch in branches {
        assert_eq!(branch["commands"]["recorded"], true, "{branch}");
        assert_eq!(branch["commands"]["lost"], 0, "{branch}");
        let start = lines.next().unwrap();
        assert_eq!(start["branch"], branch["id"]);
        assert_eq!(start["hour"], branch["first"]);
        let targets = &start["tables"]["GlobalSavedEventTargets"];
        assert_eq!(targets["missing"], 0, "{targets}");
        let opening = &start["tables"]["EventFeedHistory"]["events"]["history"];
        assert_eq!(opening["coverage"], "Partial", "{opening}");
        assert_eq!(opening["counted"], true, "{opening}");
        assert_eq!(opening["outstanding"], 0, "{opening}");
        assert!(opening["reason"].is_null(), "{opening}");
        let mut hours = 0;
        while let Some(frame) = lines.next_if(|frame| frame["branch"] == branch["id"]) {
            for table in [
                "DestroyedDivisions", "LandCombatResults", "LandCombatResultObservers",
                "LandCombatEdges", "LandDivisionDamage", "DivisionKills", "CombatEngagementRefreshes",
                "BuildingBombingDamage",
            ] {
                let observed = &frame["tables"][table];
                assert_eq!(observed["missing"], 0, "{table} at hour {}: {observed}", frame["hour"]);
            }
            let feed = &frame["tables"]["EventFeedHistory"];
            assert_eq!(feed["rows"], 1, "{feed}");
            assert_eq!(feed["missing"], 0, "{feed}");
            assert!(feed["events"]["history"].is_null(), "hour {}: {feed}", frame["hour"]);
            let market = &frame["tables"]["MarketEvents"];
            assert_eq!(market["missing"], 0, "hour {}: {market}", frame["hour"]);
            hours += 1;
        }
        assert!(hours > 0, "each branch needs a full observed interval");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn inspect_reports_truncated_and_unavailable_hours_even_when_the_table_recovers() {
    use replay_data::event_feed_rows::{EventFeedCoverage, EventFeedHistoryRow};
    use replay_data::rows::{EquipmentDestructionCause, EquipmentDestructionCoverage, EquipmentDestructionRow, TableId, TableRows};
    use replay_frame::frame::TableView;

    let root = Dir(std::env::temp_dir().join(format!("battleplan-inspect-coverage-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&root.0);
    std::fs::create_dir_all(&root.0).unwrap();
    let path = root.0.join("coverage.battleplan");
    let links = TableId::CountryLinks;
    dashboard_base::test_fixtures::fixture_loads_with(&path, b"coverage", &[(10..14, 0)], &|hour, frame| {
        let mut losses = Vec::new();
        if hour == 10 {
            EquipmentDestructionRow::mark_incomplete(&mut losses, EquipmentDestructionCoverage::PartialInterval, "first interval").unwrap();
        } else {
            losses.push(EquipmentDestructionRow::removal(701, EquipmentDestructionCause::Attrition, 7, 3));
        }
        if hour == 11 {
            let feed = EventFeedHistoryRow {
                generation: 1,
                read_hour: hour,
                coverage: EventFeedCoverage::Partial,
                ..Default::default()
            };
            EquipmentDestructionRow::mark_incomplete(&mut losses, EquipmentDestructionCoverage::SupplementalUnavailable, "missing transfer observations").unwrap();
            let index = TableId::EventFeedHistory.index();
            frame.tables[index] = TableView::Complete(TableRows::EventFeedHistory(vec![feed])).into();
            frame.metrics.table_ns[index] = replay_frame::frame::READ_TIME_NOT_RECORDED;
        }
        let index = TableId::EquipmentDestruction.index();
        frame.tables[index] = TableView::Complete(TableRows::EquipmentDestruction(losses)).into();
        frame.metrics.table_ns[index] = replay_frame::frame::READ_TIME_NOT_RECORDED;
        frame.tables[links.index()] = match hour {
            11 => TableView::Truncated { rows: TableRows::empty(links), missing: 2 },
            12 => TableView::Unavailable { reason: "missing country link array".into() },
            _ => return,
        }.into();
    });
    let output = common::recorder::command(&root.0).args(["dev", "inspect"]).arg(&path).arg("--coverage").output().unwrap();
    assert!(output.status.success(), "{}\n{}", text(&output.stdout), text(&output.stderr));
    let mut lines = text(&output.stdout).lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()).collect::<Vec<_>>();
    assert_eq!(lines.pop().unwrap()["ok"], true);
    let [header, first, cut, lost, recovered] = &lines[..] else { panic!("expected a header and four hours, got {} lines", lines.len()) };
    assert_eq!(header["hours"], 4);
    for frame in [first, cut, lost, recovered] {
        assert_eq!(frame["tables"].as_object().unwrap().len(), TableId::ALL.len());
    }
    assert_eq!(cut["hour"], 11);
    assert_eq!(cut["tables"]["CountryLinks"]["missing"], 2);
    assert_eq!(cut["tables"]["EventFeedHistory"]["events"]["history"]["coverage"], "Partial");
    let losses = &cut["tables"]["EquipmentDestruction"];
    assert_eq!(losses["events"]["losses"]["reason"], "missing transfer observations");
    assert_eq!(first["tables"]["EquipmentDestruction"]["data"], serde_json::json!({"rows": 0}));
    assert_eq!(losses["rows"], 2);
    assert_eq!(losses["data"]["rows"], 1);
    assert_ne!(losses["keys"], losses["data"]["keys"]);
    assert_eq!(losses["data"]["keys"], recovered["tables"]["EquipmentDestruction"]["keys"]);
    assert_eq!(lost["tables"]["CountryLinks"]["unavailable"], "missing country link array");
    assert_eq!(recovered["tables"]["CountryLinks"]["rows"], 2);
    assert_eq!(recovered["tables"]["CountryLinks"]["missing"], 0);
}
